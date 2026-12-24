package dev.dkk115.coy.core

import android.Manifest
import android.app.Application
import android.content.ContentProvider
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.pm.ProviderInfo
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.DocumentsProvider
import android.provider.MediaStore
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.io.FileNotFoundException

/**
 * As much of the phone's own store of files as the app uses, by its rules: an entry that is pending is hidden and has seven days from when it was
 * last called so, and a name that is taken gets a number of the phone's making.
 */
class FakeMediaStore : ContentProvider() {
    class Entry(var name: String, var kind: String?, val folder: String, var pending: Boolean, var until: Long, val file: File)

    val entries = LinkedHashMap<Long, Entry>()
    var now = 0L
    lateinit var disk: File
    private var last = 0L

    /** The files that others have put there, which the store knows and this app may not read. */
    val others = ArrayList<String>()

    /** The night comes. */
    fun tidy() = entries.values.removeAll { it.pending && it.until < now }

    fun shown() = entries.values.filter { !it.pending }.map { "${it.folder}${it.name}" }

    private fun free(name: String, but: Entry?): String {
        val taken = entries.values.filter { it !== but && !it.pending }.map { it.name } + others
        val (stem, ending) = name.substringBeforeLast('.') to name.substringAfterLast('.')
        return generateSequence(0) { it + 1 }.map { if (it == 0) name else "$stem ($it).$ending" }.first { it !in taken }
    }

    override fun onCreate() = true

    override fun insert(uri: Uri, values: ContentValues?): Uri {
        val id = ++last
        val pending = values!!.getAsInteger(MediaStore.MediaColumns.IS_PENDING) == 1
        val name = values.getAsString(MediaStore.MediaColumns.DISPLAY_NAME)
        assertFalse("a hidden name is not kept", name.startsWith("."))
        val folder = values.getAsString(MediaStore.MediaColumns.RELATIVE_PATH)
        entries[id] =
            Entry(name, values.getAsString(MediaStore.MediaColumns.MIME_TYPE), folder, pending, now + WEEK, File(disk, "$id").apply { createNewFile() })
        return ContentUris.withAppendedId(uri, id)
    }

    private fun one(uri: Uri) = uri.lastPathSegment?.toLongOrNull()?.let(entries::get)

    override fun update(uri: Uri, values: ContentValues?, extras: Bundle?): Int {
        val entry = one(uri) ?: return 0
        values!!.getAsInteger(MediaStore.MediaColumns.IS_PENDING)?.let {
            entry.pending = it == 1
            entry.until = now + WEEK
        }
        values.getAsString(MediaStore.MediaColumns.DISPLAY_NAME)?.let { entry.name = free(it, entry) }
        values.getAsString(MediaStore.MediaColumns.MIME_TYPE)?.let { entry.kind = it }
        return 1
    }

    override fun update(uri: Uri, values: ContentValues?, where: String?, args: Array<String>?) = update(uri, values, null)

    override fun delete(uri: Uri, extras: Bundle?): Int = if (entries.remove(uri.lastPathSegment?.toLongOrNull()) == null) 0 else 1

    override fun delete(uri: Uri, where: String?, args: Array<String>?) = delete(uri, null)

    override fun query(uri: Uri, columns: Array<String>?, extras: Bundle?, signal: CancellationSignal?): Cursor {
        val some =
            if (uri.lastPathSegment?.toLongOrNull() != null) {
                entries.filterKeys { it == ContentUris.parseId(uri) }
            } else {
                assertEquals(MediaStore.MATCH_ONLY, extras?.getInt(MediaStore.QUERY_ARG_MATCH_PENDING))
                entries.filterValues { it.pending }
            }
        return MatrixCursor(columns).apply {
            for ((id, entry) in some) {
                addRow(
                    columns!!.map {
                        when (it) {
                            MediaStore.MediaColumns._ID -> id
                            MediaStore.MediaColumns.IS_PENDING -> if (entry.pending) 1 else 0
                            MediaStore.MediaColumns.DISPLAY_NAME -> entry.name
                            else -> throw IllegalArgumentException(it)
                        }
                    },
                )
            }
        }
    }

    override fun query(uri: Uri, columns: Array<String>?, where: String?, args: Array<String>?, order: String?) = query(uri, columns, null, null)

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val entry = one(uri) ?: throw FileNotFoundException("$uri")
        assertEquals("nothing is cut before the library says so", "rw", mode)
        return ParcelFileDescriptor.open(entry.file, ParcelFileDescriptor.parseMode(mode))
    }

    override fun getType(uri: Uri): String? = one(uri)?.kind

    companion object {
        const val WEEK = 7 * 24 * 60 * 60_000L
    }
}

