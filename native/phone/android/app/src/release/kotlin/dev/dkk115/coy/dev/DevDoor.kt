package dev.dkk115.coy.dev

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import dev.dkk115.coy.CoyApp

/** A released app has no way in for developers. */
object DevDoor {
    @Suppress("UNUSED_PARAMETER")
    fun connect(app: CoyApp) = Unit

    @Composable
    fun knock(): Modifier = Modifier
}
