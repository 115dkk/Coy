package dev.dkk115.coy.ui.parts

import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import dev.dkk115.coy.ui.theme.Coy

/** Something that is chosen or read over the screen, and is put away by drawing it down. It is as high as what is in it, at once. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Sheet(onClose: () -> Unit, content: @Composable () -> Unit) {
    val colors = Coy.colors
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) { content() }
}