/** A folder that the person chose, as the phone's own provider of documents gives it. A document has another address with each name. */
class FakeDocuments : DocumentsProvider() {
    lateinit var disk: File

    /** The card is in the phone, and the app may use the folder. */
    var there = true
    var allowed = true

    private fun file(id: String): File {
        if (!allowed) throw SecurityException("no leave for $id")
        if (!there) throw FileNotFoundException("no root for $id")
        return File(disk, id.substringAfter(':'))
    }

    private fun known(id: String) = file(id).also { if (!it.exists()) throw FileNotFoundException(id) }

    private fun cursor(files: List<File>, columns: Array<String>?) = MatrixCursor(columns).apply {
        files.forEach { file -> addRow(columns!!.map { if (it == Document.COLUMN_DISPLAY_NAME) file.name else throw IllegalArgumentException(it) }) }
    }

    override fun onCreate() = true

    override fun isChildDocument(parent: String, id: String) = true

    override fun queryRoots(columns: Array<String>?) = throw IllegalStateException()

    override fun queryChildDocuments(id: String, columns: Array<String>?, order: String?) = cursor(known(id).listFiles().orEmpty().toList(), columns)

    override fun queryDocument(id: String, columns: Array<String>?) = cursor(listOf(known(id)), columns)

    override fun openDocument(id: String, mode: String, signal: CancellationSignal?): ParcelFileDescriptor =
        ParcelFileDescriptor.open(known(id), ParcelFileDescriptor.parseMode(mode))

    override fun createDocument(parent: String, kind: String, name: String): String {
        known(parent)
        return "$parent/$name".also { check(file(it).createNewFile()) }
    }

    override fun renameDocument(id: String, name: String): String {
        val next = File(known(id).parentFile, name)
        check(!next.exists() && known(id).renameTo(next))
        return "${id.substringBeforeLast('/')}/$name"
    }

    override fun deleteDocument(id: String) {
        check(known(id).delete())
    }

    companion object {
        const val AUTHORITY = "documents.of.the.phone"
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31, 37], application = Application::class)
class SharedFolderTest {
    @get:Rule val temporary = TemporaryFolder()

    private val context = ApplicationProvider.getApplicationContext<Context>()
    private lateinit var store: FakeMediaStore

    private fun folder() = SharedFolder(context, { null }, Sources(context, File(temporary.root, "outgoing")), handOver = { it.fd })

    @Before
    fun shelf() {
        store = Robolectric.setupContentProvider(FakeMediaStore::class.java, MediaStore.AUTHORITY)
        store.disk = temporary.root
    }

    @Test
    fun `a file is hidden until it is whole and then lies in Download, Coy, as what it is`() {
        val place = folder().create("0a")
        assertTrue(store.shown().isEmpty())
        assertTrue(folder().open(place) >= 0)
        val landed = folder().land(place, "film.mp4")!!
        assertEquals(LandedFile("film.mp4", place), landed)
        assertEquals(listOf("Download/Coy/film.mp4"), store.shown())
        assertEquals("video/mp4", store.entries.values.single().kind)
    }

    @Test
    fun `what has landed is not opened again, not hidden again and not thrown away`() {
        val place = folder().create("0a")
        folder().land(place, "a.txt")
        assertThrows(DrawerFailure.Gone::class.java) { folder().open(place) }
        folder().discard(place)
        assertEquals(listOf("Download/Coy/a.txt"), store.shown())
    }

    @Test
    fun `a name that is taken is said to be, and another app that is faster loses nothing`() {
        @Suppress("DEPRECATION")
        val there = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Coy")
        there.mkdirs()
        File(there, "a.tar.gz").writeText("somebody else's")
        val place = folder().create("0a")
        assertNull("the library thinks of the next name", folder().land(place, "a.tar.gz"))
        store.others += "a (2).tar.gz"
        assertEquals("a (2).tar (1).gz", folder().land(place, "a (2).tar.gz")?.name)
    }

    @Test
    fun `a file that is worked on is not tidied away, however long it takes`() {
        val place = folder().create("0a")
        repeat(5) {
            store.now += FakeMediaStore.WEEK - 1
            folder().open(place)
            store.tidy()
        }
        store.now += FakeMediaStore.WEEK + 1
        store.tidy()
        assertThrows("the library begins it anew", DrawerFailure.Gone::class.java) { folder().open(place) }
        folder().discard(place)
    }

