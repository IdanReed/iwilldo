package com.idanreed.iwilldo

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
import java.io.File

/** Long enough for an emulator under load; a pass takes milliseconds. */
const val TIMEOUT_MS = 10_000L

/** Deletes the app's database (and its WAL files) so a test starts empty. */
fun deleteDatabase() {
    val context = InstrumentationRegistry.getInstrumentation().targetContext
    val db = File(Core.databasePath(context))
    for (suffix in listOf("", "-wal", "-shm", "-journal")) File(db.path + suffix).delete()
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

/** Types [title] into the new-task field and taps Add; waits for the row. */
fun ComposeTestRule.addTask(title: String) {
    onNodeWithTag("new-task").performTextInput(title)
    onNodeWithTag("add").performClick()
    awaitTask(title, done = false)
}
