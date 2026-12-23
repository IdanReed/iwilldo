package com.idanreed.iwilldo.plan

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.Modifiers
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowRef
import com.idanreed.iwilldo.shared.RowVm
import com.idanreed.iwilldo.ui.EmptyRow
import com.idanreed.iwilldo.ui.EmptyRowHeight
import com.idanreed.iwilldo.ui.Icons
import com.idanreed.iwilldo.ui.LocalPane
import com.idanreed.iwilldo.ui.LocalShades
import com.idanreed.iwilldo.ui.RowActions
import com.idanreed.iwilldo.ui.TaskRow
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/** The finger this close to the list's top or bottom edge scrolls it. */
private val AutoScrollZone = 72.dp

/** Auto-scroll speed with the finger at the edge, per second. */
private val AutoScrollMaxSpeed = 1_400.dp

/** What a list's sticky header shows besides its title (from the core's `ListVm`/`DayVm`). */
data class HeaderInfo(
    val subtitle: String = "",
    val dim: Boolean = false,
    /** A header button: (label, event), e.g. the overdue group's "Roll to today". */
    val action: Pair<String, Event>? = null,
    /** The list's placeholder row ("Nothing planned"): a tap adds a task there. */
    val placeholder: RowVm? = null,
    /**
     * What an empty list says when the drag preview empties it (the core's
     * wording for its placeholders of this kind; it has none for a list
     * that still holds the dragged task).
     */
    val emptyText: String? = null,
    /** The section whose done tasks fold (`PointerEvent.ToggleExpanded`). */
    val foldId: String? = null,
    /**
     * The pane's header already names the list (its only one: Today mode's
     * day with nothing overdue, the Inbox's section): no header of its own, only its place in
     * the rows (T5 D13).
     */
    val hidden: Boolean = false,
)

/**
 * Lists as one `LazyColumn` with a sticky header per list (PLAN §5 Mobile:
 * the plan's days, or a source's sections). Long-press a task and drag it:
 * the row lifts and follows the finger, the others make room, the list
 * auto-scrolls near its edges, and crossing a header moves the target into
 * that list. The drop is one `PointerEvent.Drop` to the core (the dragged
 * row, or the selection it belongs to); the core decides what it means.
 * A tap opens the detail (in select mode it toggles the row), the checkbox
 * toggles done, a swipe or the calendar button opens the schedule sheet.
 */
