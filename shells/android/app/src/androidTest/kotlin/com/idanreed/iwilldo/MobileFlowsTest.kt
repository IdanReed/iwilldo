package com.idanreed.iwilldo

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.idanreed.iwilldo.shared.CaptureSheetVm
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.NatureVm
import com.idanreed.iwilldo.shared.OverlayVm
import com.idanreed.iwilldo.shared.PlanMode
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowVm
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.ThemeChoice
import com.idanreed.iwilldo.shared.ViewModel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The Android column of PLAN §5's matrix on a device, against the real Rust
 * core: real taps, swipes and typing through the app's screens, asserted on
 * the core's view model (the source of truth). The drag gestures are
 * `plan/PlanDragTest`'s; the widget, the share target, the capture dialog
 * and the sign-in have their own suites.
 */
@RunWith(AndroidJUnit4::class)
class MobileFlowsTest {
    @get:Rule val compose = createEmptyComposeRule()

    @get:Rule val failures = FailureShots()

    private lateinit var scenario: ActivityScenario<MainActivity>
    private lateinit var monday: String

    @Before
    fun launch() {
        freshDevice(seed = true)
        scenario = ActivityScenario.launch(MainActivity::class.java)
        compose.awaitCore { it.plan.days.size == 14 }
        monday = vm().plan.days[0].date
    }

    @After
    fun close() {
        scenario.close()
        freshDevice()
    }

    /** Adds tasks on the plan's first day through the core and waits for them. */
    private fun seed(vararg titles: String) {
        for (t in titles) core().update(Event.Capture("$t @$monday"))
        compose.awaitCore { day(it) == titles.toList() }
        compose.waitUntil(TIMEOUT_MS) { !compose.exists("toast") || vm().toast?.undo == false }
    }

    /** The todo titles of the plan's first day. */
    private fun day(vm: ViewModel = vm()): List<String> =
        vm.plan.days[0].list.rows.filter { it.kind == RowKind.TASK }.map { it.title }

    /** Every row of the view model titled [title] (plan, sources, detail). */
    private fun rows(title: String, vm: ViewModel = vm()): List<RowVm> =
        (vm.plan.days.flatMap { it.list.rows + it.list.done } + vm.sources.lists.flatMap { it.rows + it.done })
            .filter { it.title == title }

    @Test
    fun aSwipeOpensTheScheduleSheetAndTheSnackbarUndoesTheMove() {
        seed("I1", "I2")
        compose.onNodeWithTag("task:I2").performTouchInput { swipeLeft() }
        compose.awaitTag("dialog:choose")
        compose.onNodeWithTag("choice:Stash", useUnmergedTree = true).performScrollTo()
        compose.tap("choice:Stash")
        // A day's task the core stashes leaves the day (docs/core.md, commands by row).
        compose.awaitCore { day(it) == listOf("I1") }
        compose.awaitCore { it.toast?.undo == true }
        compose.tap("toast-undo")
        compose.awaitCore { day(it) == listOf("I1", "I2") }
    }

    @Test
    fun selectModeRunsBulkActionsOnTheSelection() {
        seed("I1", "I2", "I3")
        compose.tap("menu")
        compose.tap("menu:select")
        compose.awaitCore { it.layout.selectMode }
        compose.tap("task:I1")
        compose.tap("task:I3")
        compose.awaitCore { it.selection.count == 2u }
        compose.tap("bulk:Stash")
        compose.awaitCore { day(it) == listOf("I2") }
        compose.tap("select-close")
        compose.awaitCore { !it.layout.selectMode }
    }

