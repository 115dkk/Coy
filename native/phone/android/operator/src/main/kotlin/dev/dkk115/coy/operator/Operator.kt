package dev.dkk115.coy.operator

import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Instrumentation
import android.app.UiAutomation
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Intent
import android.graphics.Rect
import android.net.LocalServerSocket
import android.net.LocalSocket
import android.net.Uri
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.MediaStore
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import org.json.JSONArray
import org.json.JSONObject

/**
 * Looks at the screen and touches it for the phone lab, as a person would: it sees what a screen reader sees, in every window, and its
 * touches go where a finger's go. It knows nothing of Coy.
 *
 * `am instrument -w dev.dkk115.coy.operator/.Operator` runs it until it is killed. It listens on the local socket `coy-operator`, takes a
 * line of JSON for each thing to do, and answers each with one. The script on the other side has the whole of the story.
 */
class Operator : Instrumentation() {
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        start()
    }

    override fun onStart() {
        super.onStart()
        val eyes = uiAutomation
        eyes.serviceInfo = eyes.serviceInfo.apply { flags = flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS }
        val door = LocalServerSocket("coy-operator")
        while (true) door.accept().use { serve(eyes, it) }
    }

    private fun serve(eyes: UiAutomation, line: LocalSocket) {
        val out = line.outputStream.bufferedWriter()
        line.inputStream.bufferedReader().forEachLine { asked ->
            val answer =
                try {
                    act(eyes, JSONObject(asked))
                } catch (failure: Exception) {
                    // What cannot be done, because the screen has changed meanwhile, is for the script to try again.
                    JSONObject().put("error", failure.toString())
                }
            out.write(answer.toString())
            out.write("\n")
            out.flush()
        }
    }

    private fun act(eyes: UiAutomation, asked: JSONObject): JSONObject = when (val what = asked.getString("do")) {
        "look" -> {
            JSONObject().put("nodes", look(eyes))
        }

        "tap" -> {
            touch(eyes, listOf(asked.point("x", "y")), hold = asked.optLong("hold", 60))
            JSONObject()
        }

        "swipe" -> {
            touch(eyes, listOf(asked.point("x", "y"), asked.point("toX", "toY")), hold = asked.optLong("hold", 300))
            JSONObject()
        }

        "type" -> {
            val text = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, asked.getString("text")) }
            val done = at(eyes, asked.getString("node")).performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text)
            JSONObject().put("done", done)
        }

        "share" -> {
            share(eyes, asked.getString("file"), asked.getString("name"), asked.getString("type"))
            JSONObject()
        }

        "paste" -> {
            copy(eyes, asked.getString("file"), asked.getString("name"), asked.getString("type"))
            JSONObject().put("done", at(eyes, asked.getString("node")).performAction(AccessibilityNodeInfo.ACTION_PASTE))
        }

        else -> {
            throw IllegalArgumentException("nobody knows how to $what")
        }
    }

    /** Makes a file of its own. [file]: where the shell has it, which may read what an app may not. */
    private fun owned(eyes: UiAutomation, file: String, name: String, type: String): Uri {
        val resolver = targetContext.contentResolver
        val own =
            ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                put(MediaStore.MediaColumns.MIME_TYPE, type)
            }
        val at = checkNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, own)) { "the phone makes no file" }
        ParcelFileDescriptor.AutoCloseInputStream(eyes.executeShellCommand("cat $file")).use { from ->
            checkNotNull(resolver.openOutputStream(at)).use { from.copyTo(it, bufferSize = 1 shl 20) }
        }
        return at
    }

    /** Has a file on the phone's clipboard, which gives whoever pastes it the leave to read it. */
    private fun copy(eyes: UiAutomation, file: String, name: String, type: String) {
        val clip = ClipData.newUri(targetContext.contentResolver, name, owned(eyes, file, name, type))
        targetContext.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
    }

    /** Shares a file as any other app does: one of its own, over the phone's sheet, with the leave to read it for whoever is chosen there. */
    private fun share(eyes: UiAutomation, file: String, name: String, type: String) {
        val at = owned(eyes, file, name, type)
        val send = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, at).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        targetContext.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    private fun JSONObject.point(x: String, y: String) = getDouble(x).toFloat() to getDouble(y).toFloat()

    /** Everything that can be seen now, each with the way to it from its window. */
    private fun look(eyes: UiAutomation): JSONArray {
        val seen = JSONArray()
        fun walk(node: AccessibilityNodeInfo, way: String) {
            if (node.isVisibleToUser) {
                val box = Rect().also(node::getBoundsInScreen)
                seen.put(
                    JSONObject()
                        .put("node", way)
                        .put("app", node.packageName)
                        .put("text", node.text?.toString())
                        .put("says", node.contentDescription?.toString())
                        .put("kind", node.className?.toString())
                        .put("box", JSONArray(listOf(box.left, box.top, box.right, box.bottom)))
                        .put("takesTaps", node.isClickable && node.isEnabled)
                        .put("takesText", node.isEditable),
                )
            }
            for (place in 0 until node.childCount) node.getChild(place)?.let { walk(it, "$way.$place") }
        }
        eyes.clearCache()
        eyes.windows.forEachIndexed { place, window -> window.root?.let { walk(it, "$place") } }
        return seen
    }

    private fun at(eyes: UiAutomation, way: String): AccessibilityNodeInfo {
        val places = way.split('.').map(String::toInt)
        val root = eyes.windows[places[0]].root ?: throw IllegalStateException("the window is gone")
        return places.drop(1).fold(root) { node, place -> node.getChild(place) ?: throw IllegalStateException("$way is gone") }
    }

    /** One finger that goes down at the first point, on to the last in [hold] milliseconds, and up there. */
    private fun touch(eyes: UiAutomation, points: List<Pair<Float, Float>>, hold: Long) {
        val down = SystemClock.uptimeMillis()
        fun send(action: Int, x: Float, y: Float) {
            val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0).apply { source = InputDevice.SOURCE_TOUCHSCREEN }
            check(eyes.injectInputEvent(event, true)) { "the touch was not taken" }
            event.recycle()
        }
        val (fromX, fromY) = points.first()
        val (toX, toY) = points.last()
        send(MotionEvent.ACTION_DOWN, fromX, fromY)
        val steps = if (points.size > 1) (hold / STEP).toInt().coerceAtLeast(2) else 0
        for (step in 1..steps) {
            SystemClock.sleep(STEP)
            val part = step.toFloat() / steps
            send(MotionEvent.ACTION_MOVE, fromX + (toX - fromX) * part, fromY + (toY - fromY) * part)
        }
        if (steps == 0) SystemClock.sleep(hold)
        send(MotionEvent.ACTION_UP, toX, toY)
    }

    private companion object {
        /** Between two places of a moving finger, in milliseconds. */
        const val STEP = 16L
    }
}
