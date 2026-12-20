package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.ListId.INBOX
import com.idanreed.iwilldo.shared.ListId.TODAY
import org.junit.Assert.assertEquals
import org.junit.Test

class PlanRowsTest {
    @Test
    fun flattensListsUnderTheirHeaders() {
        val rows = planRows(lists(inbox = listOf("a", "b"), today = emptyList()))
        assertEquals(
            listOf("header:INBOX", "task:a", "task:b", "header:TODAY", "empty:TODAY"),
            rows.map { it.key },
        )
        assertEquals(listOf(2, 0), rows.filterIsInstance<PlanRow.Header>().map { it.count })
        assertEquals(listOf(0, 1), rows.filterIsInstance<PlanRow.Task>().map { it.index })
    }

    @Test
    fun previewReordersWithinAList() {
        val rows = planRows(lists(listOf("a", "b", "c"), listOf("x")), Preview("a", Pos(INBOX, 2)))
        assertEquals(listOf("b", "c", "a"), rows.titles(INBOX))
        assertEquals(listOf("x"), rows.titles(TODAY))
    }

    @Test
    fun previewMovesAcrossListsAndUpdatesCounts() {
        val rows = planRows(lists(listOf("a"), listOf("x", "y")), Preview("a", Pos(TODAY, 1)))
        assertEquals(emptyList<String>(), rows.titles(INBOX))
        assertEquals(listOf("x", "a", "y"), rows.titles(TODAY))
        assertEquals(
            listOf("header:INBOX", "empty:INBOX", "header:TODAY", "task:x", "task:a", "task:y"),
            rows.map { it.key },
        )
        assertEquals(listOf(0, 3), rows.filterIsInstance<PlanRow.Header>().map { it.count })
    }

    @Test
    fun previewClampsItsIndexAndIgnoresUnknownTasks() {
        val l = lists(listOf("a", "b"), listOf("x"))
        assertEquals(listOf("x", "a"), planRows(l, Preview("a", Pos(TODAY, 99))).titles(TODAY))
        assertEquals(planRows(l), planRows(l, Preview("nope", Pos(TODAY, 0))))
    }
}
