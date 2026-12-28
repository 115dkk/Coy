package dev.dkk115.coy.update

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageInstaller.SessionParams
import android.content.pm.PackageManager
import android.os.storage.StorageManager
import androidx.core.content.IntentCompat
import dev.dkk115.coy.CoyApp
import java.io.File
import java.security.MessageDigest

internal data class App(val name: String, val code: Long, val signers: Set<String>)

internal interface Packages {
    fun allowed(): Boolean
    fun installed(): App
    fun archive(file: File): App?
}

internal interface Installer {
    fun clean()
    fun stage(file: File): Int
    fun commit(id: Int)
    fun abandon(id: Int)
    fun show(question: Intent)
}

internal fun checkApk(file: File, offer: Offer, packages: Packages) {
    fun reject(trouble: Trouble): Nothing {
        file.delete()
        throw Failed(trouble)
    }
    if (file.length() != offer.size) reject(Trouble.Damaged)
    if (offer.sha256 != null) {
        val sum = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val bytes = ByteArray(64 * 1024)
            while (true) {
                val n = input.read(bytes)
                if (n < 0) break
                sum.update(bytes, 0, n)
            }
        }
        if (!sum.digest().joinToString("") { "%02x".format(it) }.equals(offer.sha256, ignoreCase = true)) reject(Trouble.Damaged)
    }
    val here = packages.installed()
    val next = packages.archive(file) ?: reject(Trouble.Incompatible)
    if (next.name != here.name || next.code <= here.code) reject(Trouble.Incompatible)
    // Some phones give no signer for an archive. Android checks it again when replacing a package.
    if (next.signers.isNotEmpty() && next.signers != here.signers) reject(Trouble.OtherKey)
}

internal class PhoneRoom(private val context: Context) : Room {
    override fun available(): Long {
        val storage = context.getSystemService(StorageManager::class.java)
        return storage.getAllocatableBytes(storage.getUuidForPath(context.filesDir))
    }
}

@Suppress("DEPRECATION") // The overloads that take PackageInfoFlags came after Android 12.
internal class PhonePackages(private val context: Context) : Packages {
    private val manager get() = context.packageManager

    override fun allowed() = manager.canRequestPackageInstalls()

    override fun installed() = manager.getPackageInfo(context.packageName, PackageManager.GET_SIGNING_CERTIFICATES).app()

    override fun archive(file: File) = manager.getPackageArchiveInfo(file.path, PackageManager.GET_SIGNING_CERTIFICATES)?.app()

    private fun PackageInfo.app() = App(packageName, longVersionCode, signingInfo?.apkContentsSigners.orEmpty().map { it.toCharsString() }.toSet())
}

internal class PhoneInstaller(private val context: Context) : Installer {
    private val installer get() = context.packageManager.packageInstaller

    override fun clean() {
        val sessions = runCatching { installer.mySessions }.getOrNull() ?: return
        sessions.filter { it.appPackageName == context.packageName }.forEach { abandon(it.sessionId) }
    }

    override fun abandon(id: Int) {
        // Android may already have closed the session by the time we give it up.
        try {
            installer.abandonSession(id)
        } catch (_: RuntimeException) {
            return
        }
    }

    override fun stage(file: File): Int {
        val params =
            SessionParams(SessionParams.MODE_FULL_INSTALL).apply {
                setAppPackageName(context.packageName)
                setSize(file.length())
                setRequireUserAction(SessionParams.USER_ACTION_NOT_REQUIRED)
            }
        val id = installer.createSession(params)
        try {
            installer.openSession(id).use { session ->
                session.openWrite("base.apk", 0, file.length()).use { output ->
                    file.inputStream().use { it.copyTo(output) }
                    session.fsync(output)
                }
            }
            return id
        } catch (failure: Exception) {
            abandon(id)
            throw failure
        }
    }

    override fun commit(id: Int) {
        val answer = Intent(context, InstallReceiver::class.java)
        val flags = PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val pending = PendingIntent.getBroadcast(context, id, answer, flags)
        installer.openSession(id).use { it.commit(pending.intentSender) }
    }

    override fun show(question: Intent) = context.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** The installer can answer twice: first with a question, then with the outcome. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1)
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        val question = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
        (context.applicationContext as CoyApp).updates.answer(id, status, question)
    }
}
