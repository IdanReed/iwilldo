package com.idanreed.iwilldo

import android.content.Context
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.effects.SessionStore
import com.idanreed.iwilldo.shared.seedLocalSpace
import java.io.File
import org.junit.Assert.assertTrue

/** Long enough for an emulator under load; a pass takes milliseconds. */
const val TIMEOUT_MS = 10_000L

fun context(): Context = InstrumentationRegistry.getInstrumentation().targetContext

/**
 * A device as after a fresh install: no replica (the database and its WAL
 * files deleted), no exports, and no stored session. The session matters: a
 * leftover one would make the next core sync with the default server.
 */
fun freshDevice() {
    val db = File(Core.databasePath(context()))
    for (suffix in listOf("", "-wal", "-shm", "-journal")) File(db.path + suffix).delete()
    File(Core.filesDir(context())).listFiles()?.filter { it.name.startsWith("iwilldo-unsynced") }?.forEach { it.delete() }
    SessionStore(context()).clear()
}

/**
 * Gives the fresh replica one local space, "Personal" (iwilldo-ffi's
 * `seed_local_space`: what a first sync would write), so tasks can be added
 * without a server. Call it before a core opens the file.
 */
fun seedSpace() {
    val space = seedLocalSpace(Core.databasePath(context()), "Personal")
    assertTrue("the space is seeded", space.isNotEmpty())
}

/** Waits until the task row titled [title] exists and is (not) done. */
fun ComposeTestRule.awaitTask(title: String, done: Boolean) {
    val want = if (done) ToggleableState.On else ToggleableState.Off
    waitUntil(TIMEOUT_MS) {
        onAllNodesWithTag("task:$title").fetchSemanticsNodes().any {
            it.config.getOrNull(SemanticsProperties.ToggleableState) == want
        }
    }
}

/** The texts of the nodes tagged [tag]. */
fun ComposeTestRule.texts(tag: String): List<String> =
    onAllNodesWithTag(tag).fetchSemanticsNodes().mapNotNull { node ->
        node.config.getOrNull(SemanticsProperties.Text)?.joinToString("") { it.text }
    }

/** Waits until the node tagged [tag] shows exactly [text]. */
fun ComposeTestRule.awaitText(tag: String, text: String) {
    waitUntil(TIMEOUT_MS) { texts(tag).contains(text) }
}

fun ComposeTestRule.exists(tag: String): Boolean = onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

/** Shows the Inbox source (where plain captures land). */
fun ComposeTestRule.showInbox() {
    waitUntil(TIMEOUT_MS) { exists("source:Inbox") }
    onNodeWithTag("source:Inbox").performClick()
}

/** Types [title] into the quick-capture line and taps Add; waits for the row. */
fun ComposeTestRule.addTask(title: String) {
    onNodeWithTag("capture").performTextInput(title)
    onNodeWithTag("add").performClick()
    awaitTask(title, done = false)
}
