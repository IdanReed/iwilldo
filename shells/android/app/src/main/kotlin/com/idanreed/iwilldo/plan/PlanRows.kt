package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.DayVm
import com.idanreed.iwilldo.shared.ItemRef
import com.idanreed.iwilldo.shared.ListRef
import com.idanreed.iwilldo.shared.ListVm
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowVm

/**
 * One list of a drag screen: a plan day, or one of a source's lists (a
 * section, the stash, the overdue group). [date] is its key in the flat
 * list (a day's date, or [listKey] for other lists), [list] the core's
 * `ListRef` (a drop into an empty list names it). [tasks] are its todo task
 * rows in the core's order, the only rows that move; [extras] are drawn
 * after them and never move (upcoming occurrences, done tasks, the fold).
 */
data class PlanList(
    val date: String,
    val title: String,
    val isToday: Boolean,
    val tasks: List<RowVm>,
    val list: ListRef = ListRef.Day(date),
    val extras: List<PlanExtra> = emptyList(),
)

/**
 * A row drawn after a list's tasks: [row] (a done task, an upcoming
 * occurrence), or the done rows' header [label] ("Done · 3"), [folded] when
 * the core hides them.
 */
data class PlanExtra(val key: String, val row: RowVm?, val label: String? = null, val folded: Boolean = false)

/** The plan's days (`ViewModel.plan.days`) as drag lists. */
fun planLists(days: List<DayVm>, withExtras: Boolean = false): List<PlanList> =
    days.map { day ->
        PlanList(
            date = day.date,
            title = day.longLabel,
            isToday = day.isToday,
            tasks = day.list.rows.filter { it.kind == RowKind.TASK },
            extras = if (withExtras) extrasOf(day.date, day.list, day.upcoming) else emptyList(),
        )
    }

/** A source's lists (`ViewModel.sources.lists`) as drag lists. */
fun sourceLists(lists: List<ListVm>, withExtras: Boolean = true): List<PlanList> =
    lists.map { list ->
        val key = listKey(list.list)
        PlanList(
            date = key,
            title = list.title,
            isToday = false,
            tasks = list.rows.filter { it.kind == RowKind.TASK || it.kind == RowKind.TEMPLATE },
            list = list.list,
            extras = if (withExtras) extrasOf(key, list, emptyList()) else emptyList(),
        )
    }

/**
 * Upcoming occurrences, then, when the list has done tasks, their header
 * ("Done · 3", always drawn, so a section's fold can be closed again as well
 * as opened) and the done rows unless the core folds them.
 */
fun extrasOf(key: String, list: ListVm, upcoming: List<RowVm>): List<PlanExtra> {
    val extras = ArrayList<PlanExtra>()
    for (row in upcoming) extras += PlanExtra("upcoming:${itemKey(row.row.item)}", row)
    if (list.done.isEmpty()) return extras
    extras += PlanExtra("fold:$key", null, "Done · ${list.done.size}", folded = list.doneFolded)
    if (!list.doneFolded) {
        for (row in list.done) extras += PlanExtra("done:${itemKey(row.row.item)}", row)
    }
    return extras
}

/** A stable key for a list: days by date, sections by id. */
fun listKey(list: ListRef): String =
    when (list) {
        is ListRef.Day -> list.date
        is ListRef.Section -> "section:${list.id}"
        is ListRef.Checklist -> "checklist:${list.parent}"
        ListRef.Stash -> "stash"
        ListRef.Overdue -> "overdue"
        ListRef.Search -> "search"
        ListRef.Trash -> "trash"
        ListRef.Tree -> "tree"
    }

/** A stable key for what a row shows. */
fun itemKey(item: ItemRef): String =
    when (item) {
        is ItemRef.Task -> item.id
        is ItemRef.Template -> "template:${item.id}"
        is ItemRef.Upcoming -> "${item.template}@${item.date}"
        is ItemRef.ChecklistItem -> item.id
        is ItemRef.Folder -> "folder:${item.id}"
        is ItemRef.Project -> "project:${item.id}"
        ItemRef.Placeholder -> "placeholder"
    }

/** The task (or template) a row shows, or null (a placeholder). */
fun taskId(row: RowVm): String? =
    when (val item = row.row.item) {
        is ItemRef.Task -> item.id
        is ItemRef.Template -> "template:${item.id}"
        else -> null
    }

/** A place in one of the lists: `index` 0 is the top. */
data class Pos(val day: String, val index: Int)

/**
 * One row of a drag screen's single `LazyColumn`: a sticky header per list,
 * then its tasks (or an "empty" row, so an empty list still has a place to
 * drop into), then its extras. Keys are stable across reorders and moves
 * between lists, which keeps the dragged row's composition (and the rows'
 * placement animations) intact.
 */
sealed interface PlanRow {
    val key: String
    val day: String

    data class Header(override val day: String, val title: String, val count: Int, val isToday: Boolean) : PlanRow {
        override val key: String
            get() = headerKey(day)
    }

    /** `index` is the task's place in its list as shown (the preview, mid-drag). */
    data class Task(override val day: String, val index: Int, val id: String, val row: RowVm) : PlanRow {
        override val key: String
            get() = taskKey(id)
    }

    data class Empty(override val day: String) : PlanRow {
        override val key: String
            get() = "empty:$day"
    }

    /** A row after a list's tasks that never moves. */
    data class Extra(override val day: String, val extra: PlanExtra) : PlanRow {
        override val key: String
            get() = extra.key
    }
}

fun headerKey(day: String): String = "header:$day"

fun taskKey(id: String): String = "task:$id"

/** The drag preview: task [taskId] shown at [target] instead of where the core has it. */
data class Preview(val taskId: String, val target: Pos)

/** Where the core has task [taskId], or null. */
fun positionOf(lists: List<PlanList>, taskId: String): Pos? {
    for (list in lists) {
        val i = list.tasks.indexOfFirst { taskId(it) == taskId }
        if (i >= 0) return Pos(list.date, i)
    }
    return null
}

/** The row of task [taskId], or null. */
fun rowOf(lists: List<PlanList>, taskId: String): RowVm? =
    lists.firstNotNullOfOrNull { l -> l.tasks.find { taskId(it) == taskId } }

/**
 * The lists flattened into rows, with [preview] (if any) applied: the
 * previewed task leaves its list and is inserted at its target. This is the
 * only local reordering the shell does, and only while a drag is in flight.
 */
fun planRows(lists: List<PlanList>, preview: Preview? = null): List<PlanRow> {
    val moving = preview?.let { p -> rowOf(lists, p.taskId)?.takeIf { lists.any { it.date == p.target.day } } }
    val rows = ArrayList<PlanRow>()
    for (list in lists) {
        val tasks = list.tasks.filterTo(ArrayList()) { moving == null || taskId(it) != preview.taskId }
        if (moving != null && preview.target.day == list.date) {
            tasks.add(preview.target.index.coerceIn(0, tasks.size), moving)
        }
        rows += PlanRow.Header(list.date, list.title, tasks.size, list.isToday)
        if (tasks.isEmpty()) {
            rows += PlanRow.Empty(list.date)
        } else {
            tasks.forEachIndexed { i, task -> taskId(task)?.let { rows += PlanRow.Task(list.date, i, it, task) } }
        }
        for (extra in list.extras) rows += PlanRow.Extra(list.date, extra)
    }
    return rows
}
