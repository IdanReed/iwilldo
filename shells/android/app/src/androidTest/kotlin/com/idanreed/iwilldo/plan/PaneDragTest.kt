package com.idanreed.iwilldo.plan

import android.content.pm.ActivityInfo
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.idanreed.iwilldo.FailureShots
import com.idanreed.iwilldo.MainActivity
import com.idanreed.iwilldo.TIMEOUT_MS
import com.idanreed.iwilldo.awaitCore
import com.idanreed.iwilldo.core
import com.idanreed.iwilldo.exists
import com.idanreed.iwilldo.freshDevice
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ListRef
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.PlanMode
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.Source
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.vm
import kotlin.math.abs
import kotlin.math.ceil
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Drag between panes (PLAN §5: tablets and landscape get the desktop's panes
 * with drag between them), with real touch input on the emulator in
 * landscape: a stashed task from the sources pane into a day of the plan or
 * onto a day of the month's grid, and a day's task onto the Stash entry. Each
 * is one `PointerEvent.Drop`; the core decides (the drop schedules, or
 * stashes and unschedules).
 */
@RunWith(AndroidJUnit4::class)
class PaneDragTest {
    @get:Rule val compose = createEmptyComposeRule()

    @get:Rule val failures = FailureShots()

    private lateinit var scenario: ActivityScenario<MainActivity>
    private lateinit var day: String

    @Before
    fun launch() {
        freshDevice(seed = true)
        scenario = ActivityScenario.launch(MainActivity::class.java)
        scenario.onActivity { it.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE }
        compose.waitUntil(TIMEOUT_MS) { compose.exists("sources-list") && compose.exists("plan-list") && compose.exists("entries") }
        compose.awaitCore { it.plan.days.size == 14 }
        day = vm().plan.days[0].date
        for (line in listOf("T1 @$day", "T2 @$day", "S1 +stash")) core().update(Event.Capture(line))
        core().update(Event.Nav(NavEvent.SelectSource(Source.Stash)))
        compose.awaitCore { titles(it) == listOf("T1", "T2") && stash(it) == listOf("S1") }
        compose.waitUntil(TIMEOUT_MS) { vm().toast == null }
        compose.waitForIdle()
    }

    @After
    fun close() {
        scenario.onActivity { it.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
        scenario.close()
        freshDevice()
    }

    private fun titles(vm: ViewModel = vm()) = vm.plan.days[0].list.rows.filter { it.kind == RowKind.TASK }.map { it.title }

    private fun stash(vm: ViewModel = vm()) =
        vm.sources.lists.filter { it.list is ListRef.Stash }.flatMap { it.rows }.filter { it.kind == RowKind.TASK }.map { it.title }

    private fun bounds(tag: String): Rect = compose.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().boundsInRoot

    /** The node tagged [tag] inside the container tagged [inside] (a task shows in both panes). */
    private fun node(tag: String, inside: String): SemanticsNode {
        val box = bounds(inside)
        return compose.onAllNodesWithTag(tag).fetchSemanticsNodes().first { it.boundsInRoot.overlaps(box) && it.boundsInRoot.center.x in box.left..box.right }
    }

    /** Long-presses [from] (root px) on the list tagged [list], moves to [to] (root px) a frame at a time, waits for the mark tagged [shows], releases. */
    private fun drag(list: String, from: Offset, to: Offset, shows: String = "drop-line") {
        val origin = bounds(list).topLeft
        compose.onNodeWithTag(list).performTouchInput {
            down(from - origin)
            advanceEventTime(viewConfiguration.longPressTimeoutMillis + 100)
            move()
            val steps = ceil(maxOf(abs(to.x - from.x), abs(to.y - from.y)) / 12f).toInt().coerceAtLeast(1)
            for (i in 1..steps) {
                advanceEventTime(16)
                moveTo(from - origin + (to - from) * (i.toFloat() / steps))
            }
            advanceEventTime(200)
            move()
        }
        compose.waitUntil(TIMEOUT_MS) { compose.exists(shows) }
        compose.onNodeWithTag(list).performTouchInput {
            advanceEventTime(16)
            up()
        }
    }

    @Test
    fun aStashedTaskDraggedIntoADayIsScheduledThere() {
        val s1 = node("task:S1", inside = "sources-list").boundsInRoot
        val t1 = node("task:T1", inside = "plan-list").boundsInRoot
        // The lower half of T1: after it.
        drag("sources-list", s1.center, Offset(t1.center.x, t1.center.y + t1.height / 4))
        compose.awaitCore { titles(it) == listOf("T1", "S1", "T2") }
    }

    @Test
    fun aStashedTaskDraggedOntoADayOfTheMonthIsScheduledThere() {
        core().update(Event.Nav(NavEvent.SetPlanMode(PlanMode.MONTH)))
        compose.awaitCore { it.plan.mode == PlanMode.MONTH }
        compose.waitUntil(TIMEOUT_MS) { compose.exists("month-day:$day") }
        compose.waitForIdle()
        val s1 = node("task:S1", inside = "sources-list").boundsInRoot
        drag("sources-list", s1.center, bounds("month-day:$day").center, shows = "drop-cell")
        compose.awaitCore { vm ->
            "S1" in vm.plan.days.first { it.date == day }.list.rows.map { it.title } && stash(vm).isEmpty()
        }
    }

    @Test
    fun aDaysTaskDroppedOnTheStashEntryIsStashed() {
        val t2 = node("task:T2", inside = "plan-list").boundsInRoot
        val entry = bounds("entry:Stash")
        drag("plan-list", t2.center, entry.center)
        compose.awaitCore { "T2" in stash(it) && titles(it) == listOf("T1") }
    }
}
