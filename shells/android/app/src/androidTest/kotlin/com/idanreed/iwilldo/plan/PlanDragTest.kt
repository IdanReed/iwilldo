package com.idanreed.iwilldo.plan

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToKey
import androidx.compose.ui.test.performScrollToNode
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.idanreed.iwilldo.TIMEOUT_MS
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
 * core's resulting order (its view model), and on the screen agreeing. Each
 * drop is one `PointerEvent.Drop` naming the dragged row and the row it
 * lands next to; the core decides what it means.
 *
 * Days A and B are the plan's first two days (this week's Monday and
 * Tuesday), at the top of the list; a test that needs room below uses the
 * last two (next week's Saturday and Sunday).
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
    private lateinit var a: String
    private lateinit var b: String

    @Before
    fun launch() {
        plan = PlanHarness(compose)
        a = plan.day(0)
        b = plan.day(1)
    }

    @After fun close() = plan.close()

    @Test
    fun longPressReordersWithinADay() {
        plan.seed(a to listOf("I1", "I2", "I3", "I4", "I5"), b to listOf("T1", "T2"))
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
        assertEquals("no change in the core before the drop", listOf("I1", "I2", "I3", "I4", "I5"), plan.titles(a))
        plan.release()
        plan.awaitCore(a to listOf("I2", "I3", "I1", "I4", "I5"), b to listOf("T1", "T2"))
        assertFalse("the overlay is gone", plan.exists("drag-overlay"))
        plan.assertScreenMatchesCore()

        // And back up: the last task to the top of the day.
        plan.press("I5")
        plan.moveTo(plan.row("I2").center.y)
        plan.release()
        plan.awaitCore(a to listOf("I5", "I2", "I3", "I1", "I4"), b to listOf("T1", "T2"))
        plan.assertScreenMatchesCore()
    }

    @Test
    fun crossingADayHeaderMovesATaskIntoThatDay() {
        plan.seed(a to listOf("I1", "I2", "I3"), b to listOf("T1", "T2", "T3"))
        plan.press("I2")
        plan.moveTo(plan.row("T1").center.y)
        plan.release()
        plan.awaitCore(a to listOf("I1", "I3"), b to listOf("T1", "I2", "T2", "T3"))
        plan.assertScreenMatchesCore()

        // Upwards through the header: B's last task into the middle of A.
        plan.press("T3")
        plan.moveTo(plan.row("I3").center.y)
        plan.release()
        plan.awaitCore(a to listOf("I1", "T3", "I3"), b to listOf("T1", "I2", "T2"))
        plan.assertScreenMatchesCore()
    }

    /**
     * A fast finger: the first event after the long press is a jump of two
     * rows, far past touch slop. The list's own scrolling must not take the
     * gesture over (the drag consumes in the Initial pass, before it; in the
     * Main pass, as Foundation's `detectDragGesturesAfterLongPress` does, the
     * scrollable sees this event first and scrolls).
     *
     * The list starts scrolled into the plan, so the jump (downwards) is one
     * it could scroll by: at the top it couldn't, and the test would prove
     * nothing. Day 12's first task sits below day 11's header and empty row,
     * clear of the auto-scroll zones.
     */
    @Test
    fun aFastFirstMoveStillDrags() {
        val a = plan.day(12)
        val tasks = (1..20).map { "I$it" }
        plan.seed(a to tasks)
        compose.onNodeWithTag("plan-list").performScrollToKey(headerKey(plan.day(11)))
        compose.waitForIdle()
        val scrolled = plan.scroll().first
        assertTrue("the list can scroll back up", scrolled > 0f)
        val aim = plan.row("I3").center.y
        val jump = aim - plan.row("I1").center.y
        assertTrue("a jump past touch slop", jump > 2 * android.view.ViewConfiguration.get(plan.context()).scaledTouchSlop)
        plan.press("I1", still = false)
        plan.moveTo(aim, step = jump)
        plan.hold(100)
        assertTrue("still dragging", plan.exists("drag-overlay"))
        assertEquals("the list did not scroll", scrolled, plan.scroll().first)
        plan.release()
        plan.awaitCore(a to listOf("I2", "I3", "I1") + tasks.drop(3))
        plan.assertScreenMatchesCore()
    }

    @Test
    fun anEmptyDayTakesADrop() {
        plan.seed(a to listOf("I1", "I2"), b to emptyList())
        plan.press("I1")
        plan.moveTo(plan.bounds("empty:$b").center.y)
        plan.release()
        plan.awaitCore(a to listOf("I2"), b to listOf("I1"))
        assertTrue(plan.exists("empty:$a").not())
        plan.assertScreenMatchesCore()
    }

    @Test
    fun autoScrollCarriesADragDownToAnOffScreenDay() {
        // The plan's last two days, so the list ends right under them.
        val a = plan.day(12)
        val b = plan.day(13)
        val tasks = (1..40).map { "I$it" }
        plan.seed(a to tasks, b to listOf("T1", "T2", "T3"))
        compose.onNodeWithTag("plan-list").performScrollToKey(headerKey(a))
        compose.waitForIdle()
        assertTrue("A's first task is in view", plan.onScreen("task:I1"))
        assertFalse("B starts off screen", plan.onScreen(headerKey(b)))

        plan.press("I1")
        val list = plan.list()
        plan.moveTo(list.height - 8f)
        holdUntil("the list reached its end") { plan.scroll().let { (v, max) -> v >= max } }
        assertTrue("B scrolled into view", plan.onScreen(headerKey(b)))
        // The slot rode along to the end of B; now take T2's place.
        plan.moveTo(plan.row("T2").center.y)
        plan.release()
        plan.awaitCore(a to tasks - "I1", b to listOf("T1", "I1", "T2", "T3"))
        plan.assertScreenMatchesCore()
    }

    @Test
    fun autoScrollCarriesADragUpToTheTopOfTheFirstDay() {
        val tasks = (1..40).map { "I$it" }
        plan.seed(a to tasks, b to listOf("T1", "T2", "T3"))
        compose.onNodeWithTag("plan-list").performScrollToNode(hasTestTag("task:T3"))
        compose.waitForIdle()
        assertFalse("A's top is off screen", plan.onScreen("task:I1"))
        // T3 is at the bottom edge, under the last capture's toast until it goes.
        plan.awaitNoToast()

        plan.press("T3")
        plan.moveTo(8f)
        holdUntil("the list reached its top") { plan.scroll().first <= 0f }
        // At the top A's header sits in its place; aim right under it.
        plan.moveTo(plan.bounds(headerKey(a)).bottom + plan.row("T3").height / 2)
        plan.release()
        plan.awaitCore(a to listOf("T3") + tasks, b to listOf("T1", "T2"))
        plan.assertScreenMatchesCore()
    }

    /**
     * A tap (on the row's schedule button: a tap on the row's body opens the
     * detail) opens the core's schedule sheet; its choices (and which are
     * enabled) are the core's, and a choice is one `DialogEvent.Choose`.
     */
    @Test
    fun theSchedulingSheetIsTheCores() {
        plan.seed(a to listOf("I1", "I2", "I3"), b to listOf("T1"))
        val nextMonday = plan.day(7)
        compose.onNodeWithTag("schedule:I2", useUnmergedTree = true).performClick()
        compose.waitUntil(TIMEOUT_MS) { plan.exists("dialog:choose") }
        // Captured tasks live in the Inbox: the core offers no move there.
        compose.onNodeWithTag("choice:Inbox").performScrollTo().assertIsNotEnabled()
        compose.onNodeWithTag("choice:Stash").performScrollTo().assertIsEnabled()
        // Next week's Monday ("Tomorrow" when today is a Sunday).
        val choice = if (plan.exists("choice:Next Monday")) "choice:Next Monday" else "choice:Tomorrow"
        compose.onNodeWithTag(choice).performScrollTo().performClick()
        plan.awaitCore(a to listOf("I1", "I3"), b to listOf("T1"), nextMonday to listOf("I2"))
        compose.waitUntil(TIMEOUT_MS) { !plan.exists("dialog:choose") }

        // Into the stash: the core unschedules a day's task it stashes.
        compose.onNodeWithTag("schedule:T1", useUnmergedTree = true).performClick()
        compose.waitUntil(TIMEOUT_MS) { plan.exists("choice:Stash") }
        compose.onNodeWithTag("choice:Stash").performScrollTo().performClick()
        plan.awaitCore(a to listOf("I1", "I3"), b to emptyList(), nextMonday to listOf("I2"))
        compose.waitUntil(TIMEOUT_MS) { !plan.exists("dialog:choose") }
        plan.assertScreenMatchesCore()
    }

    /**
     * A drag released where it started sends nothing (the core would treat a
     * drop at the origin as a no-op, so the proof is the shell's own count of
     * events it sent).
     */
    @Test
    fun aDragReleasedAtItsOriginSendsNothing() {
        plan.seed(a to listOf("I1", "I2", "I3", "I4"), b to listOf("T1"))
        settle()
        val sent = plan.sent()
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
        assertEquals(listOf("I1", "I2", "I3", "I4"), plan.titles(a))
        assertEquals("nothing was sent", sent, plan.sent())
        assertFalse("no sheet after a long press", plan.exists("dialog:choose"))

        // A long press released without moving: no drop, and no tap either.
        plan.press("I3")
        plan.release()
        settle()
        assertEquals(listOf("I1", "I2", "I3", "I4"), plan.titles(a))
        assertEquals("nothing was sent", sent, plan.sent())
        assertFalse("no sheet after a long press", plan.exists("dialog:choose"))
        assertFalse("no detail after a long press", plan.exists("detail"))
        plan.assertScreenMatchesCore()
    }

    /** A gesture the system cancels (ACTION_CANCEL) mid-drag drops nothing. */
    @Test
    fun aCancelledGestureSendsNothing() {
        plan.seed(a to listOf("I1", "I2", "I3"), b to listOf("T1", "T2"))
        settle()
        val sent = plan.sent()
        plan.press("I1")
        plan.moveTo(plan.row("T1").center.y)
        plan.hold(200)
        plan.cancelGesture()
        settle()
        assertEquals(listOf("I1", "I2", "I3"), plan.titles(a))
        assertEquals(listOf("T1", "T2"), plan.titles(b))
        assertEquals("nothing was sent", sent, plan.sent())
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
