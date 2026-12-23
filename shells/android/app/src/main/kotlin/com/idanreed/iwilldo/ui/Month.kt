package com.idanreed.iwilldo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.plan.Foreign
import com.idanreed.iwilldo.plan.LocalPaneDrag
import com.idanreed.iwilldo.plan.PaneTarget
import com.idanreed.iwilldo.plan.Target
import com.idanreed.iwilldo.plan.detectLongPressDrag
import com.idanreed.iwilldo.plan.rememberBounds
import com.idanreed.iwilldo.shared.DayVm
import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.Modifiers
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.PlanMode
import com.idanreed.iwilldo.shared.PlanVm
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowVm
import com.idanreed.iwilldo.shared.ViewModel

/** The weekdays' line above a month's days. */
val MonthWeekdays = 22.dp

/** A calendar day's date, and one of its titles. */
private val DateLine = 24.dp
private val TitleLine = 21.dp

/** The key a month's days take drops under ([com.idanreed.iwilldo.plan.PaneDrag]). */
private const val MONTH = "plan-month"

/**
 * Where a month's days are, in px: seven columns, [weeks] rows of equal
 * height under a line of weekdays [top] px high.
 */
data class MonthCells(val bounds: Rect, val weeks: Int, val top: Float) {
    private val cellWidth: Float
        get() = bounds.width / 7
    private val cellHeight: Float
        get() = (bounds.height - top) / weeks

    /** The day at [point] (an index into the days), or null outside them. */
    fun dayAt(point: Offset): Int? {
        if (weeks <= 0 || point !in bounds || point.y < bounds.top + top) return null
        val column = ((point.x - bounds.left) / cellWidth).toInt().coerceIn(0, 6)
        val week = ((point.y - bounds.top - top) / cellHeight).toInt().coerceIn(0, weeks - 1)
        return week * 7 + column
    }

    fun rect(day: Int): Rect {
        val left = bounds.left + cellWidth * (day % 7)
        val y = bounds.top + top + cellHeight * (day / 7)
        return Rect(left, y, left + cellWidth, y + cellHeight)
    }
}

/** A month's days as drop targets: a task dropped on one goes to the end of that day. */
class MonthTarget(private val days: () -> List<DayVm>, private val top: Float, private val box: () -> Rect) : PaneTarget {
    val cells: MonthCells
        get() = MonthCells(box(), days().size / 7, top)

    override val bounds: Rect
        get() = box()

    override fun target(root: Offset): Target? {
        val i = cells.dayAt(root) ?: return null
        val day = days().getOrNull(i) ?: return null
        val rect = cells.rect(i)
        return Target(DropAt.List(day.list.list, Edge.BOTTOM), rect.bottom, rect, label = day.longLabel)
    }
}

@Composable
private fun rememberMonthTarget(days: List<DayVm>, box: () -> Rect): MonthTarget {
    val current by rememberUpdatedState(days)
    val top = with(LocalDensity.current) { MonthWeekdays.toPx() }
    val target = remember(top) { MonthTarget({ current }, top, box) }
    val panes = LocalPaneDrag.current
    if (panes != null) {
        DisposableEffect(panes, target) {
            panes.register(MONTH, target)
            onDispose { panes.unregister(MONTH, target) }
        }
    }
    return target
}

/** A day's tasks that are still to do. */
private fun todo(day: DayVm): List<RowVm> = day.list.rows.filter { it.kind == RowKind.TASK }

/**
 * The month on a narrow pane: the dates with how many tasks each has left.
 * A tap calls [show] with the day; a task dragged onto a day goes there.
 */
@Composable
fun MonthGrid(plan: PlanVm, show: (String) -> Unit, modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    val bounds = rememberBounds()
    rememberMonthTarget(plan.days) { bounds.rect }
    Column(modifier.then(bounds.modifier).testTag("month")) {
        Weekdays(plan.days)
        for (week in plan.days.chunked(7)) {
            Row(Modifier.fillMaxWidth().weight(1f)) {
                for (day in week) {
                    val count = todo(day).size
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.Center,
                        modifier =
                            Modifier.weight(1f)
                                .fillMaxHeight()
                                .background(if (day.inPeriod) Color.Transparent else LocalShades.current.window)
                                .clickable { show(day.date) }
                                .testTag("month-day:${day.date}")
                                .semantics { contentDescription = listOf(day.longLabel, day.list.subtitle).filter { it.isNotEmpty() }.joinToString(", ") },
                    ) {
                        DateNumber(day, number(day))
                        Text(
                            if (count > 0) "$count" else "",
                            style = ChipText,
                            color = if (day.inPeriod) colors.primary else colors.onSurfaceVariant,
                            maxLines = 1,
                            modifier = Modifier.clearAndSetSemantics {},
                        )
                    }
                }
            }
        }
    }
}

