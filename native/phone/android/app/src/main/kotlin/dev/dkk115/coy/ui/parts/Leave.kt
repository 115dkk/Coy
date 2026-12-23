package dev.dkk115.coy.ui.parts

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleResumeEffect

/** Something that the phone lets an app do only with the person's leave. */
class Leave internal constructor(
    val given: Boolean,
    /** The phone does not ask any more: the way leads through its settings. */
    val refusedForGood: Boolean,
    /** Has the phone ask, or opens its settings when it would not. */
    val ask: () -> Unit,
)

/** [onAnswer] hears each answer, also one that was given in the phone's settings meanwhile. */
@Composable
fun rememberLeave(permission: String, onAnswer: (Boolean) -> Unit = {}): Leave {
    val context = LocalContext.current
    val activity = LocalActivity.current
    val answered by rememberUpdatedState(onAnswer)
    var given by remember(permission) { mutableStateOf(context.may(permission)) }
    var forGood by rememberSaveable(permission) { mutableStateOf(false) }
    var askedAt by remember { mutableLongStateOf(0L) }

    fun explains() = activity?.shouldShowRequestPermissionRationale(permission) == true
    var explained by remember { mutableStateOf(false) }
    val asking =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { yes ->
            given = yes
            // Nothing says outright that the phone will not ask again. It answers in no time then, or has just stopped to ask for reasons.
            val atOnce = SystemClock.elapsedRealtime() - askedAt < NOBODY_IS_SO_QUICK_MS
            forGood = !yes && !explains() && (explained || atOnce)
            answered(yes)
        }
    LifecycleResumeEffect(permission) {
        val now = context.may(permission)
        if (now != given) {
            given = now
            answered(now)
        }
        onPauseOrDispose {}
    }
    return remember(permission, given, forGood) {
        Leave(given, forGood) {
            if (forGood) {
                context.openSettings()
            } else {
                explained = explains()
                askedAt = SystemClock.elapsedRealtime()
                asking.launch(permission)
            }
        }
    }
}

private const val NOBODY_IS_SO_QUICK_MS = 300

private fun Context.may(permission: String) = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

/** The page of this app in the phone's settings. */
fun Context.openSettings() = startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
