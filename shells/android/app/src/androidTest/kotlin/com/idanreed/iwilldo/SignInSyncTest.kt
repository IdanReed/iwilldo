package com.idanreed.iwilldo

import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.idanreed.iwilldo.effects.AppAuthSignIn
import com.idanreed.iwilldo.shared.AccountVm
import com.idanreed.iwilldo.shared.OverlayVm
import com.idanreed.iwilldo.shared.SyncState
import org.junit.After
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Sign-in and sync against a local dev-oidc + iwilldo-server (PLAN §4):
 * Authorization Code + PKCE through AppAuth with the custom-scheme redirect,
 * the token exchange, the session in the Keystore, the first sync (which
 * creates the user's "Personal" space), then a task created here reaches
 * the server. `nix run .#android-test-e2e` starts the backend, forwards its
 * ports with `adb reverse`, passes `devOidcIssuer` and `syncServer`, and
 * afterwards checks the server holds the task.
 *
 * The server and issuer are set through a debug build's Settings (PLAN §4's
 * override). The browser leg runs in the test APK's stand-in browser
 * (`e2e/TestBrowserActivity`, picked through the debug-only test browser):
 * dev-oidc answers the authorize request for `login_hint=alice` with an
 * immediate redirect, which it hands to AppAuth's redirect receiver.
 */
@RunWith(AndroidJUnit4::class)
class SignInSyncTest {
    @get:Rule val compose = createEmptyComposeRule()

    @get:Rule val failures = FailureShots()

    private val args = InstrumentationRegistry.getArguments()
    private val issuer: String? = args.getString("devOidcIssuer")
    private val server: String? = args.getString("syncServer")
    private var scenario: ActivityScenario<MainActivity>? = null

    @Before
    fun launch() {
        assumeTrue("needs devOidcIssuer and syncServer (nix run .#android-test-e2e)", issuer != null && server != null)
        freshDevice()
        app.signIn.testBrowser =
            AppAuthSignIn.TestBrowser(loginHint = "alice", browserPackage = InstrumentationRegistry.getInstrumentation().context.packageName)
        scenario = ActivityScenario.launch(MainActivity::class.java)
    }

    @After
    fun close() {
        scenario?.close()
        if (issuer != null) {
            app.signIn.testBrowser = null
            freshDevice()
        }
    }

    private fun settings() = (vm().overlay as? OverlayVm.Settings)?.value

    @Test
    fun signsInCreatesATaskAndSyncsIt() {
        compose.tap("welcome-settings")
        compose.awaitTag("server-url")
        compose.onNodeWithTag("server-url").performScrollTo().performTextClearance()
        compose.onNodeWithTag("server-url").performTextInput(server!!)
        compose.onNodeWithTag("server-issuer").performScrollTo().performTextClearance()
        compose.onNodeWithTag("server-issuer").performTextInput(issuer!!)
        compose.onNodeWithTag("server-save", useUnmergedTree = true).performScrollTo()
        compose.tap("server-save")
        compose.awaitCore { settings()?.serverUrl == server && settings()?.issuer == issuer }

        compose.onNodeWithTag("sign-in", useUnmergedTree = true).performScrollTo()
        compose.tap("sign-in")
        compose.awaitCore(timeout = 30_000) { settings()?.account is AccountVm.SignedIn }
        compose.tap("overlay-back")

        // The first sync gives a user with no spaces "Personal".
        compose.awaitCore(timeout = 30_000) { it.space?.name == "Personal" && it.plan.days.isNotEmpty() }
        compose.addTask("Synced from Android @today", title = "Synced from Android")
        // The edit syncs after the 2 s debounce: nothing pending, no error.
        compose.awaitCore(timeout = 30_000) { it.sync.state == SyncState.IDLE && it.sync.pending == 0u && it.sync.label.startsWith("Synced") }
    }
}