    @Test
    fun theDetailEditsTitleNatureAndChecklist() {
        seed("I1")
        compose.tap("task:I1")
        compose.awaitTag("detail")
        compose.tap("nature:red")
        compose.awaitCore { rows("I1", it).all { r -> r.nature == NatureVm.RED } }
        compose.tap("detail-title")
        compose.awaitTag("editor-field")
        compose.onNodeWithTag("editor-field").performTextClearance()
        compose.onNodeWithTag("editor-field").performTextInput("Renamed")
        compose.tap("editor-save")
        compose.awaitCore { it.detail?.title == "Renamed" }
        compose.tap("checklist-add")
        compose.awaitTag("editor-field")
        compose.onNodeWithTag("editor-field").performTextInput("First step")
        compose.tap("editor-save")
        compose.awaitCore { d -> d.detail?.checklist?.rows?.any { it.title == "First step" } == true }
        compose.tap("detail-back")
        compose.awaitCore { !it.layout.detailVisible }
        compose.awaitCore { day(it) == listOf("Renamed") }
    }

    @Test
    fun aTaskBecomesARecurringTemplate() {
        seed("Water plants")
        compose.tap("task:Water plants")
        compose.awaitTag("detail")
        compose.onNodeWithTag("action:Convert to template", useUnmergedTree = true).performScrollTo()
        compose.tap("action:Convert to template")
        compose.awaitTag("dialog:rule")
        compose.tap("rule-freq:weekly")
        compose.tap("rule-day:0")
        compose.tap("dialog-save")
        compose.waitUntil(TIMEOUT_MS) { !compose.exists("dialog:rule") }
        compose.awaitCore { it.detail?.kind == RowKind.TEMPLATE && it.detail?.recurrence != null }
        compose.tap("detail-back")
        // The template lives in the Inbox's section.
        compose.showInbox()
        compose.awaitCore { v -> v.sources.lists.flatMap { it.rows }.any { it.title == "Water plants" && it.kind == RowKind.TEMPLATE } }
        // And back to a task, from the template's action menu.
        compose.tap("template:Water plants")
        compose.awaitTag("detail")
        compose.tap("detail-menu")
        choose("Convert to task")
        compose.awaitCore { v -> v.sources.lists.flatMap { it.rows }.none { it.title == "Water plants" && it.kind == RowKind.TEMPLATE } }
    }

    @Test
    fun searchFindsAndGoesToATask() {
        seed("Buy paint", "Call mum")
        compose.tap("search")
        compose.awaitTag("search-field")
        compose.onNodeWithTag("search-field").performTextInput("pai")
        compose.awaitCore { (it.overlay as? OverlayVm.Search)?.results?.map { r -> r.title } == listOf("Buy paint") }
        compose.tap("task:Buy paint")
        compose.awaitCore { it.overlay == null }
    }

    @Test
    fun theTrashRestores() {
        seed("Old idea", "Keep")
        compose.tap("task:Old idea")
        compose.awaitTag("detail")
        compose.onNodeWithTag("action:Move to trash", useUnmergedTree = true).performScrollTo()
        compose.tap("action:Move to trash")
        compose.awaitCore { day(it) == listOf("Keep") }
        compose.tap("detail-back")
        compose.awaitCore { !it.layout.detailVisible }
        compose.tap("menu")
        compose.tap("menu:trash")
        compose.awaitTag("restore:Old idea")
        compose.tap("restore:Old idea")
        compose.awaitCore { (it.overlay as? OverlayVm.Trash)?.rows?.isEmpty() == true }
        compose.tap("overlay-back")
        compose.awaitCore { it.overlay == null && day(it).toSet() == setOf("Old idea", "Keep") }
    }

    /** Opens the core's action menu for the source entry [title] (back from a source's lists to the sources if needed). */
    private fun entryMenu(title: String) {
        val shown = runCatching { compose.onNodeWithTag("entry-menu:$title", useUnmergedTree = true).assertIsDisplayed() }.isSuccess
        if (!shown) {
            compose.awaitDrawerClosed()
            compose.tap("open-sources")
        }
        compose.tap("entry-menu:$title")
        compose.awaitTag("dialog:choose")
    }

    private fun choose(label: String) {
        compose.awaitTag("choice:$label")
        compose.onNodeWithTag("choice:$label", useUnmergedTree = true).performScrollTo()
        compose.tap("choice:$label")
    }

