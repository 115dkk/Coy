package dev.dkk115.coy.ui

import dev.dkk115.coy.model.FolderPlace
import dev.dkk115.coy.model.FolderPlace.Kind
import dev.dkk115.coy.model.FolderTrouble
import dev.dkk115.coy.model.FolderView
import dev.dkk115.coy.model.FolderWay
import dev.dkk115.coy.ui.folders.FoldersActions
import dev.dkk115.coy.ui.folders.FoldersScreen
import dev.dkk115.coy.ui.folders.FoldersShown
import dev.dkk115.coy.ui.folders.NewFolder

private const val WORK = "D:\\work"

private fun inside(vararg names: String, repositories: Set<String> = emptySet()) = names.map { FolderView.Inside(it, "$WORK\\$it", it in repositories) }

private val work =
    FolderView(WORK, "work", "D:\\", inside("2026 분기 보고서", "coy", "good-korean-gpt", "photos", "win-custody", repositories = setOf("coy", "win-custody")))

private val places =
    listOf(
        FolderPlace(Kind.Home, "C:\\Users\\mina", "mina"),
        FolderPlace(Kind.Desktop, "C:\\Users\\mina\\OneDrive\\바탕 화면", "바탕 화면"),
        FolderPlace(Kind.Documents, "C:\\Users\\mina\\Documents", "Documents"),
        FolderPlace(Kind.Downloads, "E:\\Downloads", "Downloads"),
        FolderPlace(Kind.Drive, "C:\\", ""),
        FolderPlace(Kind.Drive, "D:\\", "Work"),
        FolderPlace(Kind.Drive, "E:\\", "Samsung SSD 990"),
    )

private fun folders(view: FolderView? = work, trouble: FolderTrouble? = null, open: Boolean = false, more: FoldersShown.() -> FoldersShown = { this }): Screen =
    { shown, _ -> FoldersScreen(FoldersShown(shown.name, view?.path ?: WORK, view, trouble, places).more(), FoldersActions(), open = open) }

/** The folders of a computer in every state. */
internal val FOLDERS: Map<String, Screen> =
    linkedMapOf(
        "folders" to folders(),
        "folders-places" to folders(open = true),
        "folders-drive" to folders(FolderView("D:\\", "D:\\", null, listOf(FolderView.Inside("work", WORK)))),
        "folders-computer" to folders(null) { copy(at = FolderWay.COMPUTER) },
        "folders-many" to
            folders(FolderView(WORK, "work", "D:\\", inside(*Array(40) { "a-folder-with-a-name-that-does-not-end-soon-$it" }), hasMore = true)),
        "folders-empty" to folders(work.copy(inside = emptyList())),
        "folders-denied" to folders(null, FolderTrouble.Denied),
        "folders-old" to folders(null, FolderTrouble.OldComputer) { copy(places = null) },
        "folders-new" to folders { copy(naming = NewFolder()) },
        "folders-new-taken" to folders { copy(naming = NewFolder(unmade = FolderTrouble.Taken)) },
        "folders-unchosen" to folders { copy(unchosen = FolderTrouble.Away) },
    )
