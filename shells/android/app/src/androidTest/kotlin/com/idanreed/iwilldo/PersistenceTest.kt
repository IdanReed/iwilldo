package com.idanreed.iwilldo

import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.SettingsEvent
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End to end on a device: Compose → Kotlin bridge → BoltFFI/JNI → Crux core
 * → EffectRouter → the Rust store worker (`DeviceStore`, rusqlite), and back.
 * Tasks captured and toggled in the UI are still there, with their done
 * state, after a configuration change (same Rust core) and after the
 * process's core is closed and a new one opened on the same file (a
 * relaunch), where they can only come from SQLite.
 */
@RunWith(AndroidJUnit4::class)
class PersistenceTest {
    @get:Rule val compose = createEmptyComposeRule()

    @get:Rule val failures = FailureShots()

    @After fun clean() = freshDevice()

    @Test
    fun tasksSurviveRecreationAndRelaunch() {
        freshDevice(seed = true)
        val coresBefore = Core.opened.get()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            compose.awaitText("space", "Personal")
            compose.showInbox()
            compose.addTask("Buy milk")
            compose.addTask("Call mum")
            compose.tap("check:Call mum")
            compose.awaitTask("Call mum", done = true)

            // Configuration change: the same Rust core, re-rendered.
            scenario.recreate()
            compose.awaitTask("Buy milk", done = false)
            compose.awaitTask("Call mum", done = true)
            assertEquals("recreate() keeps the core", coresBefore, Core.opened.get())
        }

        // A relaunch: closing the core flushes its writes, and the new core's
        // only source for the tasks is the SQLite file.
        relaunchProcess()
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.showInbox()
            compose.awaitTask("Buy milk", done = false)
            compose.awaitTask("Call mum", done = true)
            assertEquals("a relaunch opens a new core", coresBefore + 1, Core.opened.get())

            // And it keeps working: toggle back, relaunch once more.
            compose.tap("check:Call mum")
            compose.awaitTask("Call mum", done = false)
        }

        relaunchProcess()
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.showInbox()
            compose.awaitTask("Buy milk", done = false)
            compose.awaitTask("Call mum", done = false)
        }
    }

    /**
     * A fresh device welcomes and asks to sign in. The sign-in runs against a
     * local address nothing answers on (a debug build's server override), so
     * the browser leg fails at discovery and the core says why; nothing
     * reaches a real server.
     */
    @Test
    fun aFreshDeviceWelcomesAndAsksToSignIn() {
        freshDevice()
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.awaitTag("welcome")
            core().update(Event.Settings(SettingsEvent.SetServer("http://127.0.0.1:9", "http://127.0.0.1:9/application/o/iwilldo/")))
            compose.tap("sign-in")
            compose.waitUntil(TIMEOUT_MS) { compose.texts("toast-message").any { it.startsWith("Couldn't sign in") } }
        }
    }
}
