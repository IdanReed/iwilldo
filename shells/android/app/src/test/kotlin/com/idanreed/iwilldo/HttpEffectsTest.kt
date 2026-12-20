package com.idanreed.iwilldo

import com.idanreed.iwilldo.effects.HttpEffects
import com.idanreed.iwilldo.shared.HttpHeader
import com.idanreed.iwilldo.shared.HttpRequest
import com.novi.serde.Bytes
import okio.Buffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

/** How crux_http's request maps onto OkHttp (no network). */
class HttpEffectsTest {
    private fun request(
        url: String,
        method: String = "GET",
        headers: List<HttpHeader> = emptyList(),
        body: ByteArray = ByteArray(0),
    ) = HttpRequest(method, url, headers, Bytes(body))

    @Test
    fun aGetCarriesItsHeadersAndNoBody() {
        val built =
            HttpEffects.build(
                request(
                    "https://example.com/api/health",
                    headers = listOf(HttpHeader("Accept", "text/plain"), HttpHeader("X-A", "1"), HttpHeader("X-A", "2")),
                ),
                allowCleartext = false,
            )
        assertEquals("GET", built.method)
        assertEquals("https://example.com/api/health", built.url.toString())
        assertEquals("text/plain", built.header("Accept"))
        assertEquals(listOf("1", "2"), built.headers("X-A"))
        assertNull(built.body)
    }

    @Test
    fun aPostCarriesItsBody() {
        val built =
            HttpEffects.build(
                request(
                    "https://example.com/x",
                    method = "post",
                    headers = listOf(HttpHeader("Content-Type", "application/json")),
                    body = "{}".toByteArray(),
                ),
                allowCleartext = false,
            )
        assertEquals("POST", built.method)
        val buffer = Buffer()
        built.body!!.writeTo(buffer)
        assertEquals("{}", buffer.readUtf8())
        assertEquals("application/json", built.body!!.contentType().toString())
    }

    @Test
    fun plainHttpOnlyWhenAllowed() {
        assertThrows(IllegalArgumentException::class.java) {
            HttpEffects.build(request("http://127.0.0.1:8080/api/health"), allowCleartext = false)
        }
        val built = HttpEffects.build(request("http://127.0.0.1:8080/api/health"), allowCleartext = true)
        assertEquals("http://127.0.0.1:8080/api/health", built.url.toString())
    }

    @Test
    fun aMalformedUrlIsRefused() {
        assertThrows(IllegalArgumentException::class.java) {
            HttpEffects.build(request("not a url"), allowCleartext = true)
        }
    }
}