@Composable
fun DragList(
    lists: List<PlanList>,
    send: (Event) -> Unit,
    tag: String,
    modifier: Modifier = Modifier,
    headers: Map<String, HeaderInfo> = emptyMap(),
    selectMode: Boolean = false,
    listState: LazyListState = rememberLazyListState(),
    bottomPadding: androidx.compose.ui.unit.Dp = 24.dp,
    /** The selected rows a drag of one of them takes along, in display order: this list's own, or a whole pane's of several lists. */
    selection: List<RowRef> = lists.flatMap { l -> l.tasks.filter { it.selected }.map { it.row } },
) {
    val controller = remember(listState) { PlanDragController(listState) }
    val panes = LocalPaneDrag.current
    val density = LocalDensity.current
    val haptics = LocalHapticFeedback.current
    val currentSend by rememberUpdatedState(send)
    val session = controller.session
    val rows = planRows(lists, controller.preview)
    SideEffect {
        controller.rows = rows
        controller.lists = lists
        controller.selection = selection
        controller.zonePx = with(density) { AutoScrollZone.toPx() }
        controller.emptyPx = with(density) { EmptyRowHeight.roundToPx() }
        controller.maxSpeedPx = with(density) { AutoScrollMaxSpeed.toPx() }
        controller.panes = panes
        controller.paneKey = tag
    }
    if (panes != null) {
        DisposableEffect(panes, tag, controller) {
            val target = ListTarget(listState, { controller.rows }, { controller.lists }, { controller.boundsInRoot })
            panes.register(tag, target)
            onDispose { panes.unregister(tag, target) }
        }
    }
    LaunchedEffect(controller, lists) { controller.onLists(lists) }
    if (session != null) {
        // Retarget on every layout too: a scroll or the rows making room moves
        // what's under a finger that holds still.
        LaunchedEffect(session) { snapshotFlow { listState.layoutInfo }.collect { controller.retarget() } }
        LaunchedEffect(session, session.dropped) {
            if (session.dropped) controller.settle(session)
        }
        LaunchedEffect(session, session.dropped) {
            if (session.dropped) {
                delay(PlanDragController.ANSWER_TIMEOUT_MILLIS)
                controller.finish(session)
            }
        }
    }
    val autoScroll by remember(controller) { derivedStateOf { controller.autoScrollDirection() } }
    LaunchedEffect(controller, autoScroll) {
        if (autoScroll != 0) controller.autoScroll()
    }

    // Remembered per row (`currentSend`): a row that didn't change isn't composed again.
    fun actionsFor(row: RowVm, movable: Boolean = true): RowActions =
        RowActions(
            toggle =
                if (row.kind == RowKind.TASK || row.kind == RowKind.CHECKLISTITEM) {
                    { currentSend(Event.Pointer(PointerEvent.ToggleDone(row.row))) }
                } else {
                    null
                },
            tap = {
                currentSend(
                    Event.Pointer(
                        if (selectMode) PointerEvent.Click(row.row, Modifiers(range = false, toggle = false))
                        else PointerEvent.Activate(row.row)
                    )
                )
            },
            schedule =
                if (movable && row.kind == RowKind.TASK && !selectMode) ({ currentSend(Event.Pointer(PointerEvent.Swipe(row.row))) }) else null,
        )

    Box(modifier.clipToBounds()) {
        LazyColumn(
            state = listState,
            contentPadding = PaddingValues(bottom = bottomPadding),
            modifier =
                Modifier.fillMaxSize()
                    .testTag(tag)
                    .onGloballyPositioned { controller.boundsInRoot = it.boundsInRoot() }
                    .pointerInput(controller) {
                    detectLongPressDrag(
                        onStart = { at ->
                            controller.start(at).also { started ->
                                if (started) haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                            }
                        },
                        onMove = controller::move,
                        onEnd = { controller.drop()?.let(currentSend) },
                        onCancel = controller::cancel,
                    )
                },
        ) {
            // Placement animations only (rows slide to make room). The preview
            // adds and removes "No tasks" rows as lists empty and fill; fading
            // those would leave ghosts under the dragged row.
            for (row in rows) {
                when (row) {
                    is PlanRow.Header ->
                        stickyHeader(key = row.key, contentType = "header") {
                            ListHeader(row, headers[row.day], send, Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null))
                        }
                    is PlanRow.Task ->
                        item(key = row.key, contentType = "task") {
                            TaskRow(
                                task = row.row,
                                actions = remember(row.row, selectMode) { actionsFor(row.row) },
                                slot = session != null && session.taskId == row.id && !session.settled,
                                selectMode = selectMode,
                                modifier = Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null),
                            )
                        }
                    is PlanRow.Empty ->
                        item(key = row.key, contentType = "empty") {
                            val placeholder = headers[row.day]?.placeholder
                            EmptyRow(
                                row.day,
                                // The core leaves a day that says enough by itself without a text.
                                text = placeholder?.title ?: headers[row.day]?.emptyText ?: "No tasks",
                                onTap = placeholder?.let { p -> { send(Event.Pointer(PointerEvent.Activate(p.row))) } },
                                modifier = Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null),
                            )
                        }
                    is PlanRow.Extra ->
                        item(key = row.key, contentType = "extra") {
                            val extra = row.extra
                            val task = extra.row
                            if (task != null) {
                                // Done rows and occurrences don't move (only todo rows are dragged).
                                TaskRow(
                                    task = task,
                                    actions = remember(task, selectMode) { actionsFor(task, movable = false) },
                                    draggable = false,
                                    selectMode = selectMode,
                                    modifier = Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null),
                                )
                            } else {
                                FoldRow(row.day, extra, headers[row.day]?.foldId, send, Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null))
                            }
                        }
                }
            }
        }
        if (session != null && !session.settled && !session.foreign) {
            rowOf(lists, session.taskId)?.let { task -> DragOverlay(task, top = { controller.overlayTop(session) }) }
        }
    }
}

