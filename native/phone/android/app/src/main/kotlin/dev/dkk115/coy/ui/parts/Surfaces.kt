package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type

/** The space between the edge of the screen and what is read. */
val Edge = 20.dp

/** Lines longer than this are hard to follow: on a tablet the text stays a column. */
val Column = 680.dp

val CardShape = RoundedCornerShape(18.dp)

/** What lies within a card has the corners that fit its own: the card's less the space between them. */
val InnerShape = RoundedCornerShape(10.dp)

@Composable
fun Card(modifier: Modifier = Modifier, padding: Dp = 14.dp, content: @Composable ColumnScope.() -> Unit) {
    val colors = Coy.colors
    Column(
        modifier
            .fillMaxWidth()
            .clip(CardShape)
            .background(colors.base)
            .border(1.dp, colors.borderMuted, CardShape)
            .padding(padding),
        content = content,
    )
}

/** The name of a group in a list, with how many there are when that is worth to know. */
@Composable
fun GroupName(name: String, modifier: Modifier = Modifier, count: Int? = null) {
    val colors = Coy.colors
    Row(
        modifier.fillMaxWidth().padding(start = Edge, end = Edge, top = 18.dp, bottom = 6.dp).semantics(mergeDescendants = true) { heading() },
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        Text(name, color = colors.muted, style = Type.label)
        if (count != null && count > 1) Text("$count", color = colors.muted, style = Type.meta)
    }
}

@Composable
fun Hairline(modifier: Modifier = Modifier) = Box(modifier.fillMaxWidth().height(1.dp).background(Coy.colors.borderMuted))

@Composable
fun UprightHairline(modifier: Modifier = Modifier) = Box(modifier.width(1.dp).background(Coy.colors.borderMuted))

/** The bar at the top of a screen that was gone to. */
@Composable
fun TopBar(
    title: String,
    back: String,
    onBack: (() -> Unit)?,
    modifier: Modifier = Modifier,
    under: (@Composable () -> Unit)? = null,
    end: @Composable () -> Unit = {},
) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = if (onBack == null) Edge else 4.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (onBack != null) IconAct(Icons.Back, back, onBack)
        Column(Modifier.weight(1f).padding(start = if (onBack == null) 0.dp else 4.dp, end = 12.dp)) {
            Text(title, Modifier.semantics { heading() }, style = Type.title, maxLines = if (largeText) 2 else 1, overflow = TextOverflow.Ellipsis)
            under?.invoke()
        }
        end()
    }
}
