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
    // y 360..416. Centres: a 68, b 124, c 180, d 236, Today header 284, x 332.
    private val l = lists(listOf("a", "b", "c", "d"), listOf("x", "y"))

    private fun at(preview: Preview?, dragged: String, center: Float): Pos? {
        val rows = planRows(l, preview)
        return retarget(rows, taskKey(dragged), center, layout(rows))
    }

    @Test
    fun theSlotStepsOnceTheCentreCrossesTheNeighboursCentre() {
        assertEquals(Pos(INBOX, 0), at(null, "a", 120f))
        assertEquals(Pos(INBOX, 1), at(null, "a", 125f))
        assertEquals(Pos(INBOX, 1), at(null, "d", 123f))
        assertEquals(Pos(INBOX, 2), at(null, "d", 125f))
        assertEquals(Pos(INBOX, 3), at(null, "d", 181f))
    }

    @Test
    fun aFastMoveStepsPastSeveralRows() {
        assertEquals(Pos(INBOX, 3), at(null, "a", 240f))
        assertEquals(Pos(INBOX, 0), at(null, "d", 60f))
    }

    @Test
    fun steppingBackNeedsTheCentreToTravelARowFurther() {
        // a now previews at Inbox 1: b 40..96 (centre 68), a 96..152, c (180).
        val moved = Preview("a", Pos(INBOX, 1))
        assertEquals(Pos(INBOX, 1), at(moved, "a", 125f))
        assertEquals(Pos(INBOX, 1), at(moved, "a", 70f))
        assertEquals(Pos(INBOX, 0), at(moved, "a", 67f))
    }

    @Test
    fun crossingTheTodayHeaderMovesTheTargetIntoToday() {
        assertEquals(Pos(INBOX, 3), at(null, "d", 283f))
        assertEquals(Pos(TODAY, 0), at(null, "d", 285f))
        // Laid out in Today: header 208..248 (228), d 248..304, x 304..360 (332).
        val inToday = Preview("d", Pos(TODAY, 0))
        assertEquals(Pos(TODAY, 0), at(inToday, "d", 240f))
        assertEquals(Pos(TODAY, 1), at(inToday, "d", 333f))
        assertEquals(Pos(INBOX, 3), at(inToday, "d", 227f))
    }

    @Test
    fun crossingTheTodayHeaderUpwardsLandsAtTheInboxEnd() {
        assertEquals(Pos(TODAY, 0), at(null, "x", 285f))
        assertEquals(Pos(INBOX, 4), at(null, "x", 283f))
        assertEquals(Pos(INBOX, 3), at(null, "x", 235f))
    }

    @Test
    fun anEmptyListTakesADrop() {
        // header:INBOX 0..40, a, b 96..152, header:TODAY 152..192 (172), empty:TODAY 192..236 (214).
        val empty = lists(listOf("a", "b"), emptyList())
        val rows = planRows(empty)
        assertEquals(Pos(INBOX, 1), retarget(rows, taskKey("b"), 171f, layout(rows)))
        assertEquals(Pos(TODAY, 0), retarget(rows, taskKey("b"), 173f, layout(rows)))
        assertEquals(Pos(TODAY, 0), retarget(rows, taskKey("b"), 400f, layout(rows)))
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
        assertNull(retarget(after, taskKey("a"), 200f, layout(before)))
        assertNull(retarget(after, taskKey("a"), 200f, emptyList()))
    }

    @Test
    fun rowsOfDifferentHeightsDoNotOscillate() {
        val tall = lists(listOf("a", "tall"), emptyList())
        val before = planRows(tall)
        // a 40..96, tall 96..216 (centre 156).
        val slots = listOf(Slot(0, headerKey(INBOX), 0, 40), Slot(1, taskKey("a"), 40, 56), Slot(2, taskKey("tall"), 96, 120))
        assertEquals(Pos(INBOX, 1), retarget(before, taskKey("a"), 157f, slots))
        // tall 40..160 (centre 100), a 160..216: the same finger stays put.
        val after = planRows(tall, Preview("a", Pos(INBOX, 1)))
        val moved = listOf(Slot(0, headerKey(INBOX), 0, 40), Slot(1, taskKey("tall"), 40, 120), Slot(2, taskKey("a"), 160, 56))
        assertEquals(Pos(INBOX, 1), retarget(after, taskKey("a"), 157f, moved))
        assertEquals(Pos(INBOX, 1), retarget(after, taskKey("a"), 101f, moved))
        assertEquals(Pos(INBOX, 0), retarget(after, taskKey("a"), 99f, moved))
    }

    @Test
    fun anOffScreenSlotIsPlacedByTheVisibleRows() {
        // Inbox t0..t19, scrolled 600 px in a 400 px viewport: t10 is at the
        // top (offset 0, centre 28), t13's centre is 196, t14's 252. The
        // Inbox header is pinned over them at offset 0.
        val long = lists((0 until 20).map { "t$it" }, listOf("x"))
        val rows = planRows(long)
        val slots = listOf(Slot(0, headerKey(INBOX), 0, HEADER_H)) + layout(rows, scroll = 600, viewport = 400)
        assertTrue(slots.none { it.key == taskKey("t0") || it.key == taskKey("t19") })
        // From above (t0): after the last row whose centre is above 200.
        assertEquals(Pos(INBOX, 13), retarget(rows, taskKey("t0"), 200f, slots))
        // From below (t19): before the first row whose centre is below 200.
        assertEquals(Pos(INBOX, 14), retarget(rows, taskKey("t19"), 200f, slots))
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
