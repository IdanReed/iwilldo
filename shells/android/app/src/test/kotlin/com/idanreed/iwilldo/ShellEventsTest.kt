package com.idanreed.iwilldo

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToKey
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import com.idanreed.iwilldo.screenshots.TestApp
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.DialogEvent
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.EditEvent
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.MobileTab
import com.idanreed.iwilldo.shared.Modifiers
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.OverlayVm
import com.idanreed.iwilldo.shared.PlanMode
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.ProjectForm
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RuleEnd
import com.idanreed.iwilldo.shared.RuleFreq
import com.idanreed.iwilldo.shared.RuleSpec
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.ThemeChoice
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.AppContent
import com.idanreed.iwilldo.ui.LocalInlineDialogs
import com.idanreed.iwilldo.ui.canGoBack
import com.idanreed.iwilldo.ui.RuleField
import com.idanreed.iwilldo.ui.detailButtons
import com.idanreed.iwilldo.ui.inlineCommands
import com.idanreed.iwilldo.ui.ruleErrorField
import com.idanreed.iwilldo.ui.splitBulkActions
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The shell's half of every matrix row (PLAN §5, Android column): each
 * gesture on a rendered fixture sends the one event the core expects
 * (docs/core.md "Pointer gestures", "Mobile", "Dialogs"). The core's half
 * (what the event does) is the core's tests; the device half (the real
 * core, real gestures) is the instrumented suite.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w360dp-h780dp-xhdpi", application = TestApp::class)
class ShellEventsTest {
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

    private fun tap(tag: String) {
        compose.onNodeWithTag(tag, useUnmergedTree = true).performClick()
        compose.waitForIdle()
    }

    /** A tap on a node inside a scrolling column (scrolled into view first). */
    private fun tapIn(tag: String) {
        compose.onNodeWithTag(tag, useUnmergedTree = true).performScrollTo().performClick()
        compose.waitForIdle()
    }

    private fun bounds(tag: String) = compose.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().boundsInRoot

