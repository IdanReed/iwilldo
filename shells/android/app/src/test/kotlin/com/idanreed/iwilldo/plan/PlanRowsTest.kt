package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.DayVm
import com.idanreed.iwilldo.shared.ItemRef
import com.idanreed.iwilldo.shared.ListRef
import com.idanreed.iwilldo.shared.ListVm
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowRef
import org.junit.Assert.assertEquals
import org.junit.Test

class PlanRowsTest {
    @Test
    fun flattensDaysUnderTheirHeaders() {
        val rows = planRows(lists(a = listOf("a", "b"), b = emptyList()))
        assertEquals(listOf("header:$A", "task:a", "task:b", "header:$B", "empty:$B"), rows.map { it.key })
        assertEquals(listOf(2, 0), rows.filterIsInstance<PlanRow.Header>().map { it.count })
        assertEquals(listOf(0, 1), rows.filterIsInstance<PlanRow.Task>().map { it.index })
    }

    @Test
    fun previewReordersWithinADay() {
        val rows = planRows(lists(listOf("a", "b", "c"), listOf("x")), Preview("a", Pos(A, 2)))
        assertEquals(listOf("b", "c", "a"), rows.titles(A))
        assertEquals(listOf("x"), rows.titles(B))
    }

    @Test
    fun previewMovesAcrossDaysAndUpdatesCounts() {
        val rows = planRows(lists(listOf("a"), listOf("x", "y")), Preview("a", Pos(B, 1)))
        assertEquals(emptyList<String>(), rows.titles(A))
        assertEquals(listOf("x", "a", "y"), rows.titles(B))
        assertEquals(listOf("header:$A", "empty:$A", "header:$B", "task:x", "task:a", "task:y"), rows.map { it.key })
        assertEquals(listOf(0, 3), rows.filterIsInstance<PlanRow.Header>().map { it.count })
    }

    @Test
    fun previewClampsItsIndexAndIgnoresUnknownTasks() {
        val l = lists(listOf("a", "b"), listOf("x"))
        assertEquals(listOf("x", "a"), planRows(l, Preview("a", Pos(B, 99))).titles(B))
        assertEquals(planRows(l), planRows(l, Preview("nope", Pos(B, 0))))
        assertEquals(planRows(l), planRows(l, Preview("a", Pos("2026-12-31", 0))))
    }

    /** The plan's days become drag lists of their todo tasks; a placeholder row is no task. */
    @Test
    fun theCoresDaysBecomeDragLists() {
        val placeholder = task(B, "No tasks").copy(row = RowRef(ListRef.Day(B), ItemRef.Placeholder), kind = RowKind.PLACEHOLDER)
        val days =
            listOf(
                day(A, "Monday, 21 December", today = true, rows = listOf(task(A, "a"), task(A, "b"))),
                day(B, "Tuesday, 22 December", today = false, rows = listOf(placeholder)),
            )
        assertEquals(lists(listOf("a", "b"), emptyList()), planLists(days))
        assertEquals(null, taskId(placeholder))
        assertEquals("a", taskId(task(A, "a")))
    }

    /** A list's done tasks always have their header, folded or not (T5 D6: a fold that can be closed again). */
    @Test
    fun doneTasksHaveAHeaderFoldedOrNot() {
        val done = listOf(task(A, "d1").copy(done = true), task(A, "d2").copy(done = true))
        val open = ListVm(ListRef.Day(A), "Mon", "", listOf(task(A, "a")), done, false, true, false)
        assertEquals(
            listOf(PlanExtra("fold:$A", null, "Done · 2", folded = false), PlanExtra("done:d1", done[0]), PlanExtra("done:d2", done[1])),
            extrasOf(A, open, emptyList()),
        )
        assertEquals(listOf(PlanExtra("fold:$A", null, "Done · 2", folded = true)), extrasOf(A, open.copy(doneFolded = true), emptyList()))
        assertEquals(emptyList<PlanExtra>(), extrasOf(A, open.copy(done = emptyList()), emptyList()))
        assertEquals(emptyList<PlanExtra>(), extrasOf(A, open.copy(done = emptyList(), doneFolded = true), emptyList()))
    }

    private fun day(date: String, label: String, today: Boolean, rows: List<com.idanreed.iwilldo.shared.RowVm>) =
        DayVm(
            date = date,
            label = label.take(6),
            longLabel = label,
            isToday = today,
            isPast = false,
            inPeriod = true,
            list = ListVm(ListRef.Day(date), label.take(6), "", rows, emptyList(), false, true, false),
            upcoming = emptyList(),
        )
}
