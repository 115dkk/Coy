package dev.dkk115.coy.ui

import android.app.Application
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.os.Parcel
import android.os.Parcelable
import dev.dkk115.coy.ui.files.Shared
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** What an intent of another app can carry. Any app may send one, and what cannot be read ends the sheet and not Coy. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31, 37], application = Application::class)
class SharedTest {
    /** Something of the other app's own, which nobody else can read. */
    class Own : Parcelable {
        override fun describeContents() = 0

        override fun writeToParcel(dest: Parcel, flags: Int) = dest.writeInt(1)
    }

    private val one = Uri.parse("content://other.app/1")

    /** The intent as it comes over from another app. */
    private fun Intent.arrived(): Intent {
        val parcel = Parcel.obtain()
        writeToParcel(parcel, 0)
        parcel.setDataPosition(0)
        return Intent.CREATOR.createFromParcel(parcel).also { parcel.recycle() }
    }

    private fun of(intent: Intent) = Shared.of(intent.arrived(), "dev.dkk115.coy")

    @Test
    fun `something that nobody can read beside the file does not hide it`() {
        val send = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, one).putExtra("own", Own())
        // As the phone does it on the way.
        send.clipData = ClipData.newRawUri(null, one)
        assertEquals(listOf(one), of(send)?.files)
        assertNull(of(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, Own())))
    }

    @Test
    fun `what is no address is none`() {
        assertNull(of(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, "content://other.app/1")))
        assertNull(of(Intent(Intent.ACTION_SEND_MULTIPLE).putStringArrayListExtra(Intent.EXTRA_STREAM, arrayListOf("a", "b"))))
        val holes = ArrayList<Uri?>(listOf(null, one, null))
        assertEquals(listOf(one), of(Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, holes))?.files)
        assertNull(of(Intent(Intent.ACTION_SEND)))
    }
}
