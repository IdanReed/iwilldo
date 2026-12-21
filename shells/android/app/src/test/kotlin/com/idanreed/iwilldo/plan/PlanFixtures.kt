package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ItemRef
import com.idanreed.iwilldo.shared.ListRef
import com.idanreed.iwilldo.shared.NatureVm
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowRef
import com.idanreed.iwilldo.shared.RowVm

/** The two days the tests drag between (a Monday and the Tuesday after). */
const val A = "2026-12-21"
const val B = "2026-12-22"
val DAYS = listOf(A, B)

/** A todo task row of [day], named by title (title = id). */
fun task(day: String, title: String): RowVm =
    RowVm(
        row = RowRef(ListRef.Day(day), ItemRef.Task(title)),
        title = title,
        kind = RowKind.TASK,
        done = false,
        nature = NatureVm.UNKNOWN,
        assignee = null,
        home = null,
        day = null,
        stashed = false,
        recurring = false,
        hasDescription = false,
        checklist = null,
        focused = false,
        selected = false,
        cut = false,
        draggable = true,
    )

const val C = "2026-12-23"

/** Days [A], [B] and [C] holding these tasks. */
fun days(a: List<String>, b: List<String>, c: List<String>): List<PlanList> =
    lists(a, b) + PlanList(C, "Wednesday, 23 December", isToday = false, tasks = c.map { task(C, it) })

/** Days [A] and [B] holding these tasks. */
fun lists(a: List<String>, b: List<String>): List<PlanList> =
    listOf(
        PlanList(A, "Monday, 21 December", isToday = true, tasks = a.map { task(A, it) }),
        PlanList(B, "Tuesday, 22 December", isToday = false, tasks = b.map { task(B, it) }),
    )

@JvmName("listTitles")
fun List<PlanList>.titles(day: String): List<String> = first { it.date == day }.tasks.map { it.title }

fun List<PlanRow>.titles(day: String): List<String> =
    filterIsInstance<PlanRow.Task>().filter { it.day == day }.map { it.row.title }

/** Row heights of the fake layout, px. */
const val HEADER_H = 40
const val TASK_H = 56
const val EMPTY_H = 44

fun height(row: PlanRow): Int =
    when (row) {
        is PlanRow.Header -> HEADER_H
        is PlanRow.Task -> TASK_H
        is PlanRow.Empty -> EMPTY_H
        is PlanRow.Extra -> TASK_H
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

/**
 * What the core does with a `PointerEvent.Drop` of one day row onto a day
 * (`crates/domain` drop.rs: `next_to` puts it before (`Top`) or after
 * (`Bottom`) the named row, counted without the dragged one; `end` prepends
 * or appends to a day's list). The dragged task keeps its id and changes day.
 */
fun coreDrop(lists: List<PlanList>, event: Event.Pointer): List<PlanList> {
    val drop = event.value as PointerEvent.Drop
    val moved = (drop.rows.single().item as ItemRef.Task).id
    val task = rowOf(lists, moved) ?: return lists
    fun without(day: String) = lists.first { it.date == day }.tasks.filter { taskId(it) != moved }
    val (day, index) =
        when (val at = drop.at) {
            is DropAt.Row -> {
                val day = (at.row.list as ListRef.Day).date
                val i = without(day).indexOfFirst { it.row == at.row }
                check(i >= 0) { "the core refuses a drop next to a row it doesn't have: $at" }
                day to if (at.edge == Edge.TOP) i else i + 1
            }
            is DropAt.List -> {
                val day = (at.list as ListRef.Day).date
                day to if (at.edge == Edge.TOP) 0 else without(day).size
            }
            is DropAt.Project -> error("not a plan drop: $at")
        }
    return lists.map { l ->
        val tasks = l.tasks.filterTo(ArrayList()) { taskId(it) != moved }
        if (l.date == day) tasks.add(index, task.copy(row = task.row.copy(list = ListRef.Day(day))))
        l.copy(tasks = tasks)
    }
}
