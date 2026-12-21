package com.idanreed.iwilldo.plan

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.hasTestTag
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.idanreed.iwilldo.TIMEOUT_MS
import com.idanreed.iwilldo.shared.ListId.INBOX
import com.idanreed.iwilldo.shared.ListId.TODAY
import kotlin.math.abs
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The plan list's drag gestures on a device, against the real Rust core:
 * real touch input (long press, then moves one frame apart), asserted on the
 * core's resulting order (its view model), and on the screen agreeing.
 *
 * Aiming: the finger holds a row at its centre, so the dragged row's centre
 * is the finger. The slot goes where its centre would be nearest the
 * dragged row's, so to take row R's place, drop on R's centre as laid out
 * before the drag (going down that puts it after R, going up before R);
 * that is half a row inside the window either way.
 */
@RunWith(AndroidJUnit4::class)
class PlanDragTest {
    @get:Rule val compose = createEmptyComposeRule()

    private lateinit var plan: PlanHarness

    @Before
    fun launch() {
        plan = PlanHarness(compose)
    }

    @After
    fun close() = plan.close()

    @Test
    fun longPressReordersWithinAList() {
        plan.seed(inbox = listOf("I1", "I2", "I3", "I4", "I5"), today = listOf("T1", "T2"))
        val i1 = plan.row("I1")
        val i2 = plan.row("I2")
        val aim = plan.row("I3").center.y

        plan.press("I1")
        plan.moveTo(aim)
        plan.hold(600)
        // The lifted row follows the finger; the others have made room.
        val overlay = plan.bounds("drag-overlay")
        assertEquals("overlay under the finger", aim, overlay.center.y, 2f)
        assertEquals("the slot under the overlay", aim, plan.row("I1").center.y, 2f)
        assertEquals("I2 moved up into I1's place", i1.top, plan.row("I2").top, 2f)
        assertEquals("I3 moved up into I2's place", i2.top, plan.row("I3").top, 2f)
        assertEquals("no change in the core before the drop", listOf("I1", "I2", "I3", "I4", "I5"), plan.titles(INBOX))
        plan.release()
        plan.awaitCore(inbox = listOf("I2", "I3", "I1", "I4", "I5"), today = listOf("T1", "T2"))
        assertFalse("the overlay is gone", plan.exists("drag-overlay"))
        plan.assertScreenMatchesCore()

        // And back up: the last task to the top of the list.
        plan.press("I5")
        plan.moveTo(plan.row("I2").center.y)
        plan.release()
        plan.awaitCore(inbox = listOf("I5", "I2", "I3", "I1", "I4"), today = listOf("T1", "T2"))
        plan.assertScreenMatchesCore()
    }

    @Test
    fun crossingTheTodayHeaderMovesATaskIntoToday() {
        plan.seed(inbox = listOf("I1", "I2", "I3"), today = listOf("T1", "T2", "T3"))
        plan.press("I2")
        plan.moveTo(plan.row("T1").center.y)
        plan.release()
        plan.awaitCore(inbox = listOf("I1", "I3"), today = listOf("T1", "I2", "T2", "T3"))
        plan.assertScreenMatchesCore()

        // Upwards through the header: Today's last task into the middle of the Inbox.
        plan.press("T3")
        plan.moveTo(plan.row("I3").center.y)
        plan.release()
        plan.awaitCore(inbox = listOf("I1", "T3", "I3"), today = listOf("T1", "I2", "T2"))
        plan.assertScreenMatchesCore()
    }

    /**
     * A fast finger: the first event after the long press is a jump of two
     * rows, far past touch slop. The list's own scrolling must not take the
     * gesture over (the drag consumes in the Initial pass, before it; in the
     * Main pass, as Foundation's `detectDragGesturesAfterLongPress` does, the
     * scrollable sees this event first and starts a scroll).
     */
    @Test
    fun aFastFirstMoveStillDrags() {
        // Long enough to scroll, so "the list did not scroll" means something.
        val inbox = (1..20).map { "I$it" }
        plan.seed(inbox = inbox, today = listOf("T1"))
        val aim = plan.row("I3").center.y
        val jump = aim - plan.row("I1").center.y
        assertTrue("a jump past touch slop", jump > 2 * android.view.ViewConfiguration.get(plan.context()).scaledTouchSlop)
        plan.press("I1", still = false)
        plan.moveTo(aim, step = jump)
        plan.hold(100)
        assertTrue("still dragging", plan.exists("drag-overlay"))
        assertEquals("the list did not scroll", 0f, plan.scroll().first)
        plan.release()
        plan.awaitCore(inbox = listOf("I2", "I3", "I1") + inbox.drop(3), today = listOf("T1"))
        plan.assertScreenMatchesCore()
    }

    @Test
    fun anEmptyListTakesADrop() {
        plan.seed(inbox = listOf("I1", "I2"), today = emptyList())
        plan.press("I1")
        plan.moveTo(plan.bounds("empty:Today").center.y)
        plan.release()
        plan.awaitCore(inbox = listOf("I2"), today = listOf("I1"))
        assertTrue(plan.exists("empty:Inbox").not())
        plan.assertScreenMatchesCore()
    }

    @Test
    fun autoScrollCarriesADragDownToAnOffScreenList() {
        val inbox = (1..40).map { "I$it" }
        plan.seed(inbox = inbox, today = listOf("T1", "T2", "T3"))
        assertFalse("Today starts off screen", plan.onScreen("header:Today"))
        assertEquals(0f, plan.scroll().first)

        plan.press("I1")
        val list = plan.list()
        plan.moveTo(list.height - 8f)
        holdUntil("the list reached its end") { plan.scroll().let { (v, max) -> v >= max } }
        assertTrue("Today scrolled into view", plan.onScreen("header:Today"))
        // The slot rode along to the end of Today; now take T2's place.
        plan.moveTo(plan.row("T2").center.y)
        plan.release()
        plan.awaitCore(inbox = inbox - "I1", today = listOf("T1", "I1", "T2", "T3"))
        plan.assertScreenMatchesCore()
    }

