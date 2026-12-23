package com.idanreed.iwilldo.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.plan.DragList
import com.idanreed.iwilldo.plan.HeaderInfo
import com.idanreed.iwilldo.plan.PlanList
import com.idanreed.iwilldo.plan.headerKey
import com.idanreed.iwilldo.plan.listKey
import com.idanreed.iwilldo.plan.planLists
import com.idanreed.iwilldo.plan.planRows
import com.idanreed.iwilldo.plan.sourceLists
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.PlanMode
import com.idanreed.iwilldo.shared.PlanVm
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.ViewModel
import kotlinx.coroutines.launch

/** From this width the plan's title, arrows and modes share one line. */
private val HeaderOneLine = 640.dp

/** From this width 2 weeks are two columns, side by side. */
private val TwoColumns = 480.dp

/** From this width Month is a calendar with the tasks' titles in its days. */
private val MonthTitles = 520.dp

/** Shorter than this, the month's grid goes beside its days instead of above them. */
private val MonthBeside = 340.dp

/** The plan's modes in the order the header shows them, with their test tags. */
private val Modes =
    listOf(
        Triple(PlanMode.TODAY, "Today", "today"),
        Triple(PlanMode.WEEK, "Week", "week"),
        Triple(PlanMode.TWOWEEKS, "2 weeks", "two_weeks"),
        Triple(PlanMode.MONTH, "Month", "month"),
    )

/**
 * The plan in the core's four modes (docs/layout.md "Mobile"). A narrow pane
 * is one list of days with sticky headers, in date order: Today (with the
 * overdue group above it), Week and 2 weeks as they are, Month under a
 * compact grid whose days scroll the list. A wide pane shows 2 weeks as two
 * columns and Month as a calendar with titles. Dragging a task past a
 * header, or onto a day of the month, moves it to that day.
 */
@Composable
fun PlanPane(vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val plan = vm.plan
    Pane(LocalShades.current.plan, modifier) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val width = maxWidth
            Column(Modifier.fillMaxSize()) {
                PlanHeader(plan, send, oneLine = width >= HeaderOneLine)
                // Today mode has the overdue group itself.
                if (plan.mode != PlanMode.TODAY && plan.overdueLabel.isNotEmpty()) OverdueBar(plan.overdueLabel, send)
                val body = Modifier.weight(1f).fillMaxWidth()
                when {
                    plan.mode == PlanMode.MONTH && plan.days.isNotEmpty() -> Month(vm, send, width, body)
                    plan.mode == PlanMode.TWOWEEKS && width >= TwoColumns -> TwoWeeks(vm, send, body)
                    else -> PlanDays(vm, send, planState(vm), body)
                }
            }
        }
    }
}

/** The lists the plan shows, in order: the overdue group (Today mode), then the days. */
fun lists(plan: PlanVm): List<PlanList> = sourceLists(listOfNotNull(plan.overdue)) + planLists(plan.days, withExtras = true)

/** The headers of [lists], by their keys. */
private fun headers(plan: PlanVm): Map<String, HeaderInfo> {
    // The core's wording for an empty day, for days the drag preview empties.
    val empty = plan.days.flatMap { it.list.rows }.firstOrNull { it.kind == RowKind.PLACEHOLDER && it.title.isNotEmpty() }?.title
    val days =
        plan.days.associate { day ->
            day.date to
                HeaderInfo(
                    subtitle = day.list.subtitle,
                    dim = day.isPast || !day.inPeriod,
                    placeholder = day.list.rows.firstOrNull { it.kind == RowKind.PLACEHOLDER },
                    emptyText = empty,
                    hidden = titled(plan),
                )
        }
    val overdue = plan.overdue ?: return days
    val info = HeaderInfo(subtitle = overdue.subtitle, action = "Roll to today" to Event.Command(CommandId.ROLLOVERDUE))
    return days + (listKey(overdue.list) to info)
}

/** The pane's title already names its one list: today, with nothing overdue above it (T5 D13). */
private fun titled(plan: PlanVm): Boolean = plan.days.size == 1 && plan.overdue == null

/** The selected rows of the whole plan, in display order: a drag from either column takes all of them. */
private fun selection(plan: PlanVm) = lists(plan).flatMap { l -> l.tasks.filter { it.selected }.map { it.row } }

/**
 * The list's scroll position: kept while the plan shows the same period, new
 * for another one. A period starts at its top; a month at today, or at its
 * first day (its first week can start with the month before).
 */
@Composable
private fun planState(vm: ViewModel, column: Int = 0): LazyListState {
    val plan = vm.plan
    return rememberSaveable(plan.mode, plan.days.firstOrNull()?.date, column, saver = LazyListState.Saver) {
        val first = plan.days.takeIf { plan.mode == PlanMode.MONTH }?.run { firstOrNull { it.isToday } ?: firstOrNull { it.inPeriod } }
        LazyListState(first?.let { rowOfDay(plan, it.date) } ?: 0)
    }
}

/** Where [date]'s header is among the plan list's rows. */
fun rowOfDay(plan: PlanVm, date: String): Int = planRows(lists(plan)).indexOfFirst { it.key == headerKey(date) }.coerceAtLeast(0)

@Composable
private fun PlanDays(vm: ViewModel, send: (Event) -> Unit, state: LazyListState, modifier: Modifier = Modifier) {
    DragList(lists(vm.plan), send, tag = "plan-list", modifier = modifier, headers = headers(vm.plan), selectMode = vm.layout.selectMode, listState = state)
}

