package dev.dkk115.coy.update

import org.json.JSONArray
import org.json.JSONObject

/** The lines under the release's Changes since heading, still in Markdown, without the link to all of its commits. */
data class News(val version: String, val changes: String)

data class Offer(val version: String, val size: Long, val address: String, val sha256: String?, val news: List<News>)

/** Like the desktop, we take no build metadata. A version also has to fit into the name of a file. */
internal class Version private constructor(val text: String, private val numbers: List<ULong>, private val suffix: List<String>) : Comparable<Version> {
    private val tries get() = numbers.first() == 0uL || suffix.isNotEmpty()

    fun takes(next: Version, trial: Boolean) = next > this && (tries || (!trial && next.suffix.isEmpty()))

    override fun compareTo(other: Version): Int {
        for (i in numbers.indices) {
            val order = numbers[i].compareTo(other.numbers[i])
            if (order != 0) return order
        }
        if (suffix.isEmpty() != other.suffix.isEmpty()) return if (suffix.isEmpty()) 1 else -1
        for (i in 0 until minOf(suffix.size, other.suffix.size)) {
            val a = suffix[i]
            val b = other.suffix[i]
            if (a == b) continue
            // A number in a suffix has no upper bound. It has no leading zero either.
            val numeric = a.all(Char::isDigit)
            if (numeric != b.all(Char::isDigit)) return if (numeric) -1 else 1
            if (numeric && a.length != b.length) return a.length.compareTo(b.length)
            return a.compareTo(b)
        }
        return suffix.size.compareTo(other.suffix.size)
    }

    companion object {
        private val number = Regex("0|[1-9][0-9]*")
        private val part = Regex("[0-9A-Za-z-]+")

        fun read(text: String): Version? {
            if (text.length !in 5..220) return null
            val numbers = text.substringBefore('-').split('.')
            if (numbers.size != 3 || numbers.any { !number.matches(it) }) return null
            val suffix = if ('-' in text) text.substringAfter('-').split('.') else emptyList()
            if (suffix.any { !part.matches(it) || (it.all(Char::isDigit) && !number.matches(it)) }) return null
            return Version(text, numbers.map { it.toULongOrNull() ?: return null }, suffix)
        }
    }
}

private data class Release(val version: Version, val trial: Boolean, val offer: Offer)

internal fun newest(list: JSONArray, installed: Version, source: Source): Offer? {
    val releases =
        (0 until list.length())
            .mapNotNull { list.optJSONObject(it)?.release(source) }
            .filter { it.version > installed }
            .sortedByDescending { it.version }
            .distinctBy { it.version.text }
    val next = releases.indexOfFirst { installed.takes(it.version, it.trial) }
    if (next < 0) return null
    return releases[next].offer.copy(news = releases.drop(next).flatMap { it.offer.news })
}

private fun JSONObject.release(source: Source): Release? {
    if (opt("draft") != false) return null
    val trial = opt("prerelease") as? Boolean ?: return null
    val tag = opt("tag_name") as? String ?: return null
    if (!tag.startsWith('v')) return null
    val version = Version.read(tag.drop(1)) ?: return null
    val name = "coy-phone-${version.text}.apk"
    val assets = optJSONArray("assets") ?: return null
    val asset =
        (0 until assets.length()).firstNotNullOfOrNull { index ->
            assets.optJSONObject(index)?.takeIf { it.opt("name") == name && it.opt("state") == "uploaded" }
        } ?: return null
    val size = (asset.opt("size") as? Number)?.toString()?.toLongOrNull()?.takeIf { it > 0 } ?: return null
    val address = asset.opt("browser_download_url") as? String ?: return null
    if (!source.allows(address)) return null
    val digest = if (asset.isNull("digest")) null else asset.optString("digest")
    if (digest != null && !digest.matches(Regex("sha256:[a-fA-F0-9]{64}"))) return null
    val news = News(version.text, (opt("body") as? String).orEmpty().changes())
    return Release(version, trial, Offer(version.text, size, address, digest?.substringAfter(':'), listOf(news)))
}

private fun String.changes() = lineSequence()
    .dropWhile { !it.startsWith("## Changes since") }
    .drop(1)
    .takeWhile { !it.startsWith("## ") && !it.startsWith("# ") }
    .filterNot { it.startsWith("[Every commit](") }
    .joinToString("\n")
    .trim()

/** Only the offer is kept, not the list with every asset of every platform. */
internal fun Offer.record() = JSONObject()
    .put("version", version)
    .put("size", size)
    .put("address", address)
    .put("sha256", sha256)
    .put("news", JSONArray(news.map { JSONObject().put("version", it.version).put("changes", it.changes) }))
    .toString()

internal fun remembered(record: String, installed: Version, source: Source): Offer? = runCatching {
    val json = JSONObject(record)
    val next = Version.read(json.getString("version")) ?: return null
    val size = json.getLong("size")
    val address = json.getString("address")
    if (size <= 0 || !installed.takes(next, false) || !source.allows(address)) return null
    val news = json.getJSONArray("news")
    val lines = List(news.length()) { news.getJSONObject(it).run { News(getString("version"), getString("changes")) } }
    Offer(next.text, size, address, if (json.isNull("sha256")) null else json.getString("sha256"), lines)
}.getOrNull()
