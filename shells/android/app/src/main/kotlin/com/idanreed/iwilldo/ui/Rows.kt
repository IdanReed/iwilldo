package com.idanreed.iwilldo.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.ChipVm
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowVm
import kotlin.math.abs
import kotlinx.coroutines.launch

/** What a task row's gestures do: each is one event to the core, chosen by the caller. */
class RowActions(
    /** The checkbox. */
    val toggle: (() -> Unit)? = null,
    /** A tap on the row's body (the detail; a toggle in select mode). */
    val tap: (() -> Unit)? = null,
    /** The schedule button and a horizontal swipe (the core's schedule sheet). */
    val schedule: (() -> Unit)? = null,
)

/**
 * One task's block (docs/layout.md §Themes): rounded, on its pane with a gap
 * to the next one. A task, template, occurrence or checklist row: the nature marker, the
 * done checkbox, the title (light Markdown) and a meta line of chips (home,
 * day, assignee, checklist count, recurring, description, stashed). Rows the
 * core lets the user drag show a grip; a long press anywhere drags (the
 * list's own gesture). [slot] draws the empty place of a row being dragged,
 * [lifted] the row over it, under the finger.
 */
@Composable
fun TaskRow(
    task: RowVm,
    actions: RowActions,
    modifier: Modifier = Modifier,
    slot: Boolean = false,
    lifted: Dp = 0.dp,
    tag: String? = rowTag(task),
    /** Shows the grip; the list decides (done rows and checklists don't drag here). */
    draggable: Boolean = task.draggable,
    /** Select mode: the leading box shows whether the row is selected, and a tap on it toggles that. */
    selectMode: Boolean = false,
    /** The space beside the block (none inside a page that has its own margins). */
    margin: Dp = CardMargin,
) {
    val shades = LocalShades.current
    val background =
        when {
            slot -> shades.window
            task.selected -> shades.cardSelected
            lifted > 0.dp -> shades.cardHover
            else -> shades.card
        }
    val ring = !slot && (lifted > 0.dp || (task.focused && LocalFocusShown.current))
    val swipe = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    val threshold = with(LocalDensity.current) { SwipeThreshold.toPx() }
    val swipeable = actions.schedule != null && !slot
    Box(
        modifier
            .fillMaxWidth()
            .then(if (tag != null) Modifier.testTag(tag) else Modifier)
            // The whole width swipes, the margins too: a swipe often starts at the edge.
            .then(
                if (swipeable) {
                    Modifier.pointerInput(task.row) {
                        detectHorizontalDragGestures(
                            onDragEnd = {
                                val fire = abs(swipe.value) >= threshold
                                scope.launch {
                                    if (fire) actions.schedule?.invoke()
                                    swipe.animateTo(0f)
                                }
                            },
                            onDragCancel = { scope.launch { swipe.animateTo(0f) } },
                        ) { change, dx ->
                            change.consume()
                            scope.launch { swipe.snapTo((swipe.value + dx).coerceIn(-threshold * 1.5f, threshold * 1.5f)) }
                        }
                    }
                } else {
                    Modifier
                }
            )
            .padding(horizontal = margin, vertical = CardGap / 2)
            .then(if (lifted > 0.dp) Modifier.shadow(lifted, CardShape) else Modifier)
            .clip(CardShape)
            .background(if (swipe.value != 0f) shades.accent else background)
    ) {
        if (swipe.value != 0f) {
            Icon(
                Icons.Event,
                contentDescription = null,
                tint = shades.onAccent,
                modifier =
                    Modifier.align(if (swipe.value > 0) Alignment.CenterStart else Alignment.CenterEnd)
                        .padding(horizontal = 20.dp)
                        .size(20.dp),
            )
        }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier =
                Modifier.fillMaxWidth()
                    .graphicsLayer { translationX = swipe.value }
                    .background(background, CardShape)
                    .then(if (ring) Modifier.border(1.5.dp, shades.accent, CardShape) else Modifier)
                    .then(if (actions.tap != null) Modifier.clickable(onClick = actions.tap) else Modifier)
                    .heightIn(min = RowHeight)
                    .alpha(if (slot) 0f else if (task.cut) 0.5f else 1f)
                    .padding(end = 4.dp),
        ) {
            NatureMarker(task)
            if (selectMode && (task.kind == RowKind.TASK || task.kind == RowKind.TEMPLATE)) SelectBox(task, actions) else Leading(task, actions)
            Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
                TitleText(task)
                MetaLine(task)
            }
            if (actions.schedule != null && task.kind == RowKind.TASK) {
                IconButton(
                    onClick = actions.schedule,
                    modifier = Modifier.size(36.dp).testTag("schedule:${task.title}"),
                ) {
                    Icon(Icons.Event, contentDescription = "Schedule", tint = shades.muted, modifier = Modifier.size(18.dp))
                }
            }
            if (draggable) Grip() else Spacer(Modifier.width(12.dp))
        }
    }
}

/** A row's test tag: `task:`, `template:` or `upcoming:` and its title. */
fun rowTag(row: RowVm): String =
    when (row.kind) {
        RowKind.TEMPLATE -> "template:${row.title}"
        RowKind.UPCOMING -> "upcoming:${row.title}"
        else -> "task:${row.title}"
    }

/** A swipe this far opens the schedule sheet. */
private val SwipeThreshold = 72.dp

/** A block's least height (PLAN §5 Look: dense, and tall enough for a finger). */
val RowHeight: Dp = 48.dp

/** A task's block: its corners, its margin to the pane's edges and the gap to the next one. */
val CardShape = RoundedCornerShape(8.dp)
val CardMargin: Dp = 8.dp
val CardGap: Dp = 4.dp

