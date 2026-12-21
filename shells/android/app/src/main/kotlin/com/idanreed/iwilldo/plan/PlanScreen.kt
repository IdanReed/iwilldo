package com.idanreed.iwilldo.plan

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowVm
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.DialogHost
import com.idanreed.iwilldo.ui.ToastBar
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/** The finger this close to the list's top or bottom edge scrolls it. */
private val AutoScrollZone = 72.dp

/** A day's "No tasks" row (fixed: the drag math counts it, see [retarget]). */
private val EmptyRowHeight = 44.dp

/** Auto-scroll speed with the finger at the edge, per second. */
private val AutoScrollMaxSpeed = 1_400.dp

/**
 * The plan's drag screen (S3's, on the M2 core): the core's two-week plan as
 * one `LazyColumn` with a sticky header per day (PLAN §5 Mobile). Long-press
 * a task and drag it: the row lifts and follows the finger, the others make
 * room, the list auto-scrolls near its edges, and crossing a day's header
 * moves the target into that day. The drop is one `PointerEvent.Drop` to the
 * core. A tap opens the core's schedule sheet (`PointerEvent.Swipe`; the
 * swipe gesture itself comes with M3), the checkbox toggles done.
 */
@Composable
fun PlanScreen(view: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxSize().safeDrawingPadding()) {
        Column(Modifier.fillMaxSize()) {
            Text(
                view.plan.title,
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp).testTag("plan-title"),
            )
            PlanList(planLists(view.plan.days), send, modifier = Modifier.weight(1f))
        }
        ToastBar(view.toast, send, Modifier.align(Alignment.BottomCenter))
    }
    DialogHost(view.dialog, send)
}

@Composable
internal fun PlanList(
    lists: List<PlanList>,
    send: (Event) -> Unit,
    modifier: Modifier = Modifier,
    listState: LazyListState = rememberLazyListState(),
) {
    val controller = remember(listState) { PlanDragController(listState) }
    val density = LocalDensity.current
    val haptics = LocalHapticFeedback.current
    val currentSend by rememberUpdatedState(send)
    val session = controller.session
    val rows = planRows(lists, controller.preview)
    SideEffect {
        controller.rows = rows
        controller.lists = lists
        controller.zonePx = with(density) { AutoScrollZone.toPx() }
        controller.emptyPx = with(density) { EmptyRowHeight.roundToPx() }
        controller.maxSpeedPx = with(density) { AutoScrollMaxSpeed.toPx() }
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

    Box(modifier.clipToBounds()) {
        LazyColumn(
            state = listState,
            modifier =
                Modifier.fillMaxSize().testTag("plan-list").pointerInput(controller) {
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
                            PlanHeader(row, Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null))
                        }
                    is PlanRow.Task ->
                        item(key = row.key, contentType = "task") {
                            val task = row.row
                            TaskRow(
                                task = task,
                                slot = session != null && session.taskId == row.id && !session.settled,
                                onToggle = { send(Event.Pointer(PointerEvent.ToggleDone(task.row))) },
                                onClick = { send(Event.Pointer(PointerEvent.Swipe(task.row))) },
                                modifier = Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null),
                            )
                        }
                    is PlanRow.Empty ->
                        item(key = row.key, contentType = "empty") {
                            Box(
                                contentAlignment = Alignment.CenterStart,
                                modifier =
                                    Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null)
                                        .fillMaxWidth()
                                        .height(EmptyRowHeight)
                                        .padding(horizontal = 16.dp)
                                        .testTag("empty:${row.day}"),
                            ) {
                                Text(
                                    "No tasks",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                }
            }
        }
        if (session != null && !session.settled) {
            rowOf(lists, session.taskId)?.let { task -> DragOverlay(task, top = { controller.overlayTop(session) }) }
        }
    }
}

@Composable
private fun PlanHeader(row: PlanRow.Header, modifier: Modifier = Modifier) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier =
            modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surfaceContainerHigh)
                .padding(horizontal = 16.dp, vertical = 10.dp)
                .testTag("header:${row.day}"),
    ) {
        Text(
            row.title,
            style = MaterialTheme.typography.titleSmall,
            color = if (row.isToday) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.weight(1f),
        )
        Text(
            row.count.toString(),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** A task in the list. While it's being dragged its place shows an empty slot. */
@Composable
private fun TaskRow(task: RowVm, slot: Boolean, onToggle: () -> Unit, onClick: () -> Unit, modifier: Modifier) {
    val background =
        when {
            slot -> MaterialTheme.colorScheme.surfaceVariant
            task.focused -> MaterialTheme.colorScheme.secondaryContainer
            else -> MaterialTheme.colorScheme.surface
        }
    Box(modifier.background(background).clickable(onClick = onClick).testTag("task:${task.title}")) {
        TaskRowContent(task, onToggle, Modifier.alpha(if (slot) 0f else 1f))
    }
}

@Composable
private fun TaskRowContent(task: RowVm, onToggle: (() -> Unit)?, modifier: Modifier = Modifier) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = 4.dp, end = 12.dp),
    ) {
        Checkbox(checked = task.done, onCheckedChange = onToggle?.let { toggle -> { toggle() } })
        Text(
            task.title,
            style = MaterialTheme.typography.bodyLarge,
            textDecoration = if (task.done) TextDecoration.LineThrough else TextDecoration.None,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).padding(start = 4.dp),
        )
        Grip()
    }
}

/** Two columns of three dots: the row can be dragged (long press anywhere on it). */
@Composable
private fun Grip() {
    val color = MaterialTheme.colorScheme.outline
    Canvas(Modifier.size(width = 12.dp, height = 18.dp)) {
        val r = 1.5.dp.toPx()
        for (col in 0..1) {
            for (line in 0..2) {
                drawCircle(color, r, Offset(size.width * (0.25f + 0.5f * col), size.height * (line + 0.5f) / 3f))
            }
        }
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
            .shadow(8.dp * lift.value)
            .background(MaterialTheme.colorScheme.surfaceContainerHighest)
            .testTag("drag-overlay")
    ) {
        TaskRowContent(task, onToggle = null)
    }
}

private const val LIFT_MILLIS = 120
