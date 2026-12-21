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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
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
import com.idanreed.iwilldo.shared.ListVm
import com.idanreed.iwilldo.shared.TaskVm
import com.idanreed.iwilldo.shared.ViewModel
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/** The finger this close to the list's top or bottom edge scrolls it. */
private val AutoScrollZone = 72.dp

/** Auto-scroll speed with the finger at the edge, per second. */
private val AutoScrollMaxSpeed = 1_400.dp

/**
 * The M0 spike's plan screen (S3): the core's lists as one `LazyColumn` with
 * a sticky header per list. Long-press a task and drag it: the row lifts and
 * follows the finger, the others make room, the list auto-scrolls near its
 * edges, and crossing a header moves the target into that list. The drop is
 * one `Event.Drag` to the core. A tap opens the schedule sheet.
 */
@Composable
fun PlanScreen(view: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    var sheetFor by rememberSaveable { mutableStateOf<String?>(null) }
    Column(modifier.fillMaxSize().safeDrawingPadding()) {
        Text(
            "Plan",
            style = MaterialTheme.typography.titleLarge,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
        )
        view.error?.let { error ->
            Text(
                error,
                color = MaterialTheme.colorScheme.error,
                modifier = Modifier.padding(horizontal = 16.dp).testTag("error"),
            )
        }
        PlanList(view.lists, send, onOpenSheet = { sheetFor = it }, modifier = Modifier.weight(1f))
    }
    sheetFor?.let { id -> ScheduleSheet(view.lists, id, send, onDismiss = { sheetFor = null }) }
}

@Composable
internal fun PlanList(
    lists: List<ListVm>,
    send: (Event) -> Unit,
    onOpenSheet: (String) -> Unit,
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
                            val task = row.task
                            TaskRow(
                                task = task,
                                slot = session != null && session.taskId == task.id && !session.settled,
                                onToggle = { send(Event.Toggle(task.id)) },
                                onClick = { onOpenSheet(task.id) },
                                modifier = Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null),
                            )
                        }
                    is PlanRow.Empty ->
                        item(key = row.key, contentType = "empty") {
                            Text(
                                "No tasks",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier =
                                    Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null)
                                        .fillMaxWidth()
                                        .padding(horizontal = 16.dp, vertical = 12.dp)
                                        .testTag("empty:${row.title}"),
                            )
                        }
                }
            }
        }
        if (session != null && !session.settled) {
            lists.firstNotNullOfOrNull { l -> l.tasks.find { it.id == session.taskId } }?.let { task ->
                DragOverlay(task, top = { controller.overlayTop(session) })
            }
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
                .testTag("header:${row.title}"),
    ) {
        Text(row.title, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
        Text(
            row.count.toString(),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** A task in the list. While it's being dragged its place shows an empty slot. */
@Composable
private fun TaskRow(task: TaskVm, slot: Boolean, onToggle: () -> Unit, onClick: () -> Unit, modifier: Modifier) {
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
private fun TaskRowContent(task: TaskVm, onToggle: (() -> Unit)?, modifier: Modifier = Modifier) {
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
private fun DragOverlay(task: TaskVm, top: () -> Float) {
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
