package dev.dkk115.coy.core

import dev.dkk115.coy.model.FolderTrouble
import dev.dkk115.coy.model.FolderView
import dev.dkk115.coy.model.FolderPlace as ModelFolderPlace

internal fun FolderPlace.toModel() = ModelFolderPlace(
    when (kind) {
        FolderPlaceKind.HOME -> ModelFolderPlace.Kind.Home
        FolderPlaceKind.DESKTOP -> ModelFolderPlace.Kind.Desktop
        FolderPlaceKind.DOCUMENTS -> ModelFolderPlace.Kind.Documents
        FolderPlaceKind.DOWNLOADS -> ModelFolderPlace.Kind.Downloads
        FolderPlaceKind.DRIVE -> ModelFolderPlace.Kind.Drive
    },
    path,
    name,
)

internal fun FolderShown.toModel() = FolderView(path, name, parent, folders.map { FolderView.Inside(it.name, it.path, it.isRepository) }, hasMore)

internal fun FolderFailure.toModel() = when (this) {
    is FolderFailure.OldComputer -> FolderTrouble.OldComputer
    is FolderFailure.Gone -> FolderTrouble.Gone
    is FolderFailure.Denied -> FolderTrouble.Denied
    is FolderFailure.Taken -> FolderTrouble.Taken
    is FolderFailure.BadName -> FolderTrouble.BadName
    is FolderFailure.Unwritable -> FolderTrouble.Unwritable
    is FolderFailure.Away -> FolderTrouble.Away
    is FolderFailure.Failed -> FolderTrouble.Failed
}
