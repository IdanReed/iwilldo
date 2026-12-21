package com.idanreed.iwilldo

import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.effects.SessionStore
import com.idanreed.iwilldo.shared.AuthSession
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.SettingsEvent
import java.net.InetAddress
import java.net.ServerSocket
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The core's `Http` and `Platform::ListenEvents` performed by the Kotlin
 * shell (OkHttp) against a fake sync server this test runs on the device's
 * loopback. A debug build points the core at it (`SettingsEvent.SetServer`,
 * while signed out, so nothing ever goes to the real server); then a stored
 * session makes the next launch sign in: the core asks who the user is,
 * syncs (`POST /api/v1/sync` with the bearer), applies the answer through
 * the Rust store, and opens the live-update stream, whose hint the shell
 * hands back as `AppEvent.ServerHint`.
 */
@RunWith(AndroidJUnit4::class)
class HttpRoundTripTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun fresh() = freshDevice()

    @After fun clean() = freshDevice()

    private val space = "01900000-0000-7000-8000-0000000d0001"
    private val me = "01900000-0000-7000-8000-0000000d0002"

    /** Signed out: points the core at [base], then closes it (flushing the preference). */
    private fun pointAt(base: String) {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            compose.waitUntil(TIMEOUT_MS) { compose.exists("welcome") }
            scenario.onActivity {
                ViewModelProvider(it)[Core::class.java].update(
                    Event.Settings(SettingsEvent.SetServer(base, "$base/issuer/"))
                )
            }
            InstrumentationRegistry.getInstrumentation().waitForIdleSync()
        }
    }

    private fun session(base: String) =
        AuthSession(
            issuer = "$base/issuer/",
            clientId = "iwilldo",
            tokenEndpoint = "$base/token",
            accessToken = "device-token",
            refreshToken = "refresh",
            expiresAt = System.currentTimeMillis() + 3_600_000,
            subject = "sub-device",
            username = "idan",
            email = "idan@example.com",
        )

    private fun answer(request: LoopbackServer.Request): String =
        when (request.method to request.path) {
            "GET" to "/api/v1/me" ->
                LoopbackServer.json(
                    """{"profile":{"user":"$me","name":"Idan","email":"idan@example.com","color":null},"username":"idan"}"""
                )
            "POST" to "/api/v1/sync" ->
                LoopbackServer.json(
                    """{"server_id":"server-d","dataset_id":"dataset-d",""" +
                        """"spaces":[{"space":"$space","cursor":1,"changes":[]}],""" +
                        """"memberships":[{"id":"$space","name":"Device test","members":[{"user":"$me","role":"owner"}]}],""" +
                        """"profiles":[{"user":"$me","name":"Idan","email":"idan@example.com","color":null}],"agents":[]}"""
                )
            // One hint, then the stream ends (the core re-opens it later).
            "GET" to "/api/v1/events" ->
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n" +
                    "data: {\"space\":\"$space\",\"seq\":5}\n\n"
            else -> LoopbackServer.notFound
        }

    @Test
    fun aStoredSessionSyncsWithTheServerAndListensForHints() {
        LoopbackServer(::answer).use { server ->
            pointAt(server.base)
            SessionStore(context()).save(session(server.base))

            ActivityScenario.launch(MainActivity::class.java).use {
                compose.awaitText("space", "Device test")
                compose.awaitText("sync-status", "Synced just now")
            }

            val syncs = server.requests.filter { it.method == "POST" && it.path == "/api/v1/sync" }
            assertTrue("a sync request", syncs.isNotEmpty())
            for (sync in syncs) assertEquals("Bearer device-token", sync.header("Authorization"))
            assertTrue("the body is the sync request", syncs[0].body.contains("\"api_version\":1"))
            assertTrue("who am I", server.requests.any { it.path == "/api/v1/me" })
            val events = server.requests.filter { it.path == "/api/v1/events" }
            assertTrue("the live-update stream was opened", events.isNotEmpty())
            assertEquals("Bearer device-token", events[0].header("Authorization"))
            assertEquals("text/event-stream", events[0].header("Accept"))
        }
    }

    @Test
    fun anUnreachableServerIsShownAsOffline() {
        // A port nothing listens on: bind one, then close it.
        val port = ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { it.localPort }
        val base = "http://127.0.0.1:$port"
        pointAt(base)
        SessionStore(context()).save(session(base))
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.waitUntil(TIMEOUT_MS) { compose.texts("sync-status").any { it.startsWith("Offline") } }
        }
    }
}
