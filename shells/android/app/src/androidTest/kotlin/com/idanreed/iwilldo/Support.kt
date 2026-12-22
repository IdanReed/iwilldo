package com.idanreed.iwilldo

import android.content.Context
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.effects.SessionStore
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.shared.seedLocalSpace
import com.idanreed.iwilldo.widget.WidgetStore
import java.io.File
import org.junit.Assert.assertTrue

/** Long enough for an emulator under load; a pass takes milliseconds. */
const val TIMEOUT_MS = 10_000L

fun context(): Context = InstrumentationRegistry.getInstrumentation().targetContext

/** The app under test (instrumented tests run in its process). */
val app: IWillDoApp
    get() = context().applicationContext as IWillDoApp

/** The process's core (it outlives activities). */
fun core(): Core = app.core

/** The core's current view model. */
fun vm(): ViewModel = core().view.value

fun onMain(block: () -> Unit) = InstrumentationRegistry.getInstrumentation().runOnMainSync(block)

/**
 * A device as after a fresh install: the process's core is closed (its
 * writes flushed), the replica (database and WAL files), the exports, the
 * stored session and the widget's data are deleted, and a new core starts.
 * The session matters: a leftover one would make the next core sync with
 * the default server. With [seed], the replica gets one local space,
 * "Personal" (iwilldo-ffi's `seed_local_space`: what a first sync would
 * write), so tasks can be added without a server.
 */
fun freshDevice(seed: Boolean = false, whileClosed: () -> Unit = {}) {
    onMain {
        app.restartCore {
            val db = File(Core.databasePath(context()))
            for (suffix in listOf("", "-wal", "-shm", "-journal")) File(db.path + suffix).delete()
            File(Core.filesDir(context())).listFiles()?.filter { it.name.startsWith("iwilldo-unsynced") }?.forEach { it.delete() }
            File(Core.filesDir(context()), "widget").deleteRecursively()
            WidgetStore.forgetCached()
            SessionStore(context()).clear()
            if (seed) {
                val space = seedLocalSpace(Core.databasePath(context()), "Personal")
                assertTrue("the space is seeded", space.isNotEmpty())
            }
            whileClosed()
        }
    }
}

/** Closes the core (flushing its writes) and opens a new one on the same files: a relaunched process. */
fun relaunchProcess(whileClosed: () -> Unit = {}) = onMain { app.restartCore(whileClosed) }

/** [waitUntil], with a screen capture ([FailureShots]) when it times out. */
fun ComposeTestRule.waitOrShot(what: String, timeout: Long = TIMEOUT_MS, condition: () -> Boolean) {
    try {
        waitUntil(timeout, condition)
    } catch (e: Throwable) {
        FailureShots.shot(what)
        throw AssertionError("timed out waiting for $what", e)
    }
}

/** Waits until [condition] holds for the core's view model. */
fun ComposeTestRule.awaitCore(timeout: Long = TIMEOUT_MS, condition: (ViewModel) -> Boolean) {
    waitOrShot("the core's view model", timeout) { condition(vm()) }
}

/** Waits until the task row titled [title] exists and its checkbox is (not) ticked. */
fun ComposeTestRule.awaitTask(title: String, done: Boolean) {
    val want = if (done) ToggleableState.On else ToggleableState.Off
    waitUntil(TIMEOUT_MS) {
        onAllNodesWithTag("check:$title", useUnmergedTree = true).fetchSemanticsNodes().any {
            it.config.getOrNull(SemanticsProperties.ToggleableState) == want
        }
    }
}

/** The texts of the nodes tagged [tag]. */
fun ComposeTestRule.texts(tag: String): List<String> =
    onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().mapNotNull { node ->
        node.config.getOrNull(SemanticsProperties.Text)?.joinToString("") { it.text }
    }

/** Waits until the node tagged [tag] shows exactly [text]. */
fun ComposeTestRule.awaitText(tag: String, text: String) {
    waitUntil(TIMEOUT_MS) { texts(tag).contains(text) }
}

/**
 * Whether a node tagged [tag] is shown. With no Compose window up yet (an
 * activity a system UI action is still starting: the QS tile's capture
 * dialog under load) it isn't, rather than an error, so [awaitTag] waits for it.
 */
fun ComposeTestRule.exists(tag: String): Boolean =
    try {
        onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
    } catch (e: IllegalStateException) {
        if (e.message?.startsWith("No compose hierarchies found") == true) false else throw e
    }

fun ComposeTestRule.awaitTag(tag: String, timeout: Long = TIMEOUT_MS) = waitOrShot("a node tagged $tag", timeout) { exists(tag) }

/** Taps the node tagged [tag], scrolled into view first when it is in a scrolling container. */
fun ComposeTestRule.tap(tag: String) {
    awaitTag(tag)
    runCatching { onNodeWithTag(tag, useUnmergedTree = true).performScrollTo() }
    onNodeWithTag(tag, useUnmergedTree = true).performClick()
    waitForIdle()
}

/** Waits until the sources drawer has closed (a tap during its animation lands on the scrim). */
fun ComposeTestRule.awaitDrawerClosed() {
    waitOrShot("the drawer to close") {
        onAllNodesWithTag("entries", useUnmergedTree = true).fetchSemanticsNodes().none { node ->
            node.layoutInfo.isPlaced && node.boundsInRoot.right > 1f
        }
    }
}

/** Shows the Inbox source on the Sources tab (where plain captures land): the tab opens on the sources. */
fun ComposeTestRule.showInbox() {
    tap("tab:sources")
    tap("entry:Inbox")
    awaitText("source-title", "Inbox")
    awaitDrawerClosed()
}

/** Quick add (the + button, the core's capture editor): types [line] and adds it; waits for the row. */
fun ComposeTestRule.addTask(line: String, title: String = line) {
    tap("add")
    awaitTag("editor-field")
    onNodeWithTag("editor-field").performTextInput(line)
    tap("editor-save")
    waitUntil(TIMEOUT_MS) { !exists("editor") }
    awaitTask(title, done = false)
}