    private fun entry(title: String) = vm().sources.entries.firstOrNull { it.title == title }

    private fun type(text: String, clear: Boolean = false) {
        compose.awaitTag("editor-field")
        if (clear) compose.onNodeWithTag("editor-field").performTextClearance()
        compose.onNodeWithTag("editor-field").performTextInput(text)
        compose.tap("editor-save")
    }

    /** Create, rename, icon and colour, a folder, nest, reorder, delete. */
    /** The capture sheet by hand: only the name is typed; the day and the project are taps (docs/layout.md §Quick add). */
    @Test
    fun quickAddTakesADayAndAProjectByTaps() {
        compose.tap("tab:sources")
        compose.tap("new-project")
        type("Garden")
        compose.awaitText("source-title", "Garden")
        compose.tap("tab:plan")

        compose.tap("add")
        compose.awaitTag("editor-field")
        compose.onNodeWithTag("editor-field").performTextInput("Plant beans")
        compose.tap("when:Tomorrow")
        val place = sheet()!!.places.first { it.label.startsWith("Garden") }
        compose.tap("place:${place.label}")
        compose.awaitCore { sheet(it)?.let { s -> s.place == place.label && s.`when`.single { w -> w.checked }.label == "Tomorrow" } == true }
        compose.tap("editor-save")
        compose.waitUntil(TIMEOUT_MS) { !compose.exists("editor") }

        val tomorrow = java.time.LocalDate.now().plusDays(1).toString()
        compose.awaitCore { v -> v.plan.days.firstOrNull { it.date == tomorrow }?.list?.rows.orEmpty().any { it.title == "Plant beans" && it.home != null } }
        compose.tap("tab:sources")
        compose.tap("entry:Garden")
        compose.awaitText("source-title", "Garden")
        compose.awaitCore { v -> v.sources.lists.flatMap { it.rows }.any { it.title == "Plant beans" } }
    }

    /** Nothing in the sheet moves when the keyboard opens: a tap already on its way lands where it was aimed. */
    @Test
    fun theKeyboardMovesNothingInTheCaptureSheet() {
        val tags = listOf("editor-field", "when:Tomorrow", "capture-filter", "place:Inbox", "editor-save")
        fun tops() = tags.map { compose.onNodeWithTag(it).fetchSemanticsNode().positionInRoot }
        fun keyboard(): Boolean {
            var open = false
            scenario.onActivity { open = ViewCompat.getRootWindowInsets(it.window.decorView)?.isVisible(WindowInsetsCompat.Type.ime()) == true }
            return open
        }
        compose.tap("add")
        compose.awaitTag("editor-field")
        val before = tops()
        compose.waitUntil(TIMEOUT_MS) { keyboard() }
        compose.waitForIdle()
        assertEquals(before, tops())
        // And closing it neither.
        scenario.onActivity { WindowCompat.getInsetsController(it.window, it.window.decorView).hide(WindowInsetsCompat.Type.ime()) }
        compose.waitUntil(TIMEOUT_MS) { !keyboard() }
        compose.waitForIdle()
        assertEquals(before, tops())
    }

    private fun sheet(vm: ViewModel = vm()): CaptureSheetVm? = (vm.dialog as? DialogVm.Capture)?.sheet