    @Test
    fun autoScrollCarriesADragUpToTheTopOfTheInbox() {
        val inbox = (1..40).map { "I$it" }
        plan.seed(inbox = inbox, today = listOf("T1", "T2", "T3"))
        compose.onNodeWithTag("plan-list").performScrollToNode(hasTestTag("task:T3"))
        compose.waitForIdle()
        assertFalse("the Inbox top is off screen", plan.onScreen("task:I1"))

        plan.press("T3")
        plan.moveTo(8f)
        holdUntil("the list reached its top") { plan.scroll().first <= 0f }
        // At the top the Inbox header sits in its place; aim right under it.
        plan.moveTo(plan.bounds("header:Inbox").bottom + plan.row("T3").height / 2)
        plan.release()
        plan.awaitCore(inbox = listOf("T3") + inbox, today = listOf("T1", "T2"))
        plan.assertScreenMatchesCore()
    }

    @Test
    fun theScheduleSheetMovesToTheEndOfTodayOrTheInbox() {
        plan.seed(inbox = listOf("I1", "I2", "I3"), today = listOf("T1"))
        compose.onNodeWithTag("task:I2").performClick()
        compose.waitUntil(TIMEOUT_MS) { plan.exists("sheet:today") }
        compose.onNodeWithTag("sheet:today").assertIsEnabled()
        compose.onNodeWithTag("sheet:inbox").assertIsEnabled()
        for (stub in listOf("tomorrow", "stash", "pick-date", "move-to-project")) {
            compose.onNodeWithTag("sheet:$stub").assertIsNotEnabled()
        }
        compose.onNodeWithTag("sheet:today").performClick()
        plan.awaitCore(inbox = listOf("I1", "I3"), today = listOf("T1", "I2"))
        compose.waitUntil(TIMEOUT_MS) { !plan.exists("schedule-sheet") }

        compose.onNodeWithTag("task:T1").performClick()
        compose.waitUntil(TIMEOUT_MS) { plan.exists("sheet:inbox") }
        compose.onNodeWithTag("sheet:inbox").performClick()
        plan.awaitCore(inbox = listOf("I1", "I3", "T1"), today = listOf("I2"))
        compose.waitUntil(TIMEOUT_MS) { !plan.exists("schedule-sheet") }
        plan.assertScreenMatchesCore()
    }

    /**
     * A drag released where it started sends nothing: had it sent even a
     * no-op `Event.Drag`, the core would have focused the dragged task.
     */
    @Test
    fun aDragReleasedAtItsOriginSendsNothing() {
        plan.seed(inbox = listOf("I1", "I2", "I3", "I4"), today = listOf("T1"))
        assertEquals("the last added task is focused", "T1", plan.focused())
        val origin = plan.row("I2").center.y
        val step = plan.row("I2").height

        plan.press("I2")
        plan.moveTo(origin + step * 1.2f)
        plan.hold(600)
        assertEquals("the preview moved I3 up", plan.row("I2").top - step, plan.row("I3").top, 2f)
        plan.moveTo(origin)
        plan.hold(600)
        plan.release()
        settle()
        assertEquals(listOf("I1", "I2", "I3", "I4"), plan.titles(INBOX))
        assertEquals("T1", plan.focused())
        assertFalse("no sheet after a long press", plan.exists("schedule-sheet"))

        // A long press released without moving: no drop, and no tap either.
        plan.press("I3")
        plan.release()
        settle()
        assertEquals(listOf("I1", "I2", "I3", "I4"), plan.titles(INBOX))
        assertEquals("T1", plan.focused())
        assertFalse("no sheet after a long press", plan.exists("schedule-sheet"))
        plan.assertScreenMatchesCore()
    }

    /** A gesture the system cancels (ACTION_CANCEL) mid-drag drops nothing. */
    @Test
    fun aCancelledGestureSendsNothing() {
        plan.seed(inbox = listOf("I1", "I2", "I3"), today = listOf("T1", "T2"))
        plan.press("I1")
        plan.moveTo(plan.row("T1").center.y)
        plan.hold(200)
        plan.cancelGesture()
        settle()
        assertEquals(listOf("I1", "I2", "I3"), plan.titles(INBOX))
        assertEquals(listOf("T1", "T2"), plan.titles(TODAY))
        assertEquals("T2", plan.focused())
        plan.assertScreenMatchesCore()
    }

    /** Holds the finger still until [done], one frame at a time. */
    private fun holdUntil(what: String, done: () -> Boolean) {
        val start = System.currentTimeMillis()
        while (!done()) {
            assertTrue("timed out waiting until $what", System.currentTimeMillis() - start < TIMEOUT_MS)
            plan.hold(PlanHarness.FRAME_MS * 4)
        }
    }

    /** Lets the drop settle and any (wrongly) sent event reach the core and come back. */
    private fun settle() {
        compose.waitUntil(TIMEOUT_MS) { !plan.exists("drag-overlay") }
        compose.mainClock.advanceTimeBy(PlanDragController.ANSWER_TIMEOUT_MILLIS + 100)
        compose.waitForIdle()
        Thread.sleep(200)
        compose.waitForIdle()
    }

    private fun assertEquals(message: String, expected: Float, actual: Float, tolerance: Float) {
        assertTrue("$message: expected $expected ± $tolerance, was $actual", abs(expected - actual) <= tolerance)
    }
}
