package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.DayVm
import com.idanreed.iwilldo.shared.ItemRef
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowVm

/**
 * One day of the plan as the drag screen shows it: its todo task rows, in
 * the core's order. Done tasks sit under the core's fold, which this screen
 * doesn't draw; upcoming recurring occurrences aren't tasks yet.
 */
data class PlanList(val date: String, val title: String, val isToday: Boolean, val tasks: List<RowVm>)

/** The plan's days (`ViewModel.plan.days`) as drag lists. */
fun planLists(days: List<DayVm>): List<PlanList> =
    days.map { day -> PlanList(day.date, day.longLabel, day.isToday, day.list.rows.filter { it.kind == RowKind.TASK }) }

/** The task a row shows, or null (a placeholder). */
fun taskId(row: RowVm): String? = (row.row.item as? ItemRef.Task)?.id

/** A place in one of the plan's days: `index` 0 is the top. */
data class Pos(val day: String, val index: Int)

/**
 * One row of the plan's single `LazyColumn`: a sticky header per day, then
 * its tasks (or an "empty" row, so an empty day still has a place to drop
 * into). Keys are stable across reorders and moves between days, which keeps
 * the dragged row's composition (and the rows' placement animations) intact.
 */
sealed interface PlanRow {
    val key: String
    val day: String

    data class Header(override val day: String, val title: String, val count: Int, val isToday: Boolean) : PlanRow {
        override val key: String
            get() = headerKey(day)
    }

    /** `index` is the task's place in its day as shown (the preview, mid-drag). */
    data class Task(override val day: String, val index: Int, val id: String, val row: RowVm) : PlanRow {
        override val key: String
            get() = taskKey(id)
    }

    data class Empty(override val day: String) : PlanRow {
        override val key: String
            get() = "empty:$day"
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
 * The plan's days flattened into rows, with [preview] (if any) applied: the
 * previewed task leaves its day and is inserted at its target. This is the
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
    }
    return rows
}
