package dev.dkk115.coy.ui.conversation

import dev.dkk115.coy.model.Cell
import dev.dkk115.coy.store.Outgoing

// What the outbox and the rows will say themselves. This file goes once they do.

internal class RefusedName(val name: String)

/** The file for which the computer did not take the message. */
internal val Outgoing.refusedFile: RefusedName? get() = null

/** What the small pictures of the attachments are asked for by, in their order; null for one that is no picture. */
internal val Cell.Bubble.thumbnails: List<String?> get() = emptyList()