/**
 * The month on a wide pane, as on the desktop: each day with its tasks'
 * titles, as many as fit, then "+N more". A tap on a title opens it, a tap
 * elsewhere in a day shows that day's week. A long press on a title drags
 * it onto another day or another pane.
 */
@Composable
fun MonthCalendar(vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val days = vm.plan.days
    val weeks = days.size / 7
    val bounds = rememberBounds()
    val target = rememberMonthTarget(days) { bounds.rect }
    val panes = LocalPaneDrag.current
    val haptics = LocalHapticFeedback.current
    val currentSend by rememberUpdatedState(send)
    val currentDays by rememberUpdatedState(days)
    BoxWithConstraints(modifier.then(bounds.modifier).testTag("month")) {
        val fits = lines((maxHeight - MonthWeekdays) / weeks)
        val currentFits by rememberUpdatedState(fits)
        val drag =
            if (panes == null) {
                Modifier
            } else {
                Modifier.pointerInput(panes, target) {
                    var row: RowVm? = null
                    fun over(at: Offset) {
                        val dragged = row ?: return
                        val root = at + bounds.rect.topLeft
                        val pane = if (root in bounds.rect) target else panes.paneAt(root, except = MONTH)
                        panes.foreign = Foreign(dragged, root, pane?.target(root))
                    }
                    detectLongPressDrag(
                        onStart = { at ->
                            val root = at + bounds.rect.topLeft
                            val i = target.cells.dayAt(root)
                            val day = i?.let { currentDays.getOrNull(it) }
                            val line = if (i == null) -1 else ((root.y - target.cells.rect(i).top - DateLine.toPx()) / TitleLine.toPx()).let { if (it < 0) -1 else it.toInt() }
                            row = day?.let { shown(it, currentFits).getOrNull(line) }?.takeIf { it.draggable && !it.done && it.kind == RowKind.TASK }
                            over(at)
                            (row != null).also { if (it) haptics.performHapticFeedback(HapticFeedbackType.LongPress) }
                        },
                        onMove = ::over,
                        onEnd = {
                            val at = panes.foreign?.target?.at
                            panes.foreign = null
                            val dragged = row
                            if (at != null && dragged != null) {
                                val selected = currentDays.flatMap { todo(it) }.filter { it.selected }.map { it.row }
                                val rows = if (dragged.selected) selected else listOf(dragged.row)
                                // Back on their own day: nothing moved.
                                val home = at is DropAt.List && rows.all { it.list == at.list }
                                if (!home) currentSend(Event.Pointer(PointerEvent.Drop(rows, at)))
                            }
                        },
                        onCancel = { panes.foreign = null },
                    )
                }
            }
        Column(Modifier.fillMaxSize().then(drag)) {
            Weekdays(days)
            days.chunked(7).forEachIndexed { w, week ->
                Row(Modifier.fillMaxWidth().weight(1f)) {
                    week.forEachIndexed { d, day -> CalendarDay(day, fits, vm.layout.selectMode, send, first = d == 0, Modifier.weight(1f).fillMaxHeight()) }
                }
            }
        }
    }
}

/** How many titles a calendar day [height] high has room for. */
private fun lines(height: Dp): Int = ((height - DateLine) / TitleLine).toInt().coerceAtLeast(0)

/** Every row of a day in the plan list's order: to do, upcoming, done (unless the core folds them). */
private fun rows(day: DayVm): List<RowVm> = todo(day) + day.upcoming + if (day.list.doneFolded) emptyList() else day.list.done

/** The rows a day with room for [fits] lines shows: all of them, or all but the "+N more" line's. */
private fun shown(day: DayVm, fits: Int): List<RowVm> = rows(day).let { if (it.size <= fits) it else it.take((fits - 1).coerceAtLeast(0)) }

