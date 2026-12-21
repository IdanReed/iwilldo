package com.idanreed.iwilldo.effects

import com.idanreed.iwilldo.BuildConfig
import java.io.IOException
import java.util.concurrent.TimeUnit
import okhttp3.Call
import okhttp3.Callback
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response

/**
 * `Platform::ListenEvents` / `StopEvents`: the server's live-update stream
 * (`GET /api/v1/events`, server-sent events). Each `data: {"space","seq"}`
 * line becomes a [Hint] for the core (`AppEvent.ServerHint`); the core
 * decides whether to sync. One stream at a time: a new `listen` (sent after
 * every token refresh) replaces the old one. When the stream ends or fails
 * nothing is retried here; the core re-issues `ListenEvents` on foreground
 * and after the next refresh.
 *
 * [onHint] is called on an OkHttp thread.
 */
class ServerEvents(
    client: OkHttpClient,
    private val allowCleartext: Boolean = BuildConfig.DEBUG,
    private val onHint: (Hint) -> Unit,
) {
    data class Hint(val space: String, val seq: ULong)

    // No read timeout: the stream stays open while the app is in front.
    private val streaming = client.newBuilder().readTimeout(0, TimeUnit.MILLISECONDS).build()

    private var call: Call? = null

    @Synchronized
    fun listen(url: String, bearer: String) {
        stop()
        val parsed = url.toHttpUrlOrNull() ?: return
        if (!parsed.isHttps && !allowCleartext) return
        val request =
            Request.Builder()
                .url(parsed)
                .header("Authorization", "Bearer $bearer")
                .header("Accept", "text/event-stream")
                .build()
        val next = streaming.newCall(request)
        call = next
        next.enqueue(
            object : Callback {
                override fun onFailure(call: Call, e: IOException) {}

                override fun onResponse(call: Call, response: Response) {
                    response.use {
                        if (!it.isSuccessful) return
                        val source = it.body.source()
                        try {
                            while (!call.isCanceled()) {
                                val line = source.readUtf8Line() ?: break
                                parseHint(line)?.let(onHint)
                            }
                        } catch (e: IOException) {
                            // Cancelled or dropped: the core re-opens it.
                        }
                    }
                }
            }
        )
    }

    @Synchronized
    fun stop() {
        call?.cancel()
        call = null
    }

    companion object {
        private val SPACE = Regex("\"space\"\\s*:\\s*\"([^\"]*)\"")
        private val SEQ = Regex("\"seq\"\\s*:\\s*(\\d+)")

        /** A hint from one line of the stream, or null for any other line. */
        fun parseHint(line: String): Hint? {
            if (!line.startsWith("data:")) return null
            val json = line.removePrefix("data:")
            val space = SPACE.find(json)?.groupValues?.get(1) ?: return null
            val seq = SEQ.find(json)?.groupValues?.get(1)?.toULongOrNull() ?: return null
            return Hint(space, seq)
        }
    }
}
