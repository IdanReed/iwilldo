package com.idanreed.iwilldo

import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.idanreed.iwilldo.capture.CaptureActivity
import com.idanreed.iwilldo.capture.CaptureTileService
import com.idanreed.iwilldo.capture.ShareActivity
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.ViewModel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Quick capture (PLAN §5, Android: share target, Quick Settings tile,
 * widget): text shared from another app, and the capture dialog the tile
 * and the widget's + open, each become a task through the core's capture
 * syntax, with no activity of the app's open.
 */
@RunWith(AndroidJUnit4::class)
class QuickCaptureTest {
    @get:Rule val compose = createEmptyComposeRule()

    @get:Rule val failures = FailureShots()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    @Before fun fresh() = freshDevice(seed = true)

    @After fun clean() = freshDevice()

    private fun todays(vm: ViewModel = vm()): List<String> =
        vm.plan.days.firstOrNull { it.isToday }?.list?.rows.orEmpty().filter { it.kind == RowKind.TASK }.map { it.title }

    private fun inbox(vm: ViewModel = vm()): List<String> = vm.sources.lists.flatMap { it.rows }.filter { it.kind == RowKind.TASK }.map { it.title }

    @Test
    fun theSystemShareSheetOffersTheShareTarget() {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "x")
        val targets = context().packageManager.queryIntentActivities(send, PackageManager.MATCH_DEFAULT_ONLY)
        assertTrue(
            "ShareActivity handles text/plain",
            targets.any { it.activityInfo.name == ShareActivity::class.java.name && it.activityInfo.packageName == context().packageName },
        )
    }

    @Test
    fun sharedTextBecomesATask() {
        val send =
            Intent(context(), ShareActivity::class.java)
                .setAction(Intent.ACTION_SEND)
                .setType("text/plain")
                .putExtra(Intent.EXTRA_TEXT, "Buy paint @today")
        ActivityScenario.launch<ShareActivity>(send).use {
            compose.awaitCore { todays(it) == listOf("Buy paint") }
        }
    }

    @Test
    fun aSharedLinkLandsInTheInboxWithItsSubject() {
        val send =
            Intent(context(), ShareActivity::class.java)
                .setAction(Intent.ACTION_SEND)
                .setType("text/plain")
                .putExtra(Intent.EXTRA_SUBJECT, "Read later")
                .putExtra(Intent.EXTRA_TEXT, "https://example.com/post")
        ActivityScenario.launch<ShareActivity>(send).use {
            compose.awaitCore { v -> v.sources.entries.isNotEmpty() }
            core().update(com.idanreed.iwilldo.shared.Event.Nav(com.idanreed.iwilldo.shared.NavEvent.SelectSource(com.idanreed.iwilldo.shared.Source.Inbox)))
            compose.awaitCore { inbox(it) == listOf("Read later https://example.com/post") }
        }
    }

    /** The dialog the widget's + opens: the core's capture editor with its preview. */
    @Test
    fun theCaptureDialogAddsATask() {
        ActivityScenario.launch(CaptureActivity::class.java).use { scenario ->
            compose.awaitTag("editor-field")
            compose.onNodeWithTag("editor-field").performTextInput("Call mum @today !r")
            compose.waitUntil(TIMEOUT_MS) { compose.exists("capture-preview") }
            compose.tap("editor-save")
            compose.awaitCore { todays(it) == listOf("Call mum") }
            compose.waitUntil(TIMEOUT_MS) { scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED }
        }
    }

    /** Text shared while the sheet is open is added at once, and the sheet keeps what was chosen. */
    @Test
    fun aShareLeavesAnOpenSheetAlone() {
        ActivityScenario.launch(CaptureActivity::class.java).use {
            compose.awaitTag("editor-field")
            compose.onNodeWithTag("editor-field").performTextInput("Water plants")
            compose.tap("when:Today")
            core().update(Event.Capture("Shared text @today"))
            compose.awaitCore { v -> todays(v) == listOf("Shared text") && v.editing != null }
            compose.tap("editor-save")
            compose.awaitCore { todays(it).toSet() == setOf("Shared text", "Water plants") }
        }
    }

    /** The Quick Settings tile, clicked through the system (`cmd statusbar click-tile`), opens the capture dialog. */
    @Test
    fun theQuickSettingsTileOpensTheCaptureDialog() {
        val tile = ComponentName(context(), CaptureTileService::class.java).flattenToString()
        shell("cmd statusbar add-tile $tile")
        try {
            // The tile binds once it is in the panel; then a click reaches the service.
            shell("cmd statusbar expand-settings")
            Thread.sleep(1_500)
            shell("cmd statusbar click-tile $tile")
            compose.awaitTag("editor-field", timeout = 20_000)
            compose.onNodeWithTag("editor-field").performTextInput("From the tile @today")
            compose.tap("editor-save")
            compose.awaitCore { todays(it) == listOf("From the tile") }
        } finally {
            shell("cmd statusbar remove-tile $tile")
            shell("cmd statusbar collapse")
        }
        assertEquals(listOf("From the tile"), todays())
    }

    private fun shell(command: String) {
        instrumentation.uiAutomation.executeShellCommand(command).use { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).readBytes()
        }
    }
}
