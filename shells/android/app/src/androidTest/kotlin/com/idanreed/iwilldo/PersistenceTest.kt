package com.idanreed.iwilldo

import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.idanreed.iwilldo.core.Core
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End to end on a device: Compose → Kotlin bridge → BoltFFI/JNI → Crux core
 * → EffectRouter → the Rust store worker (rusqlite), and back. Tasks added
 * and toggled in the UI are still there, with their done state, after a
 * configuration change (same Rust core) and after closing and relaunching
 * the activity, where a new Rust core can only have them from SQLite.
 */
@RunWith(AndroidJUnit4::class)
class PersistenceTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before
    fun freshDatabase() = deleteDatabase()

    @Test
    fun tasksSurviveRecreationAndRelaunch() {
        val coresBefore = Core.opened.get()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            compose.addTask("Buy milk")
            compose.addTask("Call mum")
            compose.onNodeWithTag("task:Call mum").performClick()
            compose.awaitTask("Call mum", done = true)

            // Configuration change: the same Rust core, re-rendered.
            scenario.recreate()
            compose.awaitTask("Buy milk", done = false)
            compose.awaitTask("Call mum", done = true)
            assertEquals("recreate() keeps the core", coresBefore + 1, Core.opened.get())
        }

        // Closing finished the activity: its Core was cleared, which dropped
        // the Rust core after flushing its writes. A new launch opens a new
        // core whose only source for the tasks is the SQLite file.
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.awaitTask("Buy milk", done = false)
            compose.awaitTask("Call mum", done = true)
            assertEquals("a relaunch opens a new core", coresBefore + 2, Core.opened.get())

            // And it keeps working: toggle back, relaunch once more.
            compose.onNodeWithTag("task:Call mum").performClick()
            compose.awaitTask("Call mum", done = false)
        }

        ActivityScenario.launch(MainActivity::class.java).use {
            compose.awaitTask("Buy milk", done = false)
            compose.awaitTask("Call mum", done = false)
        }
    }
}
