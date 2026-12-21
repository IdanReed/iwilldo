package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ListRef
import com.idanreed.iwilldo.shared.PointerEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DragMathTest {
    // Day A [a b c d], day B [x y]. Layout (px): header:A 0..40, a 40..96,
    // b 96..152, c 152..208, d 208..264, header:B 264..304, x 304..360,
    // y 360..416. Rows are 56 px, headers 40. Going after row R needs the
    // centre past R's top without the dragged row, plus (R + 56) / 2.
    private val l = lists(listOf("a", "b", "c", "d"), listOf("x", "y"))

    private fun at(preview: Preview?, dragged: String, center: Float): Pos? {
        val rows = planRows(l, preview)
        return retarget(rows, taskKey(dragged), center, TASK_H, layout(rows), EMPTY_H)
    }

    @Test
    fun theSlotGoesWhereItsCentreIsNearest() {
        // Dragging a: without it, b is at 40..96, so a goes after b past 96.
        assertEquals(Pos(A, 0), at(null, "a", 68f))
        assertEquals(Pos(A, 0), at(null, "a", 95f))
        assertEquals(Pos(A, 1), at(null, "a", 97f))
        // Dragging d: a, b and c stay put; it stays after c past 152 + 56.
        assertEquals(Pos(A, 3), at(null, "d", 236f))
        assertEquals(Pos(A, 3), at(null, "d", 209f))
        assertEquals(Pos(A, 2), at(null, "d", 207f))
        assertEquals(Pos(A, 1), at(null, "d", 151f))
    }

    @Test
    fun aFastMoveStepsPastSeveralRows() {
        assertEquals(Pos(A, 3), at(null, "a", 240f))
        assertEquals(Pos(A, 0), at(null, "d", 60f))
    }

    /** No history: the same finger gives the same target whatever the list shows now. */
    @Test
    fun theTargetDependsOnlyOnTheFinger() {
        for (dragged in listOf("a", "c", "x", "y")) {
            val targets =
                DAYS.flatMap { day ->
                    val others = l.first { it.date == day }.tasks.count { taskId(it) != dragged }
                    (0..others).map { Pos(day, it) }
                }
            for (center in -100..520) {
                val y = center + 0.5f
                val expected = at(null, dragged, y)
                for (t in targets) assertEquals("$dragged at $y, shown at $t", expected, at(Preview(dragged, t), dragged, y))
            }
        }
    }

    private fun at(l: List<PlanList>, preview: Preview?, dragged: String, center: Float): Pos? {
        val rows = planRows(l, preview)
        return retarget(rows, taskKey(dragged), center, TASK_H, layout(rows), EMPTY_H)
    }

    /**
     * No history across empty days either. A day the slot enters loses its
     * "No tasks" row; counted as if it were still there, the days below don't
     * jump up, so the target doesn't flip to the next day and back (the
     * emulator caught that loop with an empty day above more days).
     */
    @Test
    fun emptyDaysDoNotMakeTheTargetFlip() {
        val plans =
            listOf(
                days(listOf("a", "b"), emptyList(), emptyList()),
                days(listOf("a"), emptyList(), listOf("z")),
                days(emptyList(), listOf("x"), emptyList()),
                days(listOf("a"), listOf("x"), listOf("z")),
            )
        var cases = 0
        for (l in plans) {
            for (task in l.flatMap { it.tasks }) {
                val id = taskId(task)!!
                val targets =
                    l.flatMap { d ->
                        val others = d.tasks.count { taskId(it) != id }
                        (0..others).map { Pos(d.date, it) }
                    }
                for (center in -100..700) {
                    val y = center + 0.5f
                    val expected = at(l, null, id, y)
                    for (t in targets) {
                        assertEquals("$id at $y, shown at $t in ${l.map { it.tasks.size }}", expected, at(l, Preview(id, t), id, y))
                        cases++
                    }
                }
            }
        }
        assertTrue(cases > 10_000)
    }

    @Test
    fun anEmptyDayAboveMoreDaysTakesTheDrop() {
        // header:A 0..40, a 40..96, b 96..152, header:B 152..192, empty:B
        // 192..236, header:C 236..276, empty:C 276..320. Without a, B's
        // header is at 96..136 and its empty row at 136..180.
        val l = days(listOf("a", "b"), emptyList(), emptyList())
        for (preview in listOf(null, Preview("a", Pos(B, 0)))) {
            assertEquals(Pos(A, 1), at(l, preview, "a", 143f))
            assertEquals(Pos(B, 0), at(l, preview, "a", 145f))
            // The middle of B's empty row, as the finger aims on the device.
            assertEquals(Pos(B, 0), at(l, preview, "a", 158f))
            assertEquals(Pos(B, 0), at(l, preview, "a", 227f))
            assertEquals(Pos(C, 0), at(l, preview, "a", 229f))
        }
    }

    @Test
    fun aRowBroughtBackToItsPlaceIsHome() {
        for (preview in listOf(Preview("b", Pos(A, 3)), Preview("b", Pos(B, 1)), null)) {
            // b's own centre is 124; half a row of slack either way.
            assertEquals(Pos(A, 1), at(preview, "b", 124f))
            assertEquals(Pos(A, 1), at(preview, "b", 124f - 27f))
            assertEquals(Pos(A, 1), at(preview, "b", 124f + 27f))
        }
    }

    @Test
    fun crossingADayHeaderMovesTheTargetIntoThatDay() {
        // Dragging d: without it B's header is at 208..248, so past 208 + 48.
        assertEquals(Pos(A, 3), at(null, "d", 255f))
        assertEquals(Pos(B, 0), at(null, "d", 257f))
        assertEquals(Pos(B, 1), at(null, "d", 305f))
        val inB = Preview("d", Pos(B, 0))
        assertEquals(Pos(A, 3), at(inB, "d", 255f))
        assertEquals(Pos(B, 0), at(inB, "d", 257f))
    }

    @Test
    fun crossingADayHeaderUpwardsLandsAtTheEndOfTheDayBefore() {
        // Dragging x: the header stays at 264..304, so x stays in B past 312.
        assertEquals(Pos(B, 0), at(null, "x", 332f))
        assertEquals(Pos(B, 0), at(null, "x", 313f))
        assertEquals(Pos(A, 4), at(null, "x", 311f))
        assertEquals(Pos(A, 3), at(null, "x", 263f))
    }

    @Test
    fun anEmptyListTakesADrop() {
        // header:A 0..40, a 40..96, b 96..152, header:B 152..192,
        // empty:B 192..236. Without b B's header is at 96..136.
        val rows = planRows(lists(listOf("a", "b"), emptyList()))
        val at = { center: Float -> retarget(rows, taskKey("b"), center, TASK_H, layout(rows), EMPTY_H) }
        assertEquals(Pos(A, 1), at(124f))
        assertEquals(Pos(A, 1), at(143f))
        assertEquals(Pos(B, 0), at(145f))
        assertEquals(Pos(B, 0), at(214f))
        assertEquals(Pos(B, 0), at(400f))
    }

    @Test
    fun nothingGoesAboveTheFirstHeader() {
        assertEquals(Pos(A, 0), at(null, "a", 0f))
        assertEquals(Pos(A, 0), at(null, "c", -500f))
    }

    @Test
    fun aStaleLayoutIsIgnored() {
        val before = planRows(l)
        val after = planRows(l, Preview("a", Pos(A, 1)))
        assertNull(retarget(after, taskKey("a"), 200f, TASK_H, layout(before), EMPTY_H))
        assertNull(retarget(after, taskKey("a"), 200f, TASK_H, emptyList(), EMPTY_H))
    }

    @Test
    fun rowsOfDifferentHeightsDoNotOscillate() {
        val tall = lists(listOf("a", "tall"), emptyList())
        // Before: a 40..96, tall 96..216. Without a, tall is at 40..160, so a
        // goes after it past 40 + (120 + 56) / 2 = 128.
        val before = planRows(tall)
        val slots = listOf(Slot(0, headerKey(A), 0, 40), Slot(1, taskKey("a"), 40, 56), Slot(2, taskKey("tall"), 96, 120))
        // After: tall 40..160, a 160..216. The same threshold.
        val after = planRows(tall, Preview("a", Pos(A, 1)))
        val moved = listOf(Slot(0, headerKey(A), 0, 40), Slot(1, taskKey("tall"), 40, 120), Slot(2, taskKey("a"), 160, 56))
        for ((rows, layout) in listOf(before to slots, after to moved)) {
            assertEquals(Pos(A, 0), retarget(rows, taskKey("a"), 127f, TASK_H, layout, EMPTY_H))
            assertEquals(Pos(A, 1), retarget(rows, taskKey("a"), 129f, TASK_H, layout, EMPTY_H))
        }
    }

    @Test
    fun anOffScreenSlotIsPlacedByTheVisibleRows() {
        // Day A t0..t19, scrolled 600 px in a 400 px viewport: t10..t17 are
        // laid out (t_i at 56 i - 560), with A's header pinned over them.
        val long = lists((0 until 20).map { "t$it" }, listOf("x"))
        val rows = planRows(long)
        val slots = listOf(Slot(0, headerKey(A), 0, HEADER_H)) + layout(rows, scroll = 600, viewport = 400)
        assertTrue(slots.none { it.key == taskKey("t0") || it.key == taskKey("t19") })
        // From above (t0): without it rows move up 56; after t13 (168 < 200 < 224).
        assertEquals(Pos(A, 13), retarget(rows, taskKey("t0"), 200f, TASK_H, slots, EMPTY_H))
        // From below (t19): after t12 (112 + 56 = 168 < 200 < 224).
        assertEquals(Pos(A, 13), retarget(rows, taskKey("t19"), 200f, TASK_H, slots, EMPTY_H))
    }

    @Test
    fun aPinnedHeaderDoesNotCount() {
        // Day B x0..x9 under 20 tasks of A, scrolled 1300 px: x1..x8 laid
        // out (x_j at 56 j - 100), B's header pinned at 0..40.
        val rows = planRows(lists((0 until 20).map { "t$it" }, (0 until 10).map { "x$it" }))
        val today = rows.indexOfFirst { it.key == headerKey(B) }
        val slots = listOf(Slot(today, headerKey(B), 0, HEADER_H)) + layout(rows, scroll = 1300, viewport = 400)
        assertEquals(taskKey("x1"), slots[1].key)
        assertEquals(Pos(B, 5), retarget(rows, taskKey("x5"), 208f, TASK_H, slots, EMPTY_H))
        // Counted at 0..40, the header would send these to day A.
        assertEquals(Pos(B, 2), retarget(rows, taskKey("x5"), 20f, TASK_H, slots, EMPTY_H))
        assertEquals(Pos(B, 1), retarget(rows, taskKey("x5"), 5f, TASK_H, slots, EMPTY_H))
        // A header at the top in its place (its next row right under it) counts.
        val top = planRows(l)
        assertEquals(Pos(A, 4), retarget(top, taskKey("x"), 30f, TASK_H, layout(top, scroll = 264), EMPTY_H))
    }

    @Test
    fun aLongPressOnAPinnedHeaderFindsTheHeader() {
        val rows = planRows(lists((0 until 20).map { "t$it" }, emptyList()))
        val slots = listOf(Slot(0, headerKey(A), 0, HEADER_H), Slot(11, taskKey("t10"), -20, TASK_H), Slot(12, taskKey("t11"), 36, TASK_H))
        assertEquals(headerKey(A), slotAt(10f, slots, rows)?.key)
        assertEquals(headerKey(A), slotAt(30f, slots, rows)?.key)
        assertEquals(taskKey("t11"), slotAt(45f, slots, rows)?.key)
        assertNull(slotAt(500f, slots, rows))
    }

    @Test
    fun posAfterMoveCountsTasksUnderTheNearestHeader() {
        val rows = planRows(l)
        assertEquals(Pos(A, 2), posAfterMove(rows, 1, 3))
        assertEquals(Pos(B, 0), posAfterMove(rows, 1, 5))
        assertEquals(Pos(B, 2), posAfterMove(rows, 1, 7))
        assertEquals(Pos(A, 4), posAfterMove(rows, 6, 5))
    }

    private fun drop(dragged: String, day: String, at: DropAt) =
        Event.Pointer(PointerEvent.Drop(listOf(task(day, dragged).row), at))

    @Test
    fun dropEventsNameTheRowsTheTaskLandsNextTo() {
        val abcd = lists(listOf("a", "b", "c", "d"), emptyList())
        // Down within a day: after the row it now follows.
        assertEquals(drop("a", A, DropAt.Row(task(A, "c").row, Edge.BOTTOM)), dropEvent(abcd, "a", Pos(A, 2)))
        // To the top: before the first row.
        assertEquals(drop("d", A, DropAt.Row(task(A, "a").row, Edge.TOP)), dropEvent(abcd, "d", Pos(A, 0)))
        // Across a header.
        val ab = lists(listOf("a", "b"), listOf("x", "y"))
        assertEquals(drop("b", A, DropAt.Row(task(B, "x").row, Edge.BOTTOM)), dropEvent(ab, "b", Pos(B, 1)))
        assertEquals(drop("b", A, DropAt.Row(task(B, "x").row, Edge.TOP)), dropEvent(ab, "b", Pos(B, 0)))
        // Into an empty day: the day itself.
        assertEquals(drop("a", A, DropAt.List(ListRef.Day(B), Edge.TOP)), dropEvent(abcd, "a", Pos(B, 0)))
    }

    @Test
    fun aDropWhereTheDragStartedSendsNothing() {
        assertNull(dropEvent(l, "b", Pos(A, 1)))
        assertNull(dropEvent(l, "nope", Pos(A, 1)))
        assertNull(dropEvent(l, "b", Pos("2026-12-31", 0)))
    }

    /** The preview a drop shows is exactly what the core makes of its event. */
    @Test
    fun everyDropDoesWhatThePreviewShowed() {
        var cases = 0
        for (nA in 0..4) {
            for (nB in 0..4) {
                val l = lists((0 until nA).map { "a$it" }, (0 until nB).map { "b$it" })
                for (task in l.flatMap { it.tasks }) {
                    val id = taskId(task)!!
                    for (day in DAYS) {
                        val others = l.first { it.date == day }.tasks.count { taskId(it) != id }
                        for (index in 0..others) {
                            val target = Pos(day, index)
                            val shown = planRows(l, Preview(id, target))
                            val event = dropEvent(l, id, target)
                            val after = event?.let { coreDrop(l, it) } ?: l
                            val message = "$id → $target in ${DAYS.map { l.titles(it) }}"
                            for (d in DAYS) assertEquals(message, shown.titles(d), after.titles(d))
                            val unchanged = DAYS.all { shown.titles(it) == l.titles(it) }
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
