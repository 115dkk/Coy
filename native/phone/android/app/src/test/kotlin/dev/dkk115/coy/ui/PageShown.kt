package dev.dkk115.coy.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.model.PageTrouble
import dev.dkk115.coy.ui.page.PageActions
import dev.dkk115.coy.ui.page.PageScreen
import dev.dkk115.coy.ui.page.PageShown
import dev.dkk115.coy.ui.theme.Type

private const val ADDRESS = "http://localhost:5173/orders/2026-12?page=3"

private fun page(more: PageShown.() -> PageShown = { this }): Screen = { shown, _ ->
    PageScreen(PageShown(shown.name, ADDRESS, "Orders of December").more(), PageActions()) {
        // The browser draws here. It is white, as every page is that says nothing of a colour.
        Box(Modifier.fillMaxSize().background(Color.White)) { Text("The page", Modifier.padding(16.dp), Color.Black, style = Type.body) }
    }
}

/** A page of the computer in every state. */
internal val PAGES: Map<String, Screen> =
    linkedMapOf(
        "page" to page(),
        "page-loading" to page { copy(title = null, loaded = 0.4f) },
        "page-file" to page { copy(hasOffered = true) },
        "page-nobody" to page { copy(title = null, trouble = PageTrouble.Nobody) },
        "page-own" to page { copy(title = null, trouble = PageTrouble.Own) },
        "page-old" to page { copy(title = null, trouble = PageTrouble.OldComputer) },
        "page-view" to page { copy(title = null, trouble = PageTrouble.OldView) },
    )