    @Test
    fun projectsAndFoldersAreManagedFromTheTree() {
        compose.tap("tab:sources")
        // The sources' own "New project" (T5 D3); later ones through the Inbox's menu.
        compose.tap("new-project")
        type("Garden")
        compose.awaitCore { entry("Garden") != null }
        // The new project is selected: its (empty) lists show.
        compose.awaitText("source-title", "Garden")

        entryMenu("Garden")
        choose("Rename")
        type("Garden plot", clear = true)
        compose.awaitCore { entry("Garden plot") != null && entry("Garden") == null }

        entryMenu("Garden plot")
        choose("Edit project…")
        compose.awaitTag("dialog:project")
        compose.onNodeWithTag("project-icon").performTextInput("🌱")
        compose.tap("color:green")
        compose.tap("dialog-save")
        compose.awaitCore { entry("Garden plot")?.let { it.color == "green" && it.icon == "🌱" } == true }

        entryMenu("Inbox")
        choose("New folder")
        type("Areas")
        compose.awaitCore { entry("Areas")?.isFolder == true }

        entryMenu("Garden plot")
        choose("Move to…")
        choose("Areas")
        compose.awaitCore { entry("Garden plot")?.depth == 1u }

        entryMenu("Inbox")
        choose("New project")
        type("Work")
        compose.awaitCore { entry("Work") != null }
        val before = vm().sources.entries.map { it.title }
        entryMenu("Work")
        choose("Move down")
        compose.awaitCore { it.sources.entries.map { e -> e.title } != before }

        entryMenu("Garden plot")
        choose("Delete project")
        compose.tap("dialog-confirm")
        compose.awaitCore { entry("Garden plot") == null }
    }

    /** The Sources tab opens on the sources; system back from a source's lists returns to them, in the app (T5 D2). */
    @Test
    fun theSourcesTabOpensOnTheSourcesAndBackReturnsThere() {
        compose.tap("tab:sources")
        compose.awaitTag("sources-home")
        compose.tap("entry:Inbox")
        compose.awaitText("source-title", "Inbox")
        compose.awaitCore { it.sources.selected is com.idanreed.iwilldo.shared.Source.Inbox }
        androidx.test.platform.app.InstrumentationRegistry.getInstrumentation()
            .uiAutomation.performGlobalAction(android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK)
        compose.awaitTag("sources-home")
        var finishing = true
        scenario.onActivity { finishing = it.isFinishing }
        assertTrue("back stayed in the app", !finishing)
    }

    /** "Light appearance" (dark icons) of the activity's status bar. */
    private fun lightStatusBar(): Boolean {
        var light = false
        scenario.onActivity { light = WindowCompat.getInsetsController(it.window, it.window.decorView).isAppearanceLightStatusBars }
        return light
    }

    /** The status bar's icons follow the app's theme, not the (light) system's (T5 D10). */
    @Test
    fun theStatusBarFollowsTheAppsTheme() {
        core().update(Event.Settings(SettingsEvent.SetTheme(ThemeChoice.DARK)))
        compose.awaitCore { it.theme.dark }
        compose.waitOrShot("light status bar icons") { !lightStatusBar() }
        core().update(Event.Settings(SettingsEvent.SetTheme(ThemeChoice.LIGHT)))
        compose.awaitCore { !it.theme.dark }
        compose.waitOrShot("dark status bar icons") { lightStatusBar() }
    }

    @Test
    fun thePlanHasFourModesAndMovesByWeeks() {
        val title = vm().plan.title
        compose.tap("plan-mode:today")
        compose.awaitCore { it.plan.mode == PlanMode.TODAY && it.plan.days.size == 1 }
        compose.tap("plan-mode:week")
        compose.awaitCore { it.plan.mode == PlanMode.WEEK && it.plan.days.size == 7 }
        assertEquals(monday, vm().plan.days[0].date)
        compose.tap("plan-mode:month")
        compose.awaitCore { it.plan.mode == PlanMode.MONTH && it.plan.days.size % 7 == 0 && it.plan.days.size >= 28 }
        compose.awaitTag("month")
        assertTrue(compose.exists("month-day:${vm().plan.days.first { it.isToday }.date}"))
        compose.tap("plan-mode:two_weeks")
        compose.awaitCore { it.plan.mode == PlanMode.TWOWEEKS && it.plan.days.size == 14 }
        compose.tap("next-week")
        compose.awaitCore { it.plan.title != title }
        assertNotEquals(monday, vm().plan.days[0].date)
        compose.tap("this-week")
        compose.awaitCore { it.plan.title == title }
        assertEquals(monday, vm().plan.days[0].date)
        assertTrue(compose.exists("plan-list"))
    }
}
