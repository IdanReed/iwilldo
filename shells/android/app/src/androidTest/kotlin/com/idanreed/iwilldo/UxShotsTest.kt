package com.idanreed.iwilldo

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.idanreed.iwilldo.capture.CaptureActivity
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.ThemeChoice
import org.junit.After
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * T5's emulator captures (`nix run .#ux-shots`, docs/android.md): the real
 * app on the emulator, with a seeded week, captured by the system's
 * `screencap` into `/data/local/tmp/iwilldo-ux/` (the T5 script pulls them
 * into `target/ux-shots/android/emulator/`), in the light and dark themes.
 * It only runs when the script asks (`uxShots=1`); T3 leaves it out.
 */
@RunWith(AndroidJUnit4::class)
class UxShotsTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private var scenario: ActivityScenario<MainActivity>? = null

    @Before
    fun seed() {
        assumeTrue("T5 only (nix run .#ux-shots)", InstrumentationRegistry.getArguments().getString("uxShots") == "1")
        shell("mkdir -p $DIR")
        freshDevice(seed = true)
        scenario = ActivityScenario.launch(MainActivity::class.java)
        compose.awaitCore { it.plan.days.size == 14 }
        val days = vm().plan.days
        val today = days.indexOfFirst { it.isToday }.coerceAtLeast(0)
        fun on(offset: Int) = days[(today + offset).coerceIn(0, days.size - 1)].date
        val lines =
            listOf(
                "Call the plumber @${on(0)} !r",
                "Prepare slides @${on(0)} !g",
                "Expense report @${on(0)}",
                "Fix the sink @${on(-1)} !r",
                "Vacuum @${on(1)}",
                "Review PR #42 @${on(2)} +stash",
                "Buy paint @${on(3)}",
                "Book flights @${on(5)} !g",
                "Read *Dune* +stash",
                "Plan the garden",
            )
        for (line in lines) core().update(Event.Capture(line))
        compose.awaitCore { v -> v.plan.days.sumOf { d -> d.list.rows.count { it.kind == RowKind.TASK } } >= 7 }
        compose.waitUntil(TIMEOUT_MS) { vm().toast == null }
    }

    @After
    fun close() {
        scenario?.close()
        freshDevice()
    }

    private fun shot(name: String) {
        compose.waitForIdle()
        Thread.sleep(300)
        shell("screencap -p $DIR/$name.png")
    }

    private fun scenes(suffix: String) {
        compose.tap("check:Expense report")
        shot("plan$suffix")
        compose.onNodeWithTag("task:Vacuum").performTouchInput {
            down(center)
            advanceEventTime(viewConfiguration.longPressTimeoutMillis + 100)
            moveBy(Offset(0f, -120f))
        }
        compose.awaitTag("drag-overlay")
        shot("plan-dragging$suffix")
        compose.onNodeWithTag("plan-list").performTouchInput { cancel() }
        compose.waitUntil(TIMEOUT_MS) { !compose.exists("drag-overlay") }
        compose.tap("schedule:Vacuum")
        compose.awaitTag("dialog:choose")
        shot("schedule-sheet$suffix")
        instrumentation.uiAutomation.performGlobalAction(android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK)
        compose.waitUntil(TIMEOUT_MS) { !compose.exists("dialog:choose") }
        compose.tap("plan-mode:today")
        shot("plan-today$suffix")
        compose.tap("plan-mode:week")
        shot("plan-week$suffix")
        compose.tap("plan-mode:month")
        shot("plan-month$suffix")
        compose.tap("plan-mode:two_weeks")
        compose.tap("task:Call the plumber")
        compose.awaitTag("detail")
        shot("detail$suffix")
        compose.tap("detail-back")
        // The Sources tab opens on the sources; a tap shows one's lists, the arrow goes back.
        compose.tap("tab:sources")
        shot("sources$suffix")
        compose.tap("entry:Inbox")
        shot("sources-inbox$suffix")
        compose.tap("tab:plan")
        compose.tap("menu")
        compose.tap("menu:select")
        compose.tap("task:Call the plumber")
        compose.tap("task:Prepare slides")
        shot("select-mode$suffix")
        compose.tap("select-close")
        compose.tap("add")
        compose.awaitTag("editor-field")
        compose.onNodeWithTag("editor-field").performTextInput("Water the plants @tomorrow !g")
        shot("quick-add$suffix")
        compose.tap("editor-cancel")
        compose.tap("search")
        compose.onNodeWithTag("search-field").performTextInput("pa")
        shot("search$suffix")
        compose.tap("overlay-back")
        compose.tap("menu")
        compose.tap("menu:settings")
        shot("settings$suffix")
        compose.tap("overlay-back")
    }

    @Test
    fun captureTheScreens() {
        scenes("")
        core().update(Event.Settings(SettingsEvent.SetTheme(ThemeChoice.DARK)))
        compose.awaitCore { it.theme.dark }
        compose.tap("check:Expense report")
        scenes("-dark")
        scenario?.close()
        scenario = null
        ActivityScenario.launch(CaptureActivity::class.java).use {
            compose.awaitTag("editor-field")
            compose.onNodeWithTag("editor-field").performTextInput("Call mum @today")
            shot("capture-dialog-dark")
        }
    }

    private fun shell(command: String) {
        instrumentation.uiAutomation.executeShellCommand(command).use { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).readBytes()
        }
    }

    private companion object {
        const val DIR = "/data/local/tmp/iwilldo-ux"
    }
}
