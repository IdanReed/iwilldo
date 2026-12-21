package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.ListId
import com.idanreed.iwilldo.shared.ListVm
import com.idanreed.iwilldo.shared.TaskVm

/** A place in one of the core's lists: `index` 0 is the top. */
data class Pos(val list: ListId, val index: Int)

/**
 * One row of the plan's single `LazyColumn`: a sticky header per list, then
 * its tasks (or an "empty" row, so an empty list still has a place to drop
 * into). Keys are stable across reorders, which keeps the dragged row's
 * composition (and the rows' placement animations) intact.
 */
sealed interface PlanRow {
    val key: String
    val list: ListId

    data class Header(override val list: ListId, val title: String, val count: Int) : PlanRow {
        override val key: String
            get() = headerKey(list)
    }

    /** `index` is the task's place in its list as shown (the preview, mid-drag). */
    data class Task(override val list: ListId, val index: Int, val task: TaskVm) : PlanRow {
        override val key: String
            get() = taskKey(task.id)
    }

    data class Empty(override val list: ListId, val title: String) : PlanRow {
        override val key: String
            get() = "empty:${list.name}"
    }
}

fun headerKey(list: ListId): String = "header:${list.name}"

fun taskKey(id: String): String = "task:$id"

/** The drag preview: task [taskId] shown at [target] instead of where the core has it. */
data class Preview(val taskId: String, val target: Pos)

/** Where the core has task [taskId], or null. */
fun positionOf(lists: List<ListVm>, taskId: String): Pos? {
    for (list in lists) {
        val i = list.tasks.indexOfFirst { it.id == taskId }
        if (i >= 0) return Pos(list.id, i)
    }
    return null
}

/**
 * The core's lists flattened into rows, with [preview] (if any) applied: the
 * previewed task leaves its list and is inserted at its target. This is the
 * only local reordering the shell does, and only while a drag is in flight.
 */
fun planRows(lists: List<ListVm>, preview: Preview? = null): List<PlanRow> {
    val moving =
        preview?.let { p ->
            lists.firstNotNullOfOrNull { l -> l.tasks.find { it.id == p.taskId } }
                ?.takeIf { lists.any { it.id == p.target.list } }
        }
    val rows = ArrayList<PlanRow>()
    for (list in lists) {
        val tasks = list.tasks.filterTo(ArrayList()) { it.id != moving?.id }
        if (moving != null && preview.target.list == list.id) {
            tasks.add(preview.target.index.coerceIn(0, tasks.size), moving)
        }
        rows += PlanRow.Header(list.id, list.title, tasks.size)
        if (tasks.isEmpty()) {
            rows += PlanRow.Empty(list.id, list.title)
        } else {
            tasks.forEachIndexed { i, task -> rows += PlanRow.Task(list.id, i, task) }
        }
    }
    return rows
}
