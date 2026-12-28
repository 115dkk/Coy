package dev.dkk115.coy.store

import dev.dkk115.coy.update.Version
import kotlinx.coroutines.cancel
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.ParameterizedRobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.w3c.dom.Element
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

private val records get() = File(requireNotNull(System.getProperty("coy.kept")))
private val after get() = System.getProperty("coy.keptAfter")
private const val TODAY = "today"
private const val COMMAND = "./gradlew :app:testDebugUnitTest --tests '*KeptTest' -PkeptAfter=<last-release>"

@RunWith(ParameterizedRobolectricTestRunner::class)
@Config(sdk = [37], application = KeptApp::class)
class KeptTest(private val name: String) {
    private val app get() = RuntimeEnvironment.getApplication() as KeptApp

    @After
    fun stop() = app.scope.cancel()

    @Test
    fun `the phone finds what it kept and records what it writes`() {
        if (name == TODAY) {
            app.usePhone()
            today()
        } else {
            val record = records.resolve(name)
            copyHome(record, app.dataDir, "@files@", app.filesDir.path)
            app.start()
            contains(JSONObject(record.resolve("says.json").readText()), says(app), name)
        }
    }

    private fun today() {
        val now = shape(app.dataDir)
        val version = after
        val record =
            if (version == null) {
                newestFirst().firstOrNull() ?: error("No record yet. Run $COMMAND")
            } else {
                requireNotNull(Version.read(version))
                checkCoverage(app.dataDir, now)
                records.resolve("after-$version").also {
                    val state = says(app)
                    check(it.deleteRecursively())
                    copyHome(app.dataDir, it, app.filesDir.path, "@files@")
                    it.resolve("says.json").writeText(state.toString(2) + "\n")
                }
            }
        val before = shape(record)
        val path = (before.keys + now.keys).firstOrNull { before[it] != now[it] }
        if (path != null) error("The app writes something new ($path: was ${before[path] ?: "missing"}, now ${now[path] ?: "missing"}); run $COMMAND")
        checkCoverage(record, before)
    }

    private fun checkCoverage(root: File, written: Map<String, String>) {
        for (pref in app.opened) {
            check(written.keys.any { it.startsWith("shared_prefs/$pref.xml/") }) { "Use $pref in the script and run $COMMAND" }
        }
        for (entry in app.filesDir.listFiles().orEmpty()) {
            val kept = root.resolve("files").resolve(entry.name)
            check(kept.walk().any { it.hasContent() }) { "Use files/${entry.name} in the script and run $COMMAND" }
        }
    }

    companion object {
        private fun newestFirst() = records
            .listFiles()
            .orEmpty()
            .filter { it.isDirectory && it.name.startsWith("after-") }
            .sortedByDescending { requireNotNull(Version.read(it.name.removePrefix("after-"))) }

        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        fun homes(): List<Array<String>> = (newestFirst().map { it.name }.filterNot { it == "after-$after" } + TODAY).map { arrayOf(it) }
    }
}

private fun File.hasContent(): Boolean {
    if (!isFile || length() == 0L) return false
    if (extension != "json") return true
    return when (val value = JSONTokener(readText()).nextValue()) {
        is JSONObject -> value.length() > 0
        is JSONArray -> value.length() > 0
        else -> value != JSONObject.NULL
    }
}

private fun files(root: File) = listOf("files", "shared_prefs").asSequence().flatMap { root.resolve(it).walk() }.filter { it.isFile }

// A picture's address includes Android's private folder, different in every Robolectric process.
private fun copyHome(from: File, to: File, old: String, new: String) {
    for (file in files(from)) {
        val target = to.resolve(file.relativeTo(from))
        target.parentFile!!.mkdirs()
        if (file.extension == "json") {
            fun escaped(path: String) = JSONObject.quote(path).removeSurrounding("\"")
            target.writeText(file.readText().replace(escaped(old), escaped(new)))
        } else {
            file.copyTo(target)
        }
    }
}

private fun contains(was: Any, now: Any?, path: String) {
    when {
        was is JSONObject && now is JSONObject -> {
            was.keys().forEach { contains(was.get(it), now.opt(it), "$path.$it") }
        }

        was is JSONArray && now is JSONArray -> {
            val items = (0 until now.length()).map { now.get(it) }
            repeat(was.length()) { index ->
                val old = was.get(index)
                val id = (old as? JSONObject)?.opt("id") as? String
                val current = if (id == null) now.opt(index) else items.find { (it as? JSONObject)?.opt("id") == id }
                contains(old, current, "$path[${id ?: index}]")
            }
        }

        was is Number && now is Number && was.toString() == now.toString() -> {
            return
        }

        now == null && was === JSONObject.NULL -> {
            return
        }

        now == null || was != now -> {
            error("$path: was <$was>, now <${now ?: "missing"}>")
        }
    }
}

private fun shape(root: File) = sortedMapOf<String, String>().apply {
    for (file in files(root)) {
        val path = file.relativeTo(root).invariantSeparatorsPath
        this[path] = "file"
        when {
            path.startsWith("shared_prefs/") -> {
                val xml = DocumentBuilderFactory.newInstance().apply { setFeature("http://apache.org/xml/features/disallow-doctype-decl", true) }
                val children = xml.newDocumentBuilder().parse(file).documentElement.childNodes
                repeat(children.length) {
                    val child = children.item(it) as? Element ?: return@repeat
                    val key = "$path/${child.getAttribute("name")}"
                    this[key] = child.tagName
                    if (child.tagName == "string" && child.textContent.startsWith("{")) jsonShape("$key.json", JSONObject(child.textContent))
                }
            }

            file.extension == "json" -> {
                jsonShape(path, JSONTokener(file.readText()).nextValue())
            }
        }
    }
}

private fun MutableMap<String, String>.jsonShape(path: String, value: Any) {
    this[path] =
        when (value) {
            is JSONObject -> "object"
            is JSONArray -> "array"
            is Number -> "number"
            is Boolean -> "boolean"
            is String -> "string"
            else -> "null"
        }
    when (value) {
        is JSONObject -> value.keys().forEach { jsonShape("$path.$it", value.get(it)) }
        is JSONArray -> repeat(value.length()) { jsonShape("$path[$it]", value.get(it)) }
    }
}
