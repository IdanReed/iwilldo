package com.idanreed.iwilldo

import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The core's one `Http` call, performed by the Kotlin shell (OkHttp) against
 * a raw socket server this test runs on the device's loopback: the core asks
 * for `GET {base}/api/health`, the shell performs it and resolves the
 * request, and the view model's `server` text shows the answer.
 */
@RunWith(AndroidJUnit4::class)
class HttpRoundTripTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before
    fun freshDatabase() = deleteDatabase()

    @Test
    fun checkServerShowsTheHealthAnswer() {
        ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
            server.soTimeout = TIMEOUT_MS.toInt()
            val requestLine = AtomicReference<String?>()
            val answered =
                thread(name = "health-server") {
                    server.accept().use { socket ->
                        val reader = socket.getInputStream().bufferedReader()
                        requestLine.set(reader.readLine())
                        // Skip the headers.
                        while (!reader.readLine().isNullOrEmpty()) {}
                        val out = socket.getOutputStream()
                        out.write(
                            ("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 3\r\n" +
                                    "Connection: close\r\n\r\nok\n")
                                .toByteArray()
                        )
                        out.flush()
                    }
                }

            ActivityScenario.launch(MainActivity::class.java).use {
                compose.onNodeWithTag("server-url").performTextInput("http://127.0.0.1:${server.localPort}")
                compose.onNodeWithTag("check-server").performClick()
                compose.awaitText("server-status", "ok: ok")
            }
            answered.join(TimeUnit.SECONDS.toMillis(5))
            assertEquals("GET /api/health HTTP/1.1", requestLine.get())
        }
    }

    @Test
    fun aRefusedConnectionIsShownAsAnError() {
        // A port nothing listens on: bind one, then close it.
        val port = ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { it.localPort }
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("server-url").performTextInput("http://127.0.0.1:$port")
            compose.onNodeWithTag("check-server").performClick()
            compose.waitUntil(TIMEOUT_MS) { compose.texts("server-status").any { it.startsWith("error:") } }
        }
    }
}