@Composable
private fun ListHeader(row: PlanRow.Header, info: HeaderInfo?, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    if (info?.hidden == true) {
        Box(modifier.fillMaxWidth().height(0.dp).testTag("header:${row.day}"))
        return
    }
    val colors = MaterialTheme.colorScheme
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier =
            modifier
                .fillMaxWidth()
                .background(LocalPane.current)
                .padding(start = 16.dp, end = 8.dp)
                .height(36.dp)
                .testTag("header:${row.day}"),
    ) {
        Text(
            row.title,
            style = MaterialTheme.typography.titleSmall,
            color =
                when {
                    row.isToday -> colors.primary
                    info?.dim == true -> colors.onSurfaceVariant
                    else -> colors.onSurface
                },
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        info?.action?.let { (label, event) ->
            TextButton(onClick = { send(event) }, modifier = Modifier.testTag("header-action:${row.day}")) {
                Text(label, style = MaterialTheme.typography.labelMedium)
            }
        }
        Text(
            info?.subtitle?.takeIf { it.isNotEmpty() } ?: row.count.takeIf { it > 0 }?.toString().orEmpty(),
            style = MaterialTheme.typography.labelMedium,
            color = colors.onSurfaceVariant,
            modifier = Modifier.padding(start = 8.dp, end = 8.dp),
        )
    }
}

/**
 * "▾ Done · 3" above a list's done tasks: in a section a tap folds them
 * (▸ while folded) or unfolds them (`ToggleExpanded` with the section's id);
 * a day's done tasks don't fold, so there it is a plain label.
 */
@Composable
private fun FoldRow(list: String, extra: com.idanreed.iwilldo.plan.PlanExtra, foldId: String?, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val muted = LocalShades.current.muted
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier =
            modifier.fillMaxWidth()
                .then(
                    if (foldId != null) {
                        Modifier.clickable(onClickLabel = if (extra.folded) "Show done tasks" else "Hide done tasks") {
                            send(Event.Pointer(PointerEvent.ToggleExpanded(foldId)))
                        }
                    } else {
                        Modifier
                    }
                )
                .padding(horizontal = 16.dp)
                .height(32.dp)
                .testTag("fold:$list"),
    ) {
        if (foldId != null) {
            Icon(
                Icons.ExpandMore,
                contentDescription = if (extra.folded) "Folded" else "Unfolded",
                tint = muted,
                modifier = Modifier.padding(end = 4.dp).size(18.dp).rotate(if (extra.folded) -90f else 0f),
            )
        }
        Text(extra.label.orEmpty(), style = MaterialTheme.typography.labelMedium, color = muted)
    }
}

/** The dragged row, lifted above the list under the finger. */
@Composable
private fun DragOverlay(task: RowVm, top: () -> Float) {
    val lift = remember { Animatable(0f) }
    LaunchedEffect(Unit) { lift.animateTo(1f, tween(LIFT_MILLIS)) }
    Box(
        Modifier.zIndex(1f)
            .offset { IntOffset(0, top().roundToInt()) }
            .graphicsLayer {
                val scale = 1f + 0.03f * lift.value
                scaleX = scale
                scaleY = scale
            }
            .testTag("drag-overlay")
    ) {
        TaskRow(task, RowActions(), tag = null, lifted = 1.dp + 7.dp * lift.value)
    }
}

private const val LIFT_MILLIS = 120
