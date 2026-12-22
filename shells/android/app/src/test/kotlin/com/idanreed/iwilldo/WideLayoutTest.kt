package com.idanreed.iwilldo

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.screenshots.TestApp
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.PlanMode
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.AppContent
import com.idanreed.iwilldo.ui.LocalInlineDialogs
import com.idanreed.iwilldo.ui.entriesColumn
import com.idanreed.iwilldo.ui.planWidth
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The wide layout (tablets and landscape, PLAN §5: the desktop's panes) on a
 * 1024 × 640 dp tablet: where the panes and the + button go for the core's
 * `LayoutVm` and the open detail.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w1024dp-h640dp-land-mdpi", application = TestApp::class)
class WideLayoutTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val sent = mutableListOf<Event>()

    private val shown = mutableStateOf<Pair<String, ViewModel>?>(null)

    private fun show(name: String, edit: (ViewModel) -> ViewModel = { it }): ViewModel {
        val vm = edit(FixtureJson.load<ViewModel>(name))
        // The activity takes its content once; another fixture replaces the shown one.
        val first = shown.value == null
        shown.value = name to vm
        if (first) {
            compose.setContent {
                CompositionLocalProvider(LocalInlineDialogs provides true) {
                    shown.value?.let { (name, vm) -> key(name) { AppContent(vm, { sent += it }) } }
                }
            }
        }
        compose.waitForIdle()
        return vm
    }

    private fun bounds(tag: String) = compose.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().boundsInRoot

    /** A node tagged [tag] is on screen (a closed drawer's content is composed off its left edge). */
    private fun exists(tag: String) =
        compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().any { it.layoutInfo.isPlaced && it.boundsInRoot.right > 1f }

    /** The + is in the top bar, above every pane: it covers neither the plan's rows nor the detail's buttons (T5 D7). */
    @Test
    fun theAddButtonIsInTheTopBar() {
        show("app__detail_task")
        val add = bounds("add")
        for (pane in listOf("plan-list", "sources-list", "detail")) {
            assertTrue("+ $add is above $pane", add.bottom <= bounds(pane).top)
        }
        compose.onNodeWithTag("add", useUnmergedTree = true).performClick()
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.QUICKADD)), sent)
    }

    /** With the detail open below 1200 dp the entries go behind the menu button: three panes, not four (T5 D8). */
    @Test
    fun theDetailFoldsTheEntriesIntoTheDrawer() {
        show("app__detail_task")
        assertFalse(exists("entries"))
        assertTrue(exists("open-sources"))
        for (pane in listOf("sources-list", "plan-list", "detail")) assertTrue("$pane: ${bounds(pane)}", bounds(pane).width >= 280f)
    }

    @Test
    fun withoutTheDetailTheEntriesKeepTheirColumn() {
        show("app__loaded")
        assertTrue(exists("entries"))
        assertFalse(exists("open-sources"))
    }

    @Test
    fun theEntriesColumnsWidths() {
        val loaded = FixtureJson.load<ViewModel>("app__loaded")
        val detail = FixtureJson.load<ViewModel>("app__detail_task")
        assertFalse(entriesColumn(loaded, 899.dp))
        assertTrue(entriesColumn(loaded, 900.dp))
        assertFalse(entriesColumn(detail, 1199.dp))
        assertTrue(entriesColumn(detail, 1200.dp))
    }

    /** Zen (the core's `sources_visible = false`) leaves the plan alone; the menu brings the sources back (T5 D18). */
    @Test
    fun zenHidesTheSources() {
        val vm = show("app__zen")
        assertFalse(vm.layout.sourcesVisible)
        assertFalse(exists("entries"))
        assertFalse(exists("sources-list"))
        assertFalse(exists("open-sources"))
        assertTrue(exists("plan-list"))
        compose.onNodeWithTag("menu").performClick()
        compose.onNodeWithTag("menu:sources").assertTextEquals("Show the sources").performClick()
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.TOGGLESOURCES)), sent)
    }

    @Test
    fun theMenuHidesTheSources() {
        show("app__loaded")
        assertTrue(exists("sources-list"))
        compose.onNodeWithTag("menu").performClick()
        compose.onNodeWithTag("menu:sources").assertTextEquals("Hide the sources").performClick()
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.TOGGLESOURCES)), sent)
    }

    // ── The split (docs/layout.md "The split") ──

    /** The plan has the core's share of the width, on the right of the sources. */
    @Test
    fun thePlanHasTheCoresShareOnTheRight() {
        for (name in listOf("app__plan_today", "app__plan_week")) {
            val vm = show(name)
            assertEquals(name, 1024f * vm.layout.planShare.toInt() / 100, bounds("plan-list").width, 6f)
            assertTrue(bounds("sources-list").right < bounds("plan-list").left)
        }
    }

    @Test
    fun aWideShareLeavesTheListsTheirLeastWidth() {
        assertEquals(400.dp, planWidth(1000.dp, 400.dp, left = 460.dp))
        assertEquals(300.dp, planWidth(1000.dp, 150.dp, left = 460.dp))
        assertEquals(524.dp, planWidth(1000.dp, 850.dp, left = 460.dp))
    }

    @Test
    fun theDividerSetsTheShareAndADoubleTapResetsIt() {
        val vm = show("app__plan_week")
        val before = bounds("plan-list").width
        compose.onNodeWithTag("split-divider").performTouchInput {
            down(center)
            repeat(4) { moveBy(Offset(-26f, 0f)) }
        }
        compose.waitForIdle()
        assertTrue("wider while it is dragged", bounds("plan-list").width > before + 50f)
        assertEquals(emptyList<Event>(), sent)
        compose.onNodeWithTag("split-divider").performTouchInput { up() }
        compose.waitForIdle()
        val share = ((sent.single() as Event.Nav).value as NavEvent.SetPlanShare).percent.toInt()
        assertTrue("$share", share in vm.layout.planShare.toInt() + 5..vm.layout.planShare.toInt() + 11)
        sent.clear()
        compose.onNodeWithTag("split-divider").performTouchInput { doubleClick() }
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.RESETSPLIT)), sent)
    }

    // ── The stash beside the selected source ──

    @Test
    fun theStashOpensInTheLeftSide() {
        val vm = show("app__stash_column")
        val row = vm.sources.stash!!.rows.last { it.kind == RowKind.TASK }
        assertTrue(bounds("stash-list").right <= bounds("plan-list").left)
        assertTrue(bounds("task:${row.title}").left >= bounds("stash-list").left - 1f)
        compose.onNodeWithTag("stash-close", useUnmergedTree = true).performClick()
        compose.onNodeWithTag("menu").performClick()
        compose.onNodeWithTag("menu:stash").assertTextEquals("Close the stash").performClick()
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.TOGGLESTASH), Event.Command(CommandId.TOGGLESTASH)), sent)
    }

    @Test
    fun theMenuOpensTheStash() {
        show("app__plan_week")
        assertFalse(exists("stash-list"))
        compose.onNodeWithTag("menu").performClick()
        compose.onNodeWithTag("menu:stash").assertTextEquals("Open the stash").performClick()
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.TOGGLESTASH)), sent)
    }

    /** Planning a stashed task: dropped on a day of the plan. */
    @Test
    fun aStashedTaskIsDroppedOnADay() {
        val vm = show("app__project_stash")
        val row = vm.sources.stash!!.rows.first { it.kind == RowKind.TASK }
        val day = vm.plan.days.first { it.list.acceptsDrops }
        drag("task:${row.title}", bounds("header:${day.date}").center)
        val drop = (sent.single() as Event.Pointer).value as PointerEvent.Drop
        assertEquals(listOf(row.row), drop.rows)
        assertEquals(day.list.list, (drop.at as DropAt.List).list)
    }

    // ── 2 weeks: a column per week ──

    @Test
    fun twoWeeksAreTwoColumns() {
        val vm = show("app__plan_two_weeks")
        val (first, second) = vm.plan.days.chunked(7).map { it.first() }
        assertEquals(bounds("header:${first.date}").top, bounds("header:${second.date}").top, 1f)
        assertTrue(bounds("plan-list").right <= bounds("plan-list-2").left)
        val row = vm.plan.days.first { it.isToday }.list.rows.first { it.kind == RowKind.TASK }
        drag("task:${row.title}", bounds("header:${second.date}").center)
        val drop = (sent.single() as Event.Pointer).value as PointerEvent.Drop
        assertEquals(listOf(row.row), drop.rows)
        assertEquals(second.list.list, (drop.at as DropAt.List).list)
    }

    // ── Month: a calendar with titles ──

    @Test
    fun theCalendarOpensTasksAndWeeks() {
        val vm = show("app__plan_month")
        assertFalse(exists("plan-list"))
        for (day in vm.plan.days) assertTrue(day.date, exists("month-day:${day.date}"))
        val day = vm.plan.days.first { d -> d.list.rows.any { it.kind == RowKind.TASK } }
        val row = day.list.rows.first { it.kind == RowKind.TASK }
        compose.onNodeWithTag("month-task:${row.title}", useUnmergedTree = true).performClick()
        assertEquals(listOf(Event.Pointer(PointerEvent.Activate(row.row))), sent)
        sent.clear()
        compose.onNodeWithTag("month-day:${day.date}", useUnmergedTree = true).performTouchInput { click(Offset(8f, 8f)) }
        assertEquals(listOf(Event.Nav(NavEvent.SetPlanMode(PlanMode.WEEK)), Event.Nav(NavEvent.ShowWeek(day.date))), sent)
    }

    @Test
    fun aTitleIsDraggedToAnotherDay() {
        val vm = show("app__plan_month")
        val row = vm.plan.days.first { it.isToday }.list.rows.first { it.kind == RowKind.TASK }
        val to = vm.plan.days.last()
        drag("month-task:${row.title}", bounds("month-day:${to.date}").center)
        assertEquals(listOf(Event.Pointer(PointerEvent.Drop(listOf(row.row), DropAt.List(to.list.list, Edge.BOTTOM)))), sent)
    }

    /** Planning from the left: a source's task dropped on a day of the month. */
    @Test
    fun aSourcesTaskIsDroppedOnADayOfTheMonth() {
        val vm = show("app__plan_month")
        val row = vm.sources.lists.first().rows.first { it.kind == RowKind.TASK && it.draggable }
        val to = vm.plan.days.first { it.isToday }
        drag("task:${row.title}", bounds("month-day:${to.date}").center)
        assertEquals(listOf(Event.Pointer(PointerEvent.Drop(listOf(row.row), DropAt.List(to.list.list, Edge.BOTTOM)))), sent)
    }

    /** A long press on the node tagged [tag], moved to [to] (in the root) and let go. */
    private fun drag(tag: String, to: Offset) {
        val from = bounds(tag)
        compose.onNodeWithTag(tag, useUnmergedTree = true).performTouchInput {
            down(center)
            advanceEventTime(1000)
            moveTo((to - from.topLeft + center) / 2f)
            moveTo(to - from.topLeft)
            up()
        }
        compose.waitForIdle()
    }
}
