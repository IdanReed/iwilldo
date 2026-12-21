package com.idanreed.iwilldo

import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.rules.TestWatcher
import org.junit.runner.Description

/**
 * Diagnostics for failed waits: names the running test, and [shot]
 * captures the screen (`screencap`) to
 * `/data/local/tmp/iwilldo-failures/<class>.<test>-<n>.png` and logs the
 * core's view model summary, at the moment a wait times out (before
 * `@After` closes the activity). `nix run .#android-test-e2e` pulls the
 * images into its log directory. It never changes a result.
 */
class FailureShots : TestWatcher() {
    override fun starting(description: Description) {
        current = "${description.testClass.simpleName}.${description.methodName}"
        count = 0
    }

    companion object {
        const val DIR = "/data/local/tmp/iwilldo-failures"

        @Volatile
        private var current = "test"

        @Volatile
        private var count = 0

        fun shot(what: String) {
            val name = "$current-${count++}"
            runCatching {
                val ui = InstrumentationRegistry.getInstrumentation().uiAutomation
                for (command in listOf("mkdir -p $DIR", "screencap -p $DIR/$name.png")) {
                    ui.executeShellCommand(command).use { fd -> android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).readBytes() }
                }
            }
            runCatching {
                val vm = vm()
                Log.e(
                    "FailureShots",
                    "$name ($what): phase=${vm.phase} tab=${vm.layout.mobileTab} select=${vm.layout.selectMode} " +
                        "detail=${vm.layout.detailVisible} editing=${vm.editing?.kind} dialog=${vm.dialog?.javaClass?.simpleName} " +
                        "overlay=${vm.overlay?.javaClass?.simpleName} selection=${vm.selection.count} toast=${vm.toast?.message}",
                )
            }
        }
    }
}
