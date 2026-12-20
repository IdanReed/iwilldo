package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ListId
import com.idanreed.iwilldo.shared.ListVm
import com.idanreed.iwilldo.shared.TaskVm

/** The two spike lists, tasks named by title (title = id). */
fun lists(inbox: List<String>, today: List<String>): List<ListVm> =
    listOf(
        ListVm(ListId.INBOX, "Inbox", inbox.map { TaskVm(it, it, false, false) }),
        ListVm(ListId.TODAY, "Today", today.map { TaskVm(it, it, false, false) }),
    )

@JvmName("listTitles")
fun List<ListVm>.titles(list: ListId): List<String> = first { it.id == list }.tasks.map { it.title }

fun List<PlanRow>.titles(list: ListId): List<String> =
    filterIsInstance<PlanRow.Task>().filter { it.list == list }.map { it.task.title }

/** Row heights of the fake layout, px. */
const val HEADER_H = 40
const val TASK_H = 56
const val EMPTY_H = 44

fun height(row: PlanRow): Int =
    when (row) {
        is PlanRow.Header -> HEADER_H
        is PlanRow.Task -> TASK_H
        is PlanRow.Empty -> EMPTY_H
    }

/** Lays [rows] out like a LazyColumn scrolled by [scroll] px, [viewport] px tall (no sticky pinning). */
fun layout(rows: List<PlanRow>, scroll: Int = 0, viewport: Int = 10_000): List<Slot> {
    var y = -scroll
    val slots = ArrayList<Slot>()
    rows.forEachIndexed { i, row ->
        val h = height(row)
        if (y + h > 0 && y < viewport) slots += Slot(i, row.key, y, h)
        y += h
    }
    return slots
}

/** The slot of [title]'s row in [slots]. */
fun List<Slot>.of(title: String): Slot = first { it.key == taskKey(title) }

fun List<Slot>.header(list: ListId): Slot = first { it.key == headerKey(list) }

/**
 * What the spike core does with `Event.Drag` (crates/core `drag` +
 * `move_task`): `toIndex` counts the target list as displayed before the
 * drag, so in its own list a task dropped below itself lands one higher.
 */
fun coreDrag(lists: List<ListVm>, e: Event.Drag): List<ListVm> {
    val source = lists.first { it.id == e.from }.tasks
    val task = source.getOrNull(e.fromIndex.toInt()) ?: return lists
    val index =
        if (e.from == e.to && e.toIndex > e.fromIndex) e.toIndex.toInt() - 1 else e.toIndex.toInt()
    return lists.map { l ->
        val tasks = l.tasks.filterTo(ArrayList()) { it.id != task.id }
        if (l.id == e.to) tasks.add(index.coerceAtMost(tasks.size), task)
        l.copy(tasks = tasks)
    }
}