    private fun exists(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    private fun takeSent(): List<Event> = sent.toList().also { sent.clear() }

    private fun command(id: CommandId) = Event.Command(id)

    // ── Plan: rows, drag sheet, weeks, mode, tabs, quick add ──

    @Test
    fun planRowsReportTapsChecksSchedulesAndSwipes() {
        val vm = show("mobile__plan")
        val row = vm.plan.days.flatMap { it.list.rows }.first { it.kind == RowKind.TASK }
        tap("task:${row.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.Activate(row.row))), takeSent())
        tap("check:${row.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.ToggleDone(row.row))), takeSent())
        tap("schedule:${row.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.Swipe(row.row))), takeSent())
        compose.onNodeWithTag("task:${row.title}").performTouchInput { swipeLeft() }
        compose.waitForIdle()
        assertEquals(listOf(Event.Pointer(PointerEvent.Swipe(row.row))), takeSent())
        compose.onNodeWithTag("task:${row.title}").performTouchInput { swipeRight() }
        compose.waitForIdle()
        assertEquals(listOf(Event.Pointer(PointerEvent.Swipe(row.row))), takeSent())
    }

    @Test
    fun theWeekTheModesTheTabsAndQuickAdd() {
        show("mobile__plan")
        tap("prev-week")
        tap("next-week")
        tap("this-week")
        for (mode in listOf("today", "week", "two_weeks", "month")) tap("plan-mode:$mode")
        tap("tab:sources")
        tap("add")
        assertEquals(
            listOf(
                command(CommandId.PREVWEEK),
                command(CommandId.NEXTWEEK),
                command(CommandId.THISWEEK),
                Event.Nav(NavEvent.SetPlanMode(PlanMode.TODAY)),
                Event.Nav(NavEvent.SetPlanMode(PlanMode.WEEK)),
                Event.Nav(NavEvent.SetPlanMode(PlanMode.TWOWEEKS)),
                Event.Nav(NavEvent.SetPlanMode(PlanMode.MONTH)),
                Event.Nav(NavEvent.SetMobileTab(MobileTab.SOURCES)),
                command(CommandId.QUICKADD),
            ),
            takeSent(),
        )
    }

    @Test
    fun anEmptyDayAddsATaskThere() {
        val vm = show("mobile__plan")
        val day = vm.plan.days.first { d -> d.list.rows.any { it.kind == RowKind.PLACEHOLDER } }
        compose.onNodeWithTag("plan-list").performScrollToKey("empty:${day.date}")
        compose.waitForIdle()
        tap("empty:${day.date}")
        val placeholder = day.list.rows.first { it.kind == RowKind.PLACEHOLDER }.row
        assertEquals(listOf(Event.Pointer(PointerEvent.Activate(placeholder))), takeSent())
    }

    // ── Sources ──

    @Test
    fun sourcesPickASourceFoldAFolderAndOpenTheNodesMenu() {
        val vm = show("mobile__sources")
        val home = vm.sources.entries.first { it.title == "Home" }
        tap("entry:Home")
        assertEquals(listOf(Event.Pointer(PointerEvent.Click(home.row, Modifiers(range = false, toggle = false)))), takeSent())
        // Back to the sources (the list's back arrow).
        tap("open-sources")
        val areas = vm.sources.entries.first { it.title == "Areas" }
        tap("entry:Areas")
        assertEquals(listOf(Event.Pointer(PointerEvent.Activate(areas.row))), takeSent())
        // A folder folds in place: the sources stay.
        tap("entry-menu:Home")
        assertEquals(
            listOf(Event.Pointer(PointerEvent.Click(home.row, Modifiers(range = false, toggle = false))), command(CommandId.ACTIONMENU)),
            takeSent(),
        )
    }

    /** A section's done tasks fold and unfold from the same "Done · n" row (T5 D6). */
    @Test
    fun aSectionsDoneTasksFoldAndUnfold() {
        val vm = show("app__project") { it.copy(layout = it.layout.copy(mobileTab = MobileTab.SOURCES)) }
        tap("entry:Home")
        takeSent()
        val week = vm.sources.lists.first { it.done.isNotEmpty() }
        val id = (week.list as com.idanreed.iwilldo.shared.ListRef.Section).id
        val key = com.idanreed.iwilldo.plan.listKey(week.list)
        compose.onNodeWithTag("sources-list").performScrollToKey("fold:$key")
        compose.onNodeWithTag("fold:$key", useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("check:${week.done.first().title}", useUnmergedTree = true).assertExists()
        tap("fold:$key")
        assertEquals(listOf(Event.Pointer(PointerEvent.ToggleExpanded(id))), takeSent())
    }

    @Test
    fun aFoldedSectionUnfolds() {
        val vm =
            show("app__project") { v ->
                v.copy(
                    layout = v.layout.copy(mobileTab = MobileTab.SOURCES),
                    sources = v.sources.copy(lists = v.sources.lists.map { if (it.done.isNotEmpty()) it.copy(doneFolded = true) else it }),
                )
            }
        tap("entry:Home")
        takeSent()
        val week = vm.sources.lists.first { it.done.isNotEmpty() }
        val key = com.idanreed.iwilldo.plan.listKey(week.list)
        compose.onNodeWithTag("sources-list").performScrollToKey("fold:$key")
        assertTrue(compose.onAllNodesWithTag("check:${week.done.first().title}", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
        tap("fold:$key")
        assertEquals(listOf(Event.Pointer(PointerEvent.ToggleExpanded((week.list as com.idanreed.iwilldo.shared.ListRef.Section).id))), takeSent())
    }

    /**
     * The Sources tab opens on the sources (T5 D2): a tap selects one and shows
     * its lists; the back arrow, system back and the tab go back to the sources
     * without an event (the core has nothing to unwind).
     */
    @Test
    fun theSourcesTabOpensOnTheSources() {
        val vm = show("mobile__sources")
        compose.onNodeWithTag("sources-home", useUnmergedTree = true).assertIsDisplayed()
        for (entry in vm.sources.entries) compose.onNodeWithTag("entry:${entry.title}", useUnmergedTree = true).assertExists()
        assertTrue(compose.onAllNodesWithTag("sources-list", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
        val inbox = vm.sources.entries.first { it.title == "Inbox" }
        tap("entry:Inbox")
        assertEquals(listOf(Event.Pointer(PointerEvent.Click(inbox.row, Modifiers(range = false, toggle = false)))), takeSent())
        compose.onNodeWithTag("sources-list", useUnmergedTree = true).assertIsDisplayed()
        tap("open-sources")
        compose.onNodeWithTag("sources-home", useUnmergedTree = true).assertIsDisplayed()
        // System back from a source's lists.
        tap("entry:Inbox")
        takeSent()
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        compose.onNodeWithTag("sources-home", useUnmergedTree = true).assertIsDisplayed()
        assertEquals(emptyList<Event>(), takeSent())
        // The tab itself.
        tap("entry:Inbox")
        takeSent()
        tap("tab:sources")
        compose.onNodeWithTag("sources-home", useUnmergedTree = true).assertIsDisplayed()
        assertEquals(listOf(Event.Nav(NavEvent.SetMobileTab(MobileTab.SOURCES))), takeSent())
    }

    /** "New project" at the end of the sources makes one at the top of the tree (T5 D3). */
    @Test
    fun theSourcesOfferANewProject() {
        val vm = show("mobile__sources")
        val inbox = vm.sources.entries.first { it.source is com.idanreed.iwilldo.shared.Source.Inbox }
        tap("new-project")
        assertEquals(listOf(Event.Pointer(PointerEvent.Run(inbox.row, CommandId.NEWBELOW))), takeSent())
    }

    /** Today alone has no day header under "Today, Wed 16 Dec"; its count moves up (T5 D13). */
    @Test
    fun todayModeHasNoRepeatedHeader() {
        val vm = show("app__plan_today") { it.copy(plan = it.plan.copy(overdue = null)) }
        val day = vm.plan.days.single()
        assertEquals(0f, bounds("header:${day.date}").height)
        compose.onNodeWithTag("plan-title", useUnmergedTree = true).assertTextEquals(vm.plan.title)
        compose.onNodeWithTag("plan-subtitle", useUnmergedTree = true).assertTextEquals(day.list.subtitle)
        assertFalse(exists("prev-week"))
    }

    /** With an overdue group above it, today keeps its header: it separates the two. */
    @Test
    fun todayModePutsTheOverdueGroupAboveToday() {
        val vm = show("app__plan_today")
        val day = vm.plan.days.single()
        val overdue = vm.plan.overdue!!.rows.first { it.kind == RowKind.TASK }
        assertTrue(bounds("header:${day.date}").height > 0f)
        assertFalse(exists("plan-subtitle"))
        assertTrue(bounds("header:overdue").bottom <= bounds("task:${overdue.title}").top)
        assertTrue(bounds("task:${overdue.title}").bottom <= bounds("header:${day.date}").top)
        tap("schedule:${overdue.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.Swipe(overdue.row))), takeSent())
    }

    /** Week and 2 weeks are one list with every day, in date order. */
    @Test
    fun aPhonesWeeksAreOneListInDateOrder() {
        for (name in listOf("app__plan_week", "app__plan_two_weeks")) {
            val vm = show(name)
            assertFalse(exists("plan-list-2"))
            assertEquals(vm.plan.days.map { it.date }.sorted(), vm.plan.days.map { it.date })
            for (day in vm.plan.days) {
                compose.onNodeWithTag("plan-list").performScrollToKey(com.idanreed.iwilldo.plan.headerKey(day.date))
                compose.onNodeWithTag("header:${day.date}", useUnmergedTree = true).assertIsDisplayed()
            }
        }
    }

    // ── Month on a phone: the grid of days above their list ──

    @Test
    fun aMonthsDayScrollsTheListToIt() {
        val vm = show("app__plan_month")
        // It starts at today.
        val today = vm.plan.days.first { it.isToday }
        compose.onNodeWithTag("header:${today.date}", useUnmergedTree = true).assertIsDisplayed()
        for (day in vm.plan.days) assertTrue(day.date, exists("month-day:${day.date}"))
        val day = vm.plan.days.first { it.inPeriod }
        assertFalse(exists("header:${day.date}"))
        tap("month-day:${day.date}")
        compose.onNodeWithTag("header:${day.date}", useUnmergedTree = true).assertIsDisplayed()
        assertEquals(emptyList<Event>(), takeSent())
    }

    @Test
    fun aTaskDraggedOntoAMonthsDayGoesThere() {
        val vm = show("app__plan_month")
        val row = vm.plan.days.first { it.isToday }.list.rows.first { it.kind == RowKind.TASK }
        val to = vm.plan.days.last { it.inPeriod }
        val from = bounds("task:${row.title}")
        val day = bounds("month-day:${to.date}")
        compose.onNodeWithTag("task:${row.title}").performTouchInput {
            down(center)
            advanceEventTime(1000)
            moveTo(day.center - from.topLeft + androidx.compose.ui.geometry.Offset(0f, 40f))
            moveTo(day.center - from.topLeft)
        }
        compose.waitForIdle()
        compose.onNodeWithTag("drop-label", useUnmergedTree = true).assertTextEquals(to.longLabel)
        // The lifted row doesn't cover the day it would land on.
        assertTrue(bounds("drag-overlay").bottom <= bounds("drop-cell").top + 1f)
        compose.onNodeWithTag("plan-list").performTouchInput { up() }
        compose.waitForIdle()
        assertEquals(listOf(Event.Pointer(PointerEvent.Drop(listOf(row.row), DropAt.List(to.list.list, Edge.BOTTOM)))), takeSent())
    }

    /** The Inbox's one section isn't a second "Inbox" header under the source's (T5 D13); a project's sections keep theirs. */
    @Test
    fun aSingleListSourceHasNoRepeatedHeader() {
        val vm = show("app__inbox") { it.copy(layout = it.layout.copy(mobileTab = MobileTab.SOURCES)) }
        tap("entry:Inbox")
        val list = vm.sources.lists.single()
        val key = com.idanreed.iwilldo.plan.listKey(list.list)
        assertEquals(0f, compose.onNodeWithTag("header:$key", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot.height)
        compose.onNodeWithTag("source-subtitle", useUnmergedTree = true).assertTextEquals(list.subtitle)
    }

    @Test
    fun aProjectsSectionsKeepTheirHeaders() {
        val vm = show("app__project") { it.copy(layout = it.layout.copy(mobileTab = MobileTab.SOURCES)) }
        tap("entry:Home")
        val first = vm.sources.lists.first()
        assertTrue(compose.onNodeWithTag("header:${com.idanreed.iwilldo.plan.listKey(first.list)}", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot.height > 0f)
        assertTrue(compose.onAllNodesWithTag("source-subtitle", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
    }

    /** Today mode has the overdue tasks, with the roll on their header; the other modes have their count, with the same roll. */
    @Test
    fun theOverdueTasksRollToToday() {
        show("app__plan_today")
        assertFalse(exists("roll-overdue"))
        tap("header-action:overdue")
        assertEquals(listOf(command(CommandId.ROLLOVERDUE)), takeSent())
        for (name in listOf("app__plan_week", "mobile__plan", "app__plan_month")) {
            val vm = show(name)
            compose.onNodeWithTag("plan-overdue", useUnmergedTree = true).assertTextEquals(vm.plan.overdueLabel)
            tap("roll-overdue")
            assertEquals(name, listOf(command(CommandId.ROLLOVERDUE)), takeSent())
        }
        show("mobile__plan") { it.copy(plan = it.plan.copy(overdueLabel = "")) }
        assertFalse(exists("roll-overdue"))
    }

    // ── Select mode, bulk actions, clipboard ──

    @Test
    fun selectModeTapsToggleAndTheBarRunsTheCoresActions() {
        val vm = show("mobile__select_mode")
        val row = vm.plan.days.flatMap { it.list.rows }.first { it.kind == RowKind.TASK }
        tap("task:${row.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.Click(row.row, Modifiers(range = false, toggle = false)))), takeSent())
        val (primary, rest) = splitBulkActions(vm.selection.actions)
        assertEquals(vm.selection.actions.toSet(), (primary + rest).toSet())
        // Every enabled action runs its command: the bar's buttons directly, the rest from More.
        for (action in vm.selection.actions.filter { it.enabled }) {
            if (action !in primary) tap("bulk-more")
            tap("bulk:${action.label}")
            assertEquals(action.label, listOf(command(action.command)), takeSent())
        }
        // A disabled one is shown and sends nothing.
        val disabled = vm.selection.actions.first { !it.enabled }
        if (disabled !in primary) tap("bulk-more")
        compose.onNodeWithTag("bulk:${disabled.label}", useUnmergedTree = true).assertIsNotEnabled()
        compose.onNodeWithTag("bulk:${disabled.label}", useUnmergedTree = true).performClick()
        compose.waitForIdle()
        assertEquals(emptyList<Event>(), takeSent())
        tap("select-close")
        assertEquals(listOf(Event.Nav(NavEvent.SelectMode(false))), takeSent())
    }

    /** In select mode the leading box is a selection check, not the done box (T5 D4): a tap on it selects. */
    @Test
    fun selectModeRowsShowTheirSelection() {
        val vm = show("mobile__select_mode")
        val rows = vm.plan.days.flatMap { it.list.rows }.filter { it.kind == RowKind.TASK }
        val selected = rows.first { it.selected }
        val other = rows.first { !it.selected }
        for (row in listOf(selected, other)) {
            assertTrue(row.title, compose.onAllNodesWithTag("check:${row.title}", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
        }
        compose.onNodeWithTag("select:${selected.title}", useUnmergedTree = true).assertContentDescriptionEquals("Selected")
        compose.onNodeWithTag("select:${other.title}", useUnmergedTree = true).assertContentDescriptionEquals("Not selected")
        tap("select:${other.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.Click(other.row, Modifiers(range = false, toggle = false)))), takeSent())
        // (Out of select mode the done box is there: planRowsReportTapsChecksSchedulesAndSwipes.)
    }

    /** Select mode's bar fits a phone: schedule, stash, move, trash and More are all on screen (T5 D1). */
    @Test
    fun theSelectBarFitsAPhone() {
        val vm = show("mobile__select_mode")
        val root = compose.onRoot().fetchSemanticsNode().boundsInRoot
        val (primary, _) = splitBulkActions(vm.selection.actions)
        assertEquals(listOf(CommandId.PICKDATE, CommandId.STASH, CommandId.MOVETOPROJECT, CommandId.TRASH), primary.map { it.command })
        for (tag in primary.map { "bulk:${it.label}" } + "bulk-more") {
            val bounds = compose.onNodeWithTag(tag, useUnmergedTree = true).assertIsDisplayed().fetchSemanticsNode().boundsInRoot
            assertTrue("$tag at $bounds is inside the screen $root", bounds.left >= root.left && bounds.right <= root.right)
        }
    }

    @Test
    fun theMenuUndoesRedoesSelectsAndOpensTrashSettingsAndHelp() {
        show("mobile__plan")
        for ((tag, event) in
            listOf(
                "undo" to command(CommandId.UNDO),
                "redo" to command(CommandId.REDO),
                "select" to Event.Nav(NavEvent.SelectMode(true)),
                "sync" to Event.Settings(SettingsEvent.SyncNow),
                "trash" to Event.Nav(NavEvent.OpenTrash),
                "settings" to Event.Nav(NavEvent.OpenSettings),
                "help" to command(CommandId.HELP),
            )) {
            tap("menu")
            tap("menu:$tag")
            assertEquals(tag, listOf(event), takeSent())
        }
        tap("search")
        assertEquals(listOf(Event.Nav(NavEvent.OpenSearch)), takeSent())
    }

    @Test
    fun theUndoSnackbarUndoes() {
        show("app__toast")
        tap("toast-undo")
        assertEquals(listOf(command(CommandId.UNDO)), takeSent())
    }

    /** The toast sits clear of the + button: a tap meant to add a task never undoes. */
    @Test
    fun theToastNeverCoversTheAddButton() {
        show("app__toast")
        val toast = compose.onNodeWithTag("toast", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        val add = compose.onNodeWithTag("add", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        assertFalse("toast $toast overlaps + $add", toast.overlaps(add))
        tap("add")
        assertEquals(listOf(command(CommandId.QUICKADD)), takeSent())
    }

    /** The + is in the tab bar, under the list, so it covers no row's calendar button or grip (T5 D7). */
    @Test
    fun theAddButtonCoversNoRow() {
        show("mobile__plan")
        val add = compose.onNodeWithTag("add", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        val tabs = compose.onNodeWithTag("tabs", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        val list = compose.onNodeWithTag("plan-list", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        assertTrue("+ $add is in the tab bar $tabs", add.top >= tabs.top && add.bottom <= tabs.bottom)
        assertTrue("+ $add is below the list $list", add.top >= list.bottom)
    }

    @Test
    fun theClipboardPastesOnTheFocusedRow() {
        show("app__clipboard_cut")
        tap("paste")
        assertEquals(listOf(command(CommandId.PASTE)), takeSent())
    }

    @Test
    fun yoursAndAllInASharedSpace() {
        show("app__shared")
        tap("yours")
        assertEquals(listOf(command(CommandId.TOGGLEYOURS)), takeSent())
    }

    // ── The detail: edit, complete, nature, assignee, checklists, templates ──

    @Test
    fun theDetailEditsThroughTheCoresCommands() {
        val vm = show("mobile__detail")
        val detail = vm.detail!!
        tapIn("detail-done")
        assertEquals(listOf(Event.Pointer(PointerEvent.ToggleDone(detail.row))), takeSent())
        tapIn("detail-title")
        tapIn("detail-description")
        tapIn("nature:red")
        tapIn("nature:green")
        tapIn("detail-day")
        tapIn("checklist-add")
        assertEquals(
            listOf(CommandId.EDITTITLE, CommandId.EDITDESCRIPTION, CommandId.NATURERED, CommandId.NATUREGREEN, CommandId.PICKDATE, CommandId.ADDCHECKLISTITEM)
                .map(::command),
            takeSent(),
        )
        val item = detail.checklist.rows.first()
        tapIn("check:${item.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.ToggleDone(item.row))), takeSent())
        tapIn("checklist:${item.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.Activate(item.row))), takeSent())
        // The buttons: the core's other actions (the ones above are the controls already tapped).
        val buttons = detailButtons(detail, shared = false)
        for (action in buttons.filter { it.enabled }) {
            compose.onNodeWithTag("action:${action.label}").performScrollTo().performClick()
            compose.waitForIdle()
            assertEquals(action.label, listOf(command(action.command)), takeSent())
        }
        compose.onNodeWithTag("action:Assign to…").performScrollTo().assertIsNotEnabled()
        tap("detail-back")
        assertEquals(listOf(Event.Nav(NavEvent.Back)), takeSent())
    }

    /** The detail's buttons don't repeat its controls; every action is still one or the other (T5 D14). */
    @Test
    fun theDetailsButtonsDontRepeatItsControls() {
        val vm = show("mobile__detail")
        val detail = vm.detail!!
        val repeated = listOf(CommandId.TOGGLEDONE, CommandId.PICKDATE, CommandId.ADDCHECKLISTITEM, CommandId.EDITDESCRIPTION)
        for (action in detail.actions.filter { it.command in repeated }) {
            assertTrue(action.label, compose.onAllNodesWithTag("action:${action.label}", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
        }
        // Each hidden action has its control (tapped in theDetailEditsThroughTheCoresCommands).
        val controls = mapOf(
            CommandId.TOGGLEDONE to "detail-done",
            CommandId.PICKDATE to "detail-day",
            CommandId.ADDCHECKLISTITEM to "checklist-add",
            CommandId.EDITDESCRIPTION to "detail-description",
            CommandId.EDITTITLE to "detail-title",
        )
        for (action in detail.actions.filter { it.command in inlineCommands(detail, shared = false) }) {
            val control = controls[action.command] ?: "nature:" + action.command.name.removePrefix("NATURE").lowercase()
            compose.onNodeWithTag(control, useUnmergedTree = true).assertExists()
        }
        assertTrue(detailButtons(detail, shared = false).any { it.command == CommandId.MOVETOPROJECT })
    }

    /** An upcoming occurrence's detail is read-only and says so (T5 D9). */
    @Test
    fun anUpcomingDetailIsReadOnly() {
        show("app__detail_upcoming")
        compose.onNodeWithTag("detail-upcoming-note", useUnmergedTree = true).assertIsDisplayed()
        for (tag in listOf("detail-day", "detail-recurrence")) {
            compose.onNodeWithTag(tag, useUnmergedTree = true).performScrollTo().assertIsNotEnabled().performClick()
        }
        for (tag in listOf("detail-title", "detail-home")) compose.onNodeWithTag(tag, useUnmergedTree = true).performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(emptyList<Event>(), takeSent())
        for (tag in listOf("checklist-add", "detail-description", "nature:red", "nature:green", "nature:unknown")) {
            assertTrue(tag, compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
        }
        // The one way on: its template.
        tapIn("action:Go to template")
        assertEquals(listOf(command(CommandId.OPEN)), takeSent())
    }

    /** The nature chips are the core's actions: the one the task has is lit, and tapping it does nothing. */
    @Test
    fun theNatureChipsShowTheTasksNature() {
        show("app__detail_shared")
        compose.onNodeWithTag("nature:green").performScrollTo().assertIsSelected().performClick()
        assertEquals(emptyList<Event>(), takeSent())
        tapIn("nature:unknown")
        assertEquals(listOf(command(CommandId.NATUREUNKNOWN)), takeSent())
    }

    @Test
    fun aSharedDetailAssigns() {
        show("app__detail_shared")
        tapIn("detail-assignee")
        assertEquals(listOf(command(CommandId.ASSIGN)), takeSent())
    }

    @Test
    fun aTemplatesRuleIsEditable() {
        show("app__detail_template")
        tapIn("detail-recurrence")
        assertEquals(listOf(command(CommandId.CONVERTTOTEMPLATE)), takeSent())
    }

    // ── The editor ──

    @Test
    fun theEditorSubmitsChainsAndCancels() {
        show("app__editing_new_task")
        compose.onNodeWithTag("editor-field").performTextInput("Buy milk")
        tap("editor-next")
        assertEquals(listOf(Event.Edit(EditEvent.SubmitAndNext("Buy milk"))), takeSent())
        tap("editor-save")
        assertEquals(listOf(Event.Edit(EditEvent.Submit("Buy milk"))), takeSent())
        tap("editor-cancel")
        assertEquals(listOf(Event.Edit(EditEvent.Cancel)), takeSent())
    }

    @Test
    fun theTitleEditorStartsFromTheCoresText() {
        val vm = show("app__editing_title")
        compose.onNodeWithTag("editor-field").performTextClearance()
        compose.onNodeWithTag("editor-field").performTextInput("Call the plumber today")
        tap("editor-save")
        assertEquals(vm.editing!!.text, "Call the plumber")
        assertEquals(listOf(Event.Edit(EditEvent.Submit("Call the plumber today"))), takeSent())
    }

    @Test
    fun quickAddPreviewsEveryKeystroke() {
        show("dialog__capture")
        compose.onNodeWithTag("editor-field").performTextInput("ab")
        assertEquals(listOf(Event.Dialog(DialogEvent.Filter("ab"))), takeSent())
        tap("editor-save")
        assertEquals(listOf(Event.Edit(EditEvent.Submit("ab"))), takeSent())
    }

    // ── Dialogs ──

    @Test
    fun theScheduleSheetChoosesByIndexAndSkipsDisabledChoices() {
        val vm = show("mobile__schedule_sheet")
        val choices = (vm.dialog as DialogVm.Choose).choices
        val tomorrow = choices.indexOfFirst { it.label == "Tomorrow" }
        tapIn("choice:Tomorrow")
        assertEquals(listOf(Event.Dialog(DialogEvent.Choose(tomorrow.toUInt()))), takeSent())
        val disabled = choices.first { !it.enabled }
        tapIn("choice:${disabled.label}")
        assertEquals(emptyList<Event>(), takeSent())
    }

    /** The schedule sheet's entries are one line each (the day's date beside its name) and all fit a phone (T5 D15). */
    @Test
    fun theScheduleSheetIsOneLinePerEntry() {
        val vm = show("mobile__schedule_sheet")
        val density = compose.density.density
        val root = compose.onRoot().fetchSemanticsNode().boundsInRoot
        for (choice in (vm.dialog as DialogVm.Choose).choices) {
            val bounds = compose.onNodeWithTag("choice:${choice.label}", useUnmergedTree = true).assertIsDisplayed().fetchSemanticsNode().boundsInRoot
            assertTrue("${choice.label} is ${bounds.height / density} dp tall", bounds.height / density <= 48f)
            assertTrue("${choice.label} at $bounds is on the screen $root", bounds.bottom <= root.bottom)
            if (choice.detail.isNotEmpty()) {
                val detail = compose.onNodeWithTag("choice-detail:${choice.label}", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
                assertTrue("${choice.label}'s detail is on its line", detail.top >= bounds.top && detail.bottom <= bounds.bottom)
            }
        }
    }

    /** Action sheets on a touch screen show no desktop keys, but keep real details (paths, emails) (T5 D5). */
    @Test
    fun actionSheetsShowNoKeyHints() {
        val vm = show("dialog__actions")
        val choices = (vm.dialog as DialogVm.Choose).choices
        assertTrue(choices.any { it.hint.isNotEmpty() })
        for (choice in choices) {
            assertTrue(choice.label, compose.onAllNodesWithTag("choice-detail:${choice.label}", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
        }
    }

    @Test
    fun choiceDetailsKeepPathsAndDropHints() {
        val projects = (FixtureJson.load<ViewModel>("dialog__projects").dialog as DialogVm.Choose).choices
        show("dialog__projects")
        for (project in projects.filter { it.detail.isNotEmpty() }) {
            compose.onNodeWithTag("choice-detail:${project.label}", useUnmergedTree = true).assertTextEquals(project.detail)
        }
        val actions = (FixtureJson.load<ViewModel>("dialog__actions_project").dialog as DialogVm.Choose).choices
        assertTrue(actions.all { it.detail.isEmpty() || it.detail != it.hint })
        assertEquals("", actions.first { it.label == "Rename" }.detail)
    }

    /** Help on a phone explains the gestures and shows no desktop keys (T5 D5). */
    @Test
    fun helpExplainsTheGesturesWithoutKeys() {
        val vm = show("overlay__help")
        compose.onNodeWithTag("gesture:Long-press and drag", useUnmergedTree = true).assertIsDisplayed()
        val hints = (vm.overlay as OverlayVm.Help).groups.flatMap { g -> g.commands.map { it.hint } }.filter { it.length > 1 }.toSet()
        assertTrue(hints.isNotEmpty())
        for (hint in hints) {
            assertTrue(hint, compose.onAllNodesWithText(hint, substring = true, useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
        }
    }

    @Test
    fun theProjectPickerFilters() {
        show("dialog__projects")
        compose.onNodeWithTag("dialog-filter").performTextInput("w")
        assertTrue(takeSent().single().let { it is Event.Dialog && it.value is DialogEvent.Filter })
    }

    @Test
    fun theDatePickerAnswersDatesOrNone() {
        val vm = show("dialog__date")
        val tomorrow = (vm.dialog as DialogVm.Date).quick.first { it.label == "Tomorrow" }
        tap("date:Tomorrow")
        tap("date:clear")
        assertEquals(listOf(Event.Dialog(DialogEvent.Date(tomorrow.date)), Event.Dialog(DialogEvent.Date(null))), takeSent())
    }

    @Test
    fun theRuleEditorSendsTheSpec() {
        show("dialog__rule")
        tapIn("rule-freq:weekly")
        tapIn("rule-day:0")
        tapIn("rule-day:3")
        tapIn("rule-end:count")
        compose.onNodeWithTag("rule-count").performScrollTo().performTextClearance()
        compose.onNodeWithTag("rule-count").performTextInput("5")
        tap("dialog-save")
        assertEquals(
            listOf(Event.Dialog(DialogEvent.Rule(RuleSpec(RuleFreq.WEEKLY, 1u, listOf(0u, 3u), null, null, RuleEnd.Count(5u))))),
            takeSent(),
        )
    }

    /** The rule editor's error sits under the field it names, not under the title (T5 D19). */
    @Test
    fun theRuleErrorSitsUnderItsField() {
        val vm = show("dialog__rule_error")
        val error = (vm.dialog as DialogVm.Rule).error!!
        val shown = compose.onNodeWithTag("rule-error", useUnmergedTree = true).assertTextEquals(error).fetchSemanticsNode().boundsInRoot
        val field = compose.onNodeWithTag("rule-month-day", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        assertTrue("the error $shown is under the day-of-month field $field", shown.top >= field.top && shown.bottom <= field.bottom + 1f)
        assertTrue(compose.onAllNodesWithTag("rule-text", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun ruleErrorsNameTheirField() {
        // The core's words (crates/core/src/ui/dialogs.rs rule_error).
        assertEquals(RuleField.INTERVAL, ruleErrorField("Repeat at least every 1"))
        assertEquals(RuleField.MONTH_DAY, ruleErrorField("Day of month must be 1 to 31"))
        assertEquals(RuleField.MONTH, ruleErrorField("Month must be 1 to 12"))
        assertEquals(RuleField.COUNT, ruleErrorField("Repeat at least once"))
        assertEquals(RuleField.UNTIL, ruleErrorField("End date must be YYYY-MM-DD"))
        assertEquals(null, ruleErrorField("Unknown weekday"))
        assertEquals(null, ruleErrorField(null))
    }

    @Test
    fun withoutAnErrorTheRuleReadsUnderTheTitle() {
        val vm = show("dialog__rule")
        compose.onNodeWithTag("rule-text", useUnmergedTree = true).assertTextEquals((vm.dialog as DialogVm.Rule).text)
        assertTrue(compose.onAllNodesWithTag("rule-error", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun theProjectFormSendsTheForm() {
        show("dialog__project_form")
        compose.onNodeWithTag("project-title").performTextClearance()
        compose.onNodeWithTag("project-title").performTextInput("House")
        tapIn("color:blue")
        tap("dialog-save")
        assertEquals(listOf(Event.Dialog(DialogEvent.Project(ProjectForm("House", "🏠", "blue", "")))), takeSent())
    }

    /** The project form's default assignee is a member's user id (ChoiceVm.id, F2), or none. */
    @Test
    fun theProjectFormSetsTheDefaultAssignee() {
        val vm = show("dialog__project_form")
        val noa = (vm.dialog as DialogVm.Project).members.first { it.label == "Noa" }
        assertTrue(noa.id.isNotEmpty())
        tapIn("default-assignee:Noa")
        tap("dialog-save")
        val form = (vm.dialog as DialogVm.Project).form
        assertEquals(listOf(Event.Dialog(DialogEvent.Project(form.copy(defaultAssignee = noa.id)))), takeSent())
        tapIn("default-assignee:none")
        tap("dialog-save")
        assertEquals(listOf(Event.Dialog(DialogEvent.Project(form.copy(defaultAssignee = "")))), takeSent())
    }

    /** The date sheet shows the core's error for a date it couldn't read (F2). */
    @Test
    fun theDateSheetShowsTheCoresError() {
        show("dialog__date") { v -> v.copy(dialog = (v.dialog as DialogVm.Date).copy(error = "Not a date: 2026-13-01")) }
        compose.onNodeWithTag("date-error", useUnmergedTree = true).assertTextEquals("Not a date: 2026-13-01")
    }

    @Test
    fun confirmationsConfirmOrCancel() {
        show("dialog__confirm_delete")
        tap("dialog-confirm")
        tap("dialog-cancel")
        assertEquals(listOf(Event.Dialog(DialogEvent.Confirm), Event.Dialog(DialogEvent.Cancel)), takeSent())
    }

    // ── Overlays ──

    @Test
    fun searchSendsEveryKeystrokeAndGoesToAHit() {
        val vm = show("overlay__search")
        compose.onNodeWithTag("search-field").performTextInput("r")
        assertEquals(listOf(Event.Nav(NavEvent.SearchQuery("pr"))), takeSent())
        val hit = (vm.overlay as OverlayVm.Search).results.first()
        tap("task:${hit.title}")
        assertEquals(listOf(Event.Pointer(PointerEvent.Activate(hit.row))), takeSent())
        tap("overlay-back")
        assertEquals(listOf(Event.Nav(NavEvent.Back)), takeSent())
    }

    @Test
    fun theTrashRestoresAndPurges() {
        val vm = show("overlay__trash")
        val row = (vm.overlay as OverlayVm.Trash).rows.first()
        val focus = Event.Pointer(PointerEvent.Click(row.row, Modifiers(range = false, toggle = false)))
        tap("restore:${row.title}")
        assertEquals(listOf(focus, command(CommandId.RESTOREFROMTRASH)), takeSent())
        tap("purge:${row.title}")
        assertEquals(listOf(focus, command(CommandId.REMOVEFROMLIST)), takeSent())
    }

    /** An empty trash says so where the list would be, clear of the toast (T5 D11). */
    @Test
    fun theEmptyTrashSaysSoAtTheTop() {
        val vm = show("overlay__trash_empty")
        val root = compose.onRoot().fetchSemanticsNode().boundsInRoot
        val note = compose.onNodeWithTag("trash-note", useUnmergedTree = true).assertTextEquals((vm.overlay as OverlayVm.Trash).note)
        val bounds = note.fetchSemanticsNode().boundsInRoot
        assertTrue("the note $bounds is in the top half of $root", bounds.bottom < root.height / 2)
        val toast = compose.onNodeWithTag("toast", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        assertFalse("the toast $toast covers the note $bounds", toast.overlaps(bounds))
    }

    /** A trash row's purge button says what it does, as the GUI's and the confirmation do (T5 X8). */
    @Test
    fun theTrashPurgeButtonSaysDeleteForever() {
        val vm = show("overlay__trash")
        val row = (vm.overlay as OverlayVm.Trash).rows.first()
        compose.onNodeWithTag("purge:${row.title}").assertTextEquals("Delete forever")
    }

    @Test
    fun settingsAreSettingsEvents() {
        show("overlay__settings")
        tapIn("sign-out")
        tapIn("sync-now")
        tapIn("theme:dark")
        compose.onNodeWithTag("invite-username").performScrollTo().performTextInput("noa")
        tapIn("invite")
        compose.onNodeWithTag("token-name").performScrollTo().performTextInput("Claude")
        tapIn("create-token")
        assertEquals(
            listOf(
                Event.Settings(SettingsEvent.SignOut),
                Event.Settings(SettingsEvent.SyncNow),
                Event.Settings(SettingsEvent.SetTheme(ThemeChoice.DARK)),
                Event.Settings(SettingsEvent.Invite("noa")),
                Event.Settings(SettingsEvent.CreateToken("Claude")),
            ),
            takeSent(),
        )
    }

    /** Signed out, Members doesn't list the device's placeholder member ("me · owner") or offer invites (T5 D20). */
    @Test
    fun aSignedOutDeviceHasNoMembersToShow() {
        val vm =
            show("overlay__settings") { v ->
                val settings = (v.overlay as OverlayVm.Settings).value
                v.copy(overlay = OverlayVm.Settings(settings.copy(account = com.idanreed.iwilldo.shared.AccountVm.SignedOut)))
            }
        val space = (vm.overlay as OverlayVm.Settings).value.space!!
        assertTrue(space.members.isNotEmpty())
        compose.onNodeWithTag("members-signed-out", useUnmergedTree = true).performScrollTo().assertIsDisplayed()
        for (member in space.members) {
            assertTrue(compose.onAllNodesWithTag("member:${member.chip.label}", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
        }
        assertTrue(compose.onAllNodesWithTag("invite-username", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun theWelcomeScreenSignsIn() {
        show("app__welcome")
        tap("sign-in")
        tap("welcome-settings")
        assertEquals(listOf(Event.Settings(SettingsEvent.SignIn), Event.Nav(NavEvent.OpenSettings)), takeSent())
    }

    /** System back goes to the core only while it has something to unwind. */
    @Test
    fun backUnwindsOnlyWhatTheCoreHasOpen() {
        assertFalse(canGoBack(FixtureJson.load("mobile__plan")))
        assertFalse(canGoBack(FixtureJson.load("mobile__sources")))
        for (open in listOf("mobile__detail", "mobile__select_mode", "mobile__schedule_sheet", "overlay__search", "app__editing_title")) {
            assertTrue(open, canGoBack(FixtureJson.load(open)))
        }
    }
}
