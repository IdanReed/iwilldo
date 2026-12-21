package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ListId
import com.idanreed.iwilldo.shared.ListId.INBOX
import com.idanreed.iwilldo.shared.ListId.TODAY
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DragMathTest {
    // Inbox [a b c d], Today [x y]. Layout (px): header:INBOX 0..40, a 40..96,
    // b 96..152, c 152..208, d 208..264, header:TODAY 264..304, x 304..360,
    // y 360..416. Rows are 56 px, headers 40. Going after row R needs the
    // centre past R's top without the dragged row, plus (R + 56) / 2.
    private val l = lists(listOf("a", "b", "c", "d"), listOf("x", "y"))

    private fun at(preview: Preview?, dragged: String, center: Float): Pos? {
        val rows = planRows(l, preview)
        return retarget(rows, taskKey(dragged), center, TASK_H, layout(rows))
    }

    @Test
    fun theSlotGoesWhereItsCentreIsNearest() {
        // Dragging a: without it, b is at 40..96, so a goes after b past 96.
        assertEquals(Pos(INBOX, 0), at(null, "a", 68f))
        assertEquals(Pos(INBOX, 0), at(null, "a", 95f))
        assertEquals(Pos(INBOX, 1), at(null, "a", 97f))
        // Dragging d: a, b and c stay put; it stays after c past 152 + 56.
        assertEquals(Pos(INBOX, 3), at(null, "d", 236f))
        assertEquals(Pos(INBOX, 3), at(null, "d", 209f))
        assertEquals(Pos(INBOX, 2), at(null, "d", 207f))
        assertEquals(Pos(INBOX, 1), at(null, "d", 151f))
    }

    @Test
    fun aFastMoveStepsPastSeveralRows() {
        assertEquals(Pos(INBOX, 3), at(null, "a", 240f))
        assertEquals(Pos(INBOX, 0), at(null, "d", 60f))
    }

    /** No history: the same finger gives the same target whatever the list shows now. */
    @Test
    fun theTargetDependsOnlyOnTheFinger() {
        for (dragged in listOf("a", "c", "x", "y")) {
            val targets =
                ListId.entries.flatMap { list ->
                    val others = l.first { it.id == list }.tasks.count { it.id != dragged }
                    (0..others).map { Pos(list, it) }
                }
            for (center in -100..520) {
                val y = center + 0.5f
                val expected = at(null, dragged, y)
                for (t in targets) assertEquals("$dragged at $y, shown at $t", expected, at(Preview(dragged, t), dragged, y))
            }
        }
    }

    @Test
    fun aRowBroughtBackToItsPlaceIsHome() {
        for (preview in listOf(Preview("b", Pos(INBOX, 3)), Preview("b", Pos(TODAY, 1)), null)) {
            // b's own centre is 124; half a row of slack either way.
            assertEquals(Pos(INBOX, 1), at(preview, "b", 124f))
            assertEquals(Pos(INBOX, 1), at(preview, "b", 124f - 27f))
            assertEquals(Pos(INBOX, 1), at(preview, "b", 124f + 27f))
        }
    }

    @Test
    fun crossingTheTodayHeaderMovesTheTargetIntoToday() {
        // Dragging d: without it the Today header is at 208..248, so past 208 + 48.
        assertEquals(Pos(INBOX, 3), at(null, "d", 255f))
        assertEquals(Pos(TODAY, 0), at(null, "d", 257f))
        assertEquals(Pos(TODAY, 1), at(null, "d", 305f))
        val inToday = Preview("d", Pos(TODAY, 0))
        assertEquals(Pos(INBOX, 3), at(inToday, "d", 255f))
        assertEquals(Pos(TODAY, 0), at(inToday, "d", 257f))
    }

    @Test
    fun crossingTheTodayHeaderUpwardsLandsAtTheInboxEnd() {
        // Dragging x: the header stays at 264..304, so x stays in Today past 312.
        assertEquals(Pos(TODAY, 0), at(null, "x", 332f))
        assertEquals(Pos(TODAY, 0), at(null, "x", 313f))
        assertEquals(Pos(INBOX, 4), at(null, "x", 311f))
        assertEquals(Pos(INBOX, 3), at(null, "x", 263f))
    }

    @Test
    fun anEmptyListTakesADrop() {
        // header:INBOX 0..40, a 40..96, b 96..152, header:TODAY 152..192,
        // empty:TODAY 192..236. Without b the Today header is at 96..136.
        val rows = planRows(lists(listOf("a", "b"), emptyList()))
        val at = { center: Float -> retarget(rows, taskKey("b"), center, TASK_H, layout(rows)) }
        assertEquals(Pos(INBOX, 1), at(124f))
        assertEquals(Pos(INBOX, 1), at(143f))
        assertEquals(Pos(TODAY, 0), at(145f))
        assertEquals(Pos(TODAY, 0), at(214f))
        assertEquals(Pos(TODAY, 0), at(400f))
    }

    @Test
    fun nothingGoesAboveTheFirstHeader() {
        assertEquals(Pos(INBOX, 0), at(null, "a", 0f))
        assertEquals(Pos(INBOX, 0), at(null, "c", -500f))
    }

    @Test
    fun aStaleLayoutIsIgnored() {
        val before = planRows(l)
        val after = planRows(l, Preview("a", Pos(INBOX, 1)))
        assertNull(retarget(after, taskKey("a"), 200f, TASK_H, layout(before)))
        assertNull(retarget(after, taskKey("a"), 200f, TASK_H, emptyList()))
    }

    @Test
    fun rowsOfDifferentHeightsDoNotOscillate() {
        val tall = lists(listOf("a", "tall"), emptyList())
        // Before: a 40..96, tall 96..216. Without a, tall is at 40..160, so a
        // goes after it past 40 + (120 + 56) / 2 = 128.
        val before = planRows(tall)
        val slots = listOf(Slot(0, headerKey(INBOX), 0, 40), Slot(1, taskKey("a"), 40, 56), Slot(2, taskKey("tall"), 96, 120))
        // After: tall 40..160, a 160..216. The same threshold.
        val after = planRows(tall, Preview("a", Pos(INBOX, 1)))
        val moved = listOf(Slot(0, headerKey(INBOX), 0, 40), Slot(1, taskKey("tall"), 40, 120), Slot(2, taskKey("a"), 160, 56))
        for ((rows, layout) in listOf(before to slots, after to moved)) {
            assertEquals(Pos(INBOX, 0), retarget(rows, taskKey("a"), 127f, TASK_H, layout))
            assertEquals(Pos(INBOX, 1), retarget(rows, taskKey("a"), 129f, TASK_H, layout))
        }
    }

    @Test
    fun anOffScreenSlotIsPlacedByTheVisibleRows() {
        // Inbox t0..t19, scrolled 600 px in a 400 px viewport: t10..t17 are
        // laid out (t_i at 56 i - 560), with the Inbox header pinned over them.
        val long = lists((0 until 20).map { "t$it" }, listOf("x"))
        val rows = planRows(long)
        val slots = listOf(Slot(0, headerKey(INBOX), 0, HEADER_H)) + layout(rows, scroll = 600, viewport = 400)
        assertTrue(slots.none { it.key == taskKey("t0") || it.key == taskKey("t19") })
        // From above (t0): without it rows move up 56; after t13 (168 < 200 < 224).
        assertEquals(Pos(INBOX, 13), retarget(rows, taskKey("t0"), 200f, TASK_H, slots))
        // From below (t19): after t12 (112 + 56 = 168 < 200 < 224).
        assertEquals(Pos(INBOX, 13), retarget(rows, taskKey("t19"), 200f, TASK_H, slots))
    }

    @Test
    fun aPinnedHeaderDoesNotCount() {
        // Today x0..x9 under 20 Inbox tasks, scrolled 1300 px: x1..x8 laid
        // out (x_j at 56 j - 100), the Today header pinned at 0..40.
        val rows = planRows(lists((0 until 20).map { "t$it" }, (0 until 10).map { "x$it" }))
        val today = rows.indexOfFirst { it.key == headerKey(TODAY) }
        val slots = listOf(Slot(today, headerKey(TODAY), 0, HEADER_H)) + layout(rows, scroll = 1300, viewport = 400)
        assertEquals(taskKey("x1"), slots[1].key)
        assertEquals(Pos(TODAY, 5), retarget(rows, taskKey("x5"), 208f, TASK_H, slots))
        // Counted at 0..40, the header would send these to the Inbox.
        assertEquals(Pos(TODAY, 2), retarget(rows, taskKey("x5"), 20f, TASK_H, slots))
        assertEquals(Pos(TODAY, 1), retarget(rows, taskKey("x5"), 5f, TASK_H, slots))
        // A header at the top in its place (its next row right under it) counts.
        val top = planRows(l)
        assertEquals(Pos(INBOX, 4), retarget(top, taskKey("x"), 30f, TASK_H, layout(top, scroll = 264)))
    }

    @Test
    fun aLongPressOnAPinnedHeaderFindsTheHeader() {
        val rows = planRows(lists((0 until 20).map { "t$it" }, emptyList()))
        val slots = listOf(Slot(0, headerKey(INBOX), 0, HEADER_H), Slot(11, taskKey("t10"), -20, TASK_H), Slot(12, taskKey("t11"), 36, TASK_H))
        assertEquals(headerKey(INBOX), slotAt(10f, slots, rows)?.key)
        assertEquals(headerKey(INBOX), slotAt(30f, slots, rows)?.key)
        assertEquals(taskKey("t11"), slotAt(45f, slots, rows)?.key)
        assertNull(slotAt(500f, slots, rows))
    }

    @Test
    fun posAfterMoveCountsTasksUnderTheNearestHeader() {
        val rows = planRows(l)
        assertEquals(Pos(INBOX, 2), posAfterMove(rows, 1, 3))
        assertEquals(Pos(TODAY, 0), posAfterMove(rows, 1, 5))
        assertEquals(Pos(TODAY, 2), posAfterMove(rows, 1, 7))
        assertEquals(Pos(INBOX, 4), posAfterMove(rows, 6, 5))
    }

    @Test
    fun dropEventsUseTheCoresIndicesBeforeTheDrag() {
        // crates/core `drag_within_a_list_counts_indices_before_the_drag`.
        val abcd = lists(listOf("a", "b", "c", "d"), emptyList())
        assertEquals(Event.Drag(INBOX, 0u, INBOX, 3u), dropEvent(abcd, "a", Pos(INBOX, 2)))
        assertEquals(Event.Drag(INBOX, 3u, INBOX, 0u), dropEvent(abcd, "d", Pos(INBOX, 0)))
        // crates/core `drag_across_lists_is_one_gesture`.
        val ab = lists(listOf("a", "b"), listOf("x", "y"))
        assertEquals(Event.Drag(INBOX, 1u, TODAY, 1u), dropEvent(ab, "b", Pos(TODAY, 1)))
    }

    @Test
    fun aDropWhereTheDragStartedSendsNothing() {
        assertNull(dropEvent(l, "b", Pos(INBOX, 1)))
        assertNull(dropEvent(l, "nope", Pos(INBOX, 1)))
    }

    /** The preview a drop shows is exactly what the core makes of its event. */
    @Test
    fun everyDropDoesWhatThePreviewShowed() {
        var cases = 0
        for (nInbox in 0..4) {
            for (nToday in 0..4) {
                val l = lists((0 until nInbox).map { "i$it" }, (0 until nToday).map { "t$it" })
                for (task in l.flatMap { it.tasks }) {
                    for (list in ListId.entries) {
                        val others = l.first { it.id == list }.tasks.count { it.id != task.id }
                        for (index in 0..others) {
                            val target = Pos(list, index)
                            val shown = planRows(l, Preview(task.id, target))
                            val event = dropEvent(l, task.id, target)
                            val after = event?.let { coreDrag(l, it) } ?: l
                            val message = "${task.id} → $target in $l"
                            for (id in ListId.entries) assertEquals(message, shown.titles(id), after.titles(id))
                            val unchanged = ListId.entries.all { shown.titles(it) == l.titles(it) }
                            assertEquals(message, unchanged, event == null)
                            cases++
                        }
                    }
                }
            }
        }
        assertTrue(cases > 300)
    }

    @Test
    fun theSheetMovesToTheEndOfAList() {
        assertEquals(Event.Drag(INBOX, 1u, TODAY, 2u), moveToEndEvent(l, "b", TODAY))
        assertEquals(Event.Drag(TODAY, 0u, TODAY, 2u), moveToEndEvent(l, "x", TODAY))
        assertEquals(listOf("y", "x"), coreDrag(l, moveToEndEvent(l, "x", TODAY)!!).titles(TODAY))
        assertEquals(Event.Drag(TODAY, 0u, INBOX, 4u), moveToEndEvent(l, "x", INBOX))
        assertNull(moveToEndEvent(l, "y", TODAY))
        assertNull(moveToEndEvent(l, "nope", TODAY))
    }

    @Test
    fun autoScrollRunsOnlyNearTheEdges() {
        val v = { y: Float -> autoScrollVelocity(y, 1000f, 100f, 2000f) }
        assertEquals(0f, v(500f))
        assertEquals(0f, v(100f))
        assertEquals(0f, v(900f))
        assertEquals(-2000f, v(0f))
        assertEquals(-2000f, v(-50f))
        assertEquals(2000f, v(1000f))
        assertEquals(2000f, v(1300f))
        assertEquals(1150f, v(950f), 0.01f)
        assertEquals(-300f, v(99.99f), 1f)
        // A short viewport keeps a still zone in the middle.
        assertEquals(0f, autoScrollVelocity(75f, 150f, 100f, 2000f))
        assertTrue(autoScrollVelocity(40f, 150f, 100f, 2000f) < 0f)
        assertEquals(0f, autoScrollVelocity(10f, 0f, 100f, 2000f))
    }
}
