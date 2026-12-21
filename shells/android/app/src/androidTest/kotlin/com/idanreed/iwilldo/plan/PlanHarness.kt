package com.idanreed.iwilldo.plan

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import com.idanreed.iwilldo.TIMEOUT_MS
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.freshDevice
import com.idanreed.iwilldo.seedSpace
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.ViewModel
import kotlin.math.abs
import kotlin.math.ceil
import org.junit.Assert.assertEquals

/**
 * Drives [PlanActivity] against the real Rust core on a replica with one
 * local space: seeds tasks through the core (quick capture onto the plan's
 * days, by date), performs real touch gestures (Compose touch injection:
 * MotionEvents into the activity's root view, long-press timing included,
 * with the test clock advanced between events so frame-driven auto-scroll
 * runs), and reads results from the core's view model.
 *
 * The plan is the two weeks from this week's Monday, whatever the date; the
 * tests use [day] indices, not dates.
 */
class PlanHarness(private val compose: ComposeTestRule) : AutoCloseable {
    private val scenario: ActivityScenario<PlanActivity>
    private lateinit var core: Core

    init {
        freshDevice()
        seedSpace()
        scenario = ActivityScenario.launch(PlanActivity::class.java)
        scenario.onActivity { core = ViewModelProvider(it)[Core::class.java] }
        compose.waitUntil(TIMEOUT_MS) { vm().plan.days.size == 14 }
    }

    override fun close() {
        scenario.close()
        freshDevice()
    }

    fun context(): android.content.Context = com.idanreed.iwilldo.context()

    /** The core's current view model (read on the main thread). */
    fun vm(): ViewModel = compose.runOnUiThread { core.view }

    /** The date of the plan's [index]th day (0 = this week's Monday). */
    fun day(index: Int): String = vm().plan.days[index].date

    /** The core's order of [day]'s tasks (todo). */
    fun titles(day: String): List<String> =
        vm().plan.days.first { it.date == day }.list.rows.filter { it.kind == RowKind.TASK }.map { it.title }

    /** How many events the core has been sent so far. */
    fun sent(): Int = core.sent.get()

    /** Adds the tasks through the core (quick capture onto each day), in order, and waits for them. */
    fun seed(vararg days: Pair<String, List<String>>) {
        for ((day, titles) in days) {
            for (t in titles) core.update(Event.Capture("$t @$day"))
        }
        awaitCore(*days)
    }

    /** Waits until the core's days are exactly these. */
    fun awaitCore(vararg days: Pair<String, List<String>>) {
        try {
            compose.waitUntil(TIMEOUT_MS) { days.all { (day, want) -> titles(day) == want } }
        } catch (e: Throwable) {
            for ((day, want) in days) assertEquals("$day (core)", want, titles(day))
            throw e
        }
        compose.waitForIdle()
    }

    /** Waits until the core's toast has gone (it covers the bottom of the list meanwhile). */
    fun awaitNoToast() {
        compose.waitUntil(TIMEOUT_MS) { !exists("toast") }
    }

    /** Asserts the rows on screen are in the core's order (top to bottom, tasks only). */
    fun assertScreenMatchesCore() {
        val shown =
            compose
                .onAllNodes(tagPrefix("task:"))
                .fetchSemanticsNodes()
                .sortedBy { it.boundsInRoot.top }
                .map { it.config[SemanticsProperties.TestTag].removePrefix("task:") }
        val core = vm().plan.days.flatMap { d -> d.list.rows.filter { it.kind == RowKind.TASK }.map { it.title } }
        // Only some rows are composed (it's lazy): they must be a run of the core's order.
        val start = core.indexOf(shown.firstOrNull() ?: return)
        assertEquals("rows on screen", core.subList(start, start + shown.size), shown)
    }

    // ── geometry (px, relative to the plan list) ──

    fun list(): Rect = compose.onNodeWithTag("plan-list").fetchSemanticsNode().boundsInRoot

    /** The bounds of the node tagged [tag], relative to the plan list. */
    fun bounds(tag: String): Rect {
        val r = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot
        return r.translate(-list().left, -list().top)
    }

    fun row(title: String): Rect = bounds("task:$title")

    fun exists(tag: String): Boolean = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

    /**
     * Whether a node tagged [tag] is placed and overlaps the plan list. (A
     * lazy list composes some rows it doesn't show: the next sticky header,
     * prefetched rows.)
     */
    fun onScreen(tag: String): Boolean {
        val list = list()
        return compose.onAllNodesWithTag(tag).fetchSemanticsNodes().any {
            it.layoutInfo.isPlaced && it.boundsInRoot.overlaps(list) && it.boundsInRoot.height > 0f
        }
    }

    /** The list's vertical scroll position and its maximum. */
    fun scroll(): Pair<Float, Float> {
        val range = compose.onNodeWithTag("plan-list").fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange]
        return range.value() to range.maxValue()
    }

    // ── gestures ──

    /**
     * Puts a finger on [title]'s row (at its centre, so the dragged row's
     * centre is the finger) and holds it past the long-press timeout. The
     * gesture continues across [moveTo], [hold] and [release] calls.
     *
     * The long press fires on the clock, not on an event. With [still] a
     * still finger also reports a move after it, as a real one does; without
     * it the next event the drag sees is whatever the test sends next.
     */
    fun press(title: String, still: Boolean = true) {
        val r = row(title)
        compose.onNodeWithTag("plan-list").performTouchInput {
            down(Offset(width * 0.5f, r.center.y))
            if (still) {
                advanceEventTime(viewConfiguration.longPressTimeoutMillis + LONG_PRESS_MARGIN_MS)
                move()
            }
        }
        compose.waitUntil(TIMEOUT_MS) { exists("drag-overlay") }
    }

    /** Moves the finger to [y] in steps of at most [step] px, one frame apart. */
    fun moveTo(y: Float, step: Float = STEP_PX) {
        compose.onNodeWithTag("plan-list").performTouchInput {
            val from = currentPosition() ?: error("no finger down")
            val steps = ceil(abs(y - from.y) / step).toInt().coerceAtLeast(1)
            for (i in 1..steps) {
                advanceEventTime(FRAME_MS)
                moveTo(Offset(from.x, from.y + (y - from.y) * i / steps))
            }
        }
    }

    /** Keeps the finger still for [millis] (move events one frame apart). */
    fun hold(millis: Long) {
        compose.onNodeWithTag("plan-list").performTouchInput {
            repeat((millis / FRAME_MS).toInt()) { move(FRAME_MS) }
        }
    }

    fun release() {
        compose.onNodeWithTag("plan-list").performTouchInput {
            advanceEventTime(FRAME_MS)
            up()
        }
    }

    /** The system cancels the gesture (ACTION_CANCEL), e.g. a notification shade pulled. */
    fun cancelGesture() {
        compose.onNodeWithTag("plan-list").performTouchInput {
            advanceEventTime(FRAME_MS)
            cancel()
        }
    }

    /** The finger's current y, relative to the plan list. */
    fun fingerY(): Float {
        var y = 0f
        compose.onNodeWithTag("plan-list").performTouchInput { y = currentPosition()!!.y }
        return y
    }

    companion object {
        const val FRAME_MS = 16L
        const val STEP_PX = 12f
        const val LONG_PRESS_MARGIN_MS = 100L

        fun tagPrefix(prefix: String) =
            SemanticsMatcher("test tag starts with $prefix") {
                it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith(prefix) == true
            }
    }
}