    @Test
    fun `each start keeps what is wanted and throws away what nobody knows of`() {
        val (wanted, lost, landed) = List(3) { folder().create("0$it") }
        folder().land(landed, "a.txt")
        store.now += FakeMediaStore.WEEK - 1
        folder().keep(listOf(wanted))
        assertEquals(listOf(wanted, landed), store.entries.keys.map { "${ContentUris.withAppendedId(Uri.parse(wanted.substringBeforeLast('/')), it)}" })
        assertFalse(lost in store.entries.keys.map { "$it" })
        store.now += FakeMediaStore.WEEK - 1
        store.tidy()
        assertTrue(folder().open(wanted) >= 0)
    }

    private var chosen: Uri? = null

    private fun chosen() = SharedFolder(context, { chosen }, Sources(context, File(temporary.root, "outgoing")), handOver = { it.fd })

    /** Has the person choose the folder [name] of the memory card. */
    private fun choose(name: String) {
        File(temporary.root, "card/$name").mkdirs()
        chosen = DocumentsContract.buildTreeDocumentUri(FakeDocuments.AUTHORITY, "card:$name")
    }

    private fun documents(): FakeDocuments {
        val about =
            ProviderInfo().apply {
                authority = FakeDocuments.AUTHORITY
                exported = true
                grantUriPermissions = true
                readPermission = Manifest.permission.MANAGE_DOCUMENTS
                writePermission = Manifest.permission.MANAGE_DOCUMENTS
            }
        return Robolectric.buildContentProvider(FakeDocuments::class.java).create(about).get().also { it.disk = File(temporary.root, "card") }
    }

    private fun lies(name: String) = File(temporary.root, "card/$name").list().orEmpty().sorted()

    @Test
    fun `in a folder that was chosen a file is hidden until it is whole, and replaces nothing`() {
        documents()
        choose("Films")
        val place = chosen().create("0a")
        assertEquals(listOf(".coy-0a.part"), lies("Films"))
        assertTrue(chosen().open(place) >= 0)
        File(temporary.root, "card/Films/A.txt").writeText("somebody else's")
        assertNull("a card takes both for one", chosen().land(place, "a.txt"))
        val landed = chosen().land(place, "a (2).txt")!!
        assertEquals("a (2).txt", landed.name)
        assertEquals(listOf("A.txt", "a (2).txt"), lies("Films"))
        assertThrows(DrawerFailure.Gone::class.java) { chosen().open(landed.place) }
        chosen().discard(landed.place)
        assertEquals("the person has it by now", 2, lies("Films").size)
        val other = chosen().create("0b")
        chosen().discard(other)
        chosen().discard(other)
        assertEquals(2, lies("Films").size)
    }

    @Test
    fun `a file goes on in its folder after another was chosen, and begins anew where that one is lost`() {
        val documents = documents()
        choose("Films")
        val place = chosen().create("0a")
        choose("Music")
        assertTrue(chosen().open(place) >= 0)
        documents.allowed = false
        assertThrows("nobody could ever write there again", DrawerFailure.Gone::class.java) { chosen().open(place) }
        chosen().discard(place)
        documents.allowed = true
        File(temporary.root, "card/Films").deleteRecursively()
        assertThrows(DrawerFailure.Gone::class.java) { chosen().open(place) }
    }

    @Test
    fun `a file whose memory card is out waits for it with what it has`() {
        val documents = documents()
        choose("Films")
        val place = chosen().create("0a")
        for (away in listOf<(Boolean) -> Unit>({ documents.there = !it }, { documents.allowed = !it })) {
            away(true)
            assertThrows(DrawerFailure.Failed::class.java) { chosen().open(place) }
            assertThrows(DrawerFailure.Failed::class.java) { chosen().discard(place) }
            away(false)
            assertTrue(chosen().open(place) >= 0)
        }
        File(temporary.root, "card/Films/.coy-0a.part").delete()
        assertThrows("the person has thrown it away", DrawerFailure.Gone::class.java) { chosen().open(place) }
    }

    @Test
    fun `what an app says of a file is taken for what it is`() {
        assertEquals("application/vnd.android.package-archive", kindOf("coy.APK"))
        assertEquals("application/octet-stream", kindOf("core"))
        assertEquals("application/octet-stream", kindOf("a.notakind"))
    }
}
