package dev.dkk115.coy.dev

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import dev.dkk115.coy.CoyApp

/** A released app has no way in for developers. */
object DevDoor {
    @Suppress("UNUSED_PARAMETER")
    fun connect(app: CoyApp) = Unit

    @Suppress("UNUSED_PARAMETER")
    fun releases(app: CoyApp): String? = null

    @Composable
    fun knock(): Modifier = Modifier
}