@Composable
private fun CalendarDay(day: DayVm, fits: Int, selectMode: Boolean, send: (Event) -> Unit, first: Boolean, modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    val shown = shown(day, fits)
    val more = rows(day).size - shown.size
    Row(
        modifier
            .background(if (day.inPeriod) Color.Transparent else LocalShades.current.window)
            .clickable(onClickLabel = "Show this week") {
                send(Event.Nav(NavEvent.SetPlanMode(PlanMode.WEEK)))
                send(Event.Nav(NavEvent.ShowWeek(day.date)))
            }
            .testTag("month-day:${day.date}")
    ) {
        if (!first) PaneDivider()
        Column(Modifier.weight(1f)) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(colors.outlineVariant))
            Box(Modifier.height(DateLine - 1.dp).padding(horizontal = 4.dp), contentAlignment = Alignment.CenterStart) { DateNumber(day, dateLabel(day)) }
            for (row in shown) MonthTitle(row, selectMode, send)
            if (more > 0 && fits > 0) {
                Text(
                    "+$more more",
                    style = ChipText,
                    color = LocalShades.current.muted,
                    maxLines = 1,
                    modifier = Modifier.height(TitleLine).padding(horizontal = 6.dp, vertical = 2.dp).testTag("month-more:${day.date}"),
                )
            }
        }
    }
}

@Composable
private fun MonthTitle(row: RowVm, selectMode: Boolean, send: (Event) -> Unit) {
    val shades = LocalShades.current
    val dim = row.done || row.kind == RowKind.UPCOMING
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        modifier =
            Modifier.fillMaxWidth()
                .height(TitleLine)
                .padding(horizontal = 2.dp, vertical = 1.dp)
                .background(if (row.selected) shades.cardSelected else shades.card, RoundedCornerShape(3.dp))
                .clickable {
                    send(
                        Event.Pointer(
                            if (selectMode) PointerEvent.Click(row.row, Modifiers(range = false, toggle = false)) else PointerEvent.Activate(row.row)
                        )
                    )
                }
                .padding(horizontal = 3.dp)
                .alpha(if (row.cut) 0.5f else 1f)
                .testTag("month-${rowTag(row)}"),
    ) {
        Box(Modifier.width(3.dp).height(14.dp).background(natureColor(row.nature) ?: Color.Transparent, RoundedCornerShape(2.dp)))
        Text(
            inlineMarkdown(row.title, shades.accent),
            style = MaterialTheme.typography.labelMedium,
            color = if (dim) shades.muted else shades.text,
            textDecoration = if (row.done) TextDecoration.LineThrough else TextDecoration.None,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** "Mon" to "Sun", from the core's labels of the first week. */
@Composable
private fun Weekdays(days: List<DayVm>) {
    Row(Modifier.fillMaxWidth().height(MonthWeekdays), verticalAlignment = Alignment.CenterVertically) {
        for (day in days.take(7)) {
            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Text(day.label.substringBefore(' '), style = ChipText, color = LocalShades.current.muted, maxLines = 1)
            }
        }
    }
}

/** A day's date; today's is on the accent. */
@Composable
private fun DateNumber(day: DayVm, text: String) {
    val colors = MaterialTheme.colorScheme
    Box(
        contentAlignment = Alignment.Center,
        modifier = if (day.isToday) Modifier.size(20.dp).clip(CircleShape).background(colors.primary) else Modifier.height(20.dp),
    ) {
        Text(
            text,
            style = MaterialTheme.typography.labelMedium,
            color =
                when {
                    day.isToday -> colors.onPrimary
                    day.isPast || !day.inPeriod -> colors.onSurfaceVariant
                    else -> colors.onSurface
                },
            maxLines = 1,
        )
    }
}

/** "17" of "Thu 17". */
private fun number(day: DayVm): String = day.label.substringAfterLast(' ')

/** The date, with its month on the first of one ("1 Dec"), so it shows where a month begins. */
fun dateLabel(day: DayVm): String {
    val number = number(day)
    if (number != "1" || day.isToday) return number
    // "Tuesday, 1 December" → "1 Dec".
    val month = day.longLabel.substringAfterLast(' ').take(3)
    return "$number $month"
}
