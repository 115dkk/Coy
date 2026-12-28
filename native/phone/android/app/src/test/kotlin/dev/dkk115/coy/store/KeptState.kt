package dev.dkk115.coy.store

import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.Parcels
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.update.Update
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

private fun fields(vararg entries: Pair<String, Any?>) = JSONObject().apply {
    entries.forEach { (key, value) -> put(key, value ?: JSONObject.NULL) }
}

private fun ModelChoice.says() = fields("provider" to provider, "model" to model, "effort" to effort)

private fun File.digest() = takeIf { it.isFile }?.let {
    MessageDigest.getInstance("SHA-256").digest(readBytes()).joinToString("") { "%02x".format(it) }
}

private fun Piece.says() = fields(
    "id" to id,
    "name" to name,
    "landed" to landed,
    "source" to source,
    "metered" to metered,
    "picture" to
        inside?.let {
            fields("mime" to it.mime, "bytes" to it.bytes, "state" to it.state.name, "digest" to File(it.path).digest())
        },
)

private fun Outgoing.says() = fields(
    "id" to id,
    "computer" to computer,
    "session" to session,
    "folder" to folder,
    "task" to task,
    "text" to text,
    "at" to at,
    // A send interrupted by the restart might have arrived.
    "state" to (if (state == Outgoing.State.Going) Outgoing.State.Unsure else state).name,
    "name" to name,
    "opening" to opening,
    "model" to model?.says(),
    "ultracode" to ultracode,
    "files" to JSONArray(files.map { it.says() }),
    "refused" to refusedFile?.let { fields("name" to it.name, "why" to it.why.name) },
)

private fun KeptApp.computersSeen() = JSONObject().apply {
    cores.computers.value.sortedBy { it.id }.forEach { computer ->
        val sessions =
            computer.sessions.map {
                fields(
                    "id" to it.ref.session,
                    "title" to it.title,
                    "begins" to it.begins,
                    "folder" to it.folder,
                    "at" to it.activeAt,
                    "working" to it.working,
                    "said" to it.said,
                )
            }
        put(computer.id, fields("name" to computer.name, "lastThere" to (if (computer.there) time else computer.lastThere), "sessions" to JSONArray(sessions)))
    }
}

private fun KeptApp.usesLoan(): Boolean {
    val loan = Parcel(FileRef("home", "loan"), false, "notes.txt", 10, stage = Stage.Waiting)
    return porter.borrows(Passing(files = mapOf("home" to Parcels(listOf(loan)))))
}

private fun KeptApp.settings() = fields(
    "theme" to looks.state.value.theme.name,
    "textScale" to looks.state.value.textScale,
    "lock" to lock.on.value,
    "stay" to keepsConnected.value,
    "models" to JSONObject(models.chosen.value.mapValues { it.value.says() }),
    "landing" to landing.value?.toString(),
    "mobile" to porter.asking.value.name,
    "words" to JSONObject(porter.passing.value.words.toSortedMap().mapValues { it.value.name }),
    "hidden" to JSONArray(porter.passing.value.hidden.sorted()),
    "borrows" to usesLoan(),
    "copies" to JSONObject(sources.copied().sorted().associateWith { sources.held(it) }),
)

private fun KeptApp.updateSeen() = fields(
    "automatic" to updates.looks.value,
    "asked" to updates.asked.value,
    "offer" to
        (updates.state.value as? Update.Found)?.offer?.let { offer ->
            fields(
                "version" to offer.version,
                "size" to offer.size,
                "address" to offer.address,
                "sha256" to offer.sha256,
                "news" to JSONArray(offer.news.map { fields("version" to it.version, "changes" to it.changes) }),
            )
        },
)

internal fun says(app: KeptApp) = with(app) {
    fields(
        "drafts" to
            fields(
                "task" to drafts.task().text.toString(),
                "home" to drafts.message(home).text.toString(),
                "work" to drafts.message(work).text.toString(),
                "side" to drafts.sideChat(work).text.toString(),
                "answer" to drafts.answer(question, 1).text.toString(),
            ),
        "outbox" to JSONArray(outbox.all.value.map { it.says() }),
        "attachments" to
            JSONObject(
                attaching.all.value
                    .mapKeys { (slot, _) ->
                        when (slot) {
                            Slot.Task -> "task"
                            is Slot.Talk -> "${slot.ref.computer}/${slot.ref.session}"
                        }
                    }.mapValues { (_, pieces) -> JSONArray(pieces.map { it.says() }) },
            ),
        "settings" to settings(),
        "computers" to computersSeen(),
        "trouble" to computers.trouble.value?.name,
        "marks" to fields("pair1" to marks.markOf("pair1"), "pair2" to marks.markOf("pair2")),
        "last" to JSONObject(lastTalks.all().sortedBy { it.ref.computer }.associate { it.ref.computer to fields("session" to it.ref.session, "at" to it.at) }),
        "updates" to updateSeen(),
    )
}