@Composable
private fun NatureMarker(task: RowVm) {
    val color = natureColor(task.nature)
    Box(Modifier.padding(start = 4.dp).width(3.dp).height(22.dp).background(color ?: Color.Transparent, RoundedCornerShape(2.dp)))
}

/** Select mode's leading box: a ticked circle on a selected row, an empty one otherwise; a tap toggles (the row's tap). */
@Composable
private fun SelectBox(task: RowVm, actions: RowActions) {
    val colors = MaterialTheme.colorScheme
    IconButton(
        onClick = { actions.tap?.invoke() },
        modifier =
            Modifier.size(40.dp).testTag("select:${task.title}").semantics {
                contentDescription = if (task.selected) "Selected" else "Not selected"
            },
    ) {
        Icon(
            if (task.selected) Icons.CheckCircle else Icons.Unchecked,
            contentDescription = null,
            tint = if (task.selected) colors.primary else colors.onSurfaceVariant,
            modifier = Modifier.size(22.dp),
        )
    }
}

@Composable
private fun Leading(task: RowVm, actions: RowActions) {
    when (task.kind) {
        RowKind.TASK, RowKind.CHECKLISTITEM ->
            Checkbox(
                checked = task.done,
                onCheckedChange = actions.toggle?.let { toggle -> { toggle() } },
                modifier = Modifier.size(40.dp).testTag("check:${task.title}"),
            )
        RowKind.TEMPLATE, RowKind.UPCOMING ->
            Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) {
                Icon(Icons.Repeat, contentDescription = "Recurring", tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
            }
        RowKind.PLACEHOLDER -> Spacer(Modifier.width(40.dp))
    }
}

@Composable
private fun TitleText(task: RowVm) {
    val colors = MaterialTheme.colorScheme
    val dim = task.done || task.kind == RowKind.UPCOMING
    Text(
        inlineMarkdown(task.title, colors.primary),
        style = MaterialTheme.typography.bodyLarge,
        color = if (dim) colors.onSurfaceVariant else colors.onSurface,
        textDecoration = if (task.done) TextDecoration.LineThrough else TextDecoration.None,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
    )
}

/** The chips under the title; nothing when the row has none. */
@Composable
private fun MetaLine(task: RowVm) {
    val parts = task.home != null || task.day != null || task.assignee != null || task.checklist != null ||
        task.recurring || task.hasDescription || task.stashed
    if (!parts) return
    val muted = LocalShades.current.muted
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        task.home?.let { HomeChip(it) }
        task.day?.let {
            Text(
                it,
                style = ChipText,
                color = if (it.startsWith("overdue")) LocalShades.current.danger else muted,
                maxLines = 1,
            )
        }
        if (task.stashed) Text("stashed", style = ChipText, color = muted)
        task.checklist?.let { Text("☑ $it", style = ChipText, color = muted) }
        if (task.recurring && task.kind == RowKind.TASK) Icon(Icons.Repeat, null, tint = muted, modifier = Modifier.size(12.dp))
        if (task.hasDescription) Icon(Icons.Notes, null, tint = muted, modifier = Modifier.size(12.dp))
        task.assignee?.let { AssigneeChip(it) }
    }
}

/** "Home › Week" with the project's icon, or a dot in its colour. */
@Composable
fun HomeChip(chip: ChipVm) {
    val color = presetColor(chip.color, LocalShades.current.dark)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        // An icon (emoji) shows; a project without one has its colour dot.
        if (chip.short.isNotEmpty() && !chip.short.first().isLetterOrDigit()) {
            Text(chip.short, style = ChipText)
        } else if (color != null) {
            Box(Modifier.size(7.dp).clip(CircleShape).background(color))
        }
        Text(chip.label, style = ChipText, color = LocalShades.current.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** A member's initials on their colour. */
@Composable
fun AssigneeChip(chip: ChipVm, modifier: Modifier = Modifier) {
    val shades = LocalShades.current
    val color = presetColor(chip.color, shades.dark) ?: shades.muted
    Box(
        contentAlignment = Alignment.Center,
        modifier =
            modifier.size(18.dp).clip(CircleShape).background(color).semantics { contentDescription = chip.label }.testTag("assignee"),
    ) {
        Text(chip.short, style = ChipText, color = readableOn(color), maxLines = 1)
    }
}

/** Two columns of three dots: the row can be dragged (long press anywhere on it). */
@Composable
fun Grip() {
    val color = LocalShades.current.muted
    Canvas(Modifier.padding(start = 2.dp, end = 6.dp).size(width = 8.dp, height = 16.dp).semantics { contentDescription = "Drag handle" }) {
        val r = 1.3.dp.toPx()
        for (col in 0..1) {
            for (line in 0..2) {
                drawCircle(color, r, Offset(size.width * (0.2f + 0.6f * col), size.height * (line + 0.5f) / 3f))
            }
        }
    }
}

/** An empty list's row ("No tasks"): a drop target, and a tap adds a task there. */
@Composable
fun EmptyRow(key: String, onTap: (() -> Unit)?, modifier: Modifier = Modifier, text: String = "No tasks", height: Dp = EmptyRowHeight) {
    Box(
        contentAlignment = Alignment.CenterStart,
        modifier =
            modifier.fillMaxWidth()
                .height(height)
                .then(if (onTap != null) Modifier.clickable(onClickLabel = "Add a task", onClick = onTap) else Modifier)
                .padding(horizontal = CardMargin + 8.dp)
                .testTag("empty:$key"),
    ) {
        Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** A day's "No tasks" row (fixed: the drag math counts it). */
val EmptyRowHeight: Dp = 40.dp

/** A vertical rule between panes. */
@Composable
fun PaneDivider() {
    Box(Modifier.width(1.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outlineVariant))
}
