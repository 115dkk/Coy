package dev.dkk115.coy.core

import dev.dkk115.coy.model.FileAt
import dev.dkk115.coy.model.SeenTrouble
import dev.dkk115.coy.model.SeenFile as ModelSeenFile
import dev.dkk115.coy.model.SeenKind as ModelSeenKind
import dev.dkk115.coy.model.SeenPage as ModelSeenPage
import dev.dkk115.coy.model.SeenPicture as ModelSeenPicture
import dev.dkk115.coy.model.SeenText as ModelSeenText

/** The file of a computer that [url] names; null for an address that leads elsewhere. */
fun fileIn(url: String): FileAt? = fileLink(url)?.let { FileAt(it.path, it.line?.toInt()) }

internal fun SeenFile.toModel() = ModelSeenFile(
    root,
    rel,
    path,
    name,
    folder,
    when (kind) {
        SeenKind.TEXT -> ModelSeenKind.Text
        SeenKind.MARKDOWN -> ModelSeenKind.Markdown
        SeenKind.PICTURE -> ModelSeenKind.Picture
        SeenKind.DOCUMENT -> ModelSeenKind.Document
        SeenKind.OTHER -> ModelSeenKind.Other
    },
    size.toLong(),
    changed,
)

internal fun ModelSeenFile.toCore() = SeenFile(
    root,
    rel,
    path,
    name,
    folder,
    when (kind) {
        ModelSeenKind.Text -> SeenKind.TEXT
        ModelSeenKind.Markdown -> SeenKind.MARKDOWN
        ModelSeenKind.Picture -> SeenKind.PICTURE
        ModelSeenKind.Document -> SeenKind.DOCUMENT
        ModelSeenKind.Other -> SeenKind.OTHER
    },
    size.toULong(),
    changed,
)

internal fun SeenText.toModel() = ModelSeenText(text, next?.toInt(), isBinary)

internal fun SeenPicture.toModel() = ModelSeenPicture(bytes, width.toInt(), height.toInt())

internal fun SeenPage.toModel() = ModelSeenPage(count.toInt(), width.toInt(), height.toInt(), bytes, revision)

internal fun SeenFailure.toModel(): SeenTrouble = when (this) {
    is SeenFailure.OldComputer -> SeenTrouble.OldComputer
    is SeenFailure.Gone -> SeenTrouble.Gone
    is SeenFailure.NotAFile -> SeenTrouble.NotAFile
    is SeenFailure.Outside -> SeenTrouble.Outside
    is SeenFailure.Denied -> SeenTrouble.Denied
    is SeenFailure.TooLarge -> SeenTrouble.TooLarge
    is SeenFailure.NoOffice -> SeenTrouble.NoOffice
    is SeenFailure.Password -> SeenTrouble.Password(wrong)
    is SeenFailure.Locked -> SeenTrouble.Locked
    is SeenFailure.Damaged -> SeenTrouble.Damaged(detail)
    is SeenFailure.Away -> SeenTrouble.Away
    is SeenFailure.Failed -> SeenTrouble.Failed
}