/** 2 weeks on a wide pane: one column per week, with drag between them. */
@Composable
private fun TwoWeeks(vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val headers = headers(vm.plan)
    val selection = selection(vm.plan)
    Row(modifier) {
        lists(vm.plan).chunked(7).forEachIndexed { i, week ->
            if (i > 0) PaneDivider()
            DragList(
                week,
                send,
                tag = if (i == 0) "plan-list" else "plan-list-${i + 1}",
                modifier = Modifier.weight(1f).fillMaxHeight(),
                headers = headers,
                selectMode = vm.layout.selectMode,
                listState = planState(vm, column = i),
                selection = selection,
            )
        }
    }
}

/** Month: the calendar with titles when it fits, else the compact grid with the days' list. */
@Composable
private fun Month(vm: ViewModel, send: (Event) -> Unit, width: Dp, modifier: Modifier = Modifier) {
    BoxWithConstraints(modifier) {
        val beside = maxHeight < MonthBeside
        if (width >= MonthTitles && !beside) {
            MonthCalendar(vm, send, Modifier.fillMaxSize())
            return@BoxWithConstraints
        }
        val state = planState(vm)
        val scope = rememberCoroutineScope()
        val show: (String) -> Unit = { date -> scope.launch { state.animateScrollToItem(rowOfDay(vm.plan, date)) } }
        val weeks = vm.plan.days.size / 7
        if (beside) {
            Row(Modifier.fillMaxSize()) {
                MonthGrid(vm.plan, show, Modifier.weight(1f).fillMaxHeight())
                PaneDivider()
                PlanDays(vm, send, state, Modifier.weight(1f).fillMaxHeight())
            }
        } else {
            // At most about half the pane, so the days below keep room.
            val row = ((maxHeight / 2 - MonthWeekdays) / weeks).coerceIn(32.dp, 44.dp)
            Column(Modifier.fillMaxSize()) {
                MonthGrid(vm.plan, show, Modifier.fillMaxWidth().height(MonthWeekdays + row * weeks))
                PlanDays(vm, send, state, Modifier.weight(1f).fillMaxWidth())
            }
        }
    }
}

/** The title, previous / this / next (not in Today mode) and the four modes: one line, or two on a narrow pane. */
@Composable
private fun PlanHeader(plan: PlanVm, send: (Event) -> Unit, oneLine: Boolean) {
    val steps = plan.mode != PlanMode.TODAY
    val period = if (plan.mode == PlanMode.MONTH) "month" else "week"
    PaneHeader {
        if (steps) {
            IconButton(onClick = { send(Event.Command(CommandId.PREVWEEK)) }, modifier = Modifier.testTag("prev-week")) {
                Icon(Icons.ChevronLeft, contentDescription = "Previous $period")
            }
        }
        Text(
            plan.title,
            style = MaterialTheme.typography.titleSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).padding(horizontal = if (steps) 0.dp else 12.dp).testTag("plan-title"),
        )
        // Today alone: its day's count here, instead of a header repeating the title (T5 D13).
        val subtitle = if (titled(plan)) plan.days.single().list.subtitle else ""
        if (subtitle.isNotEmpty()) {
            Text(
                subtitle,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(end = 8.dp).testTag("plan-subtitle"),
            )
        }
        if (steps) {
            IconButton(onClick = { send(Event.Command(CommandId.NEXTWEEK)) }, modifier = Modifier.testTag("next-week")) {
                Icon(Icons.ChevronRight, contentDescription = "Next $period")
            }
            IconButton(onClick = { send(Event.Command(CommandId.THISWEEK)) }, modifier = Modifier.testTag("this-week")) {
                Icon(Icons.Today, contentDescription = "This $period", tint = MaterialTheme.colorScheme.primary)
            }
        }
        if (oneLine) PlanModes(plan.mode, send, Modifier.width(320.dp).padding(end = 8.dp))
    }
    if (!oneLine) {
        PlanModes(plan.mode, send, Modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp, bottom = 6.dp))
    }
}

@Composable
private fun PlanModes(mode: PlanMode, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    SingleChoiceSegmentedButtonRow(modifier.height(36.dp)) {
        Modes.forEachIndexed { i, (m, label, tag) ->
            SegmentedButton(
                selected = mode == m,
                onClick = { send(Event.Nav(NavEvent.SetPlanMode(m))) },
                shape = SegmentedButtonDefaults.itemShape(i, Modes.size),
                icon = {},
                contentPadding = PaddingValues(horizontal = 4.dp),
                modifier = Modifier.weight(1f).testTag("plan-mode:$tag"),
            ) {
                Text(label, style = MaterialTheme.typography.labelMedium, maxLines = 1)
            }
        }
    }
}

/** "3 overdue" with the roll to today, in the modes that don't list the overdue tasks. */
@Composable
private fun OverdueBar(label: String, send: (Event) -> Unit) {
    Box(Modifier.fillMaxWidth().height(36.dp)) {
        Row(Modifier.fillMaxSize().padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                label,
                style = MaterialTheme.typography.labelMedium,
                color = LocalShades.current.danger,
                modifier = Modifier.weight(1f).testTag("plan-overdue"),
            )
            TextButton(onClick = { send(Event.Command(CommandId.ROLLOVERDUE)) }, modifier = Modifier.testTag("roll-overdue")) {
                Text("Roll to today", style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}
