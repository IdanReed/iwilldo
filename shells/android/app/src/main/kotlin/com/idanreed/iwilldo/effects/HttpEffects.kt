package com.idanreed.iwilldo.effects

import com.idanreed.iwilldo.BuildConfig
import com.idanreed.iwilldo.shared.HttpError
import com.idanreed.iwilldo.shared.HttpHeader
import com.idanreed.iwilldo.shared.HttpRequest
import com.idanreed.iwilldo.shared.HttpResponse
import com.idanreed.iwilldo.shared.HttpResult
import com.novi.serde.Bytes
import java.io.IOException
import java.io.InterruptedIOException
import java.net.SocketTimeoutException
import java.util.concurrent.TimeUnit
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Headers
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response

/**
 * crux_http requests over OkHttp (Idid's handler). Every response, whatever
 * its status, is `HttpResult.Ok`: the core reads the status itself. Only
 * transport failures are `Err`.
 *
 * A release build never makes a plain-HTTP attempt: an `http://` request is
 * an `Err(Url)` before it reaches OkHttp, and the release network security
 * config forbids cleartext as well.
 */
class HttpEffects(
    private val client: OkHttpClient = defaultClient(),
    /** Send `http://` requests: debug builds only (local test and dev servers). */
    private val allowCleartext: Boolean = BuildConfig.DEBUG,
) {
    /** Performs [op] on OkHttp's threads; [resolve] gets the bincode `HttpResult`. */
    fun handle(op: HttpRequest, resolve: (ByteArray) -> Unit) {
        val request =
            try {
                build(op, allowCleartext)
            } catch (e: IllegalArgumentException) {
                resolve(HttpResult.Err(HttpError.Url(e.message ?: op.url)).bincodeSerialize())
                return
            }
        client.newCall(request).enqueue(
            object : Callback {
                override fun onFailure(call: Call, e: IOException) {
                    val error =
                        when (e) {
                            is SocketTimeoutException -> HttpError.Timeout
                            is InterruptedIOException -> HttpError.Timeout
                            else -> HttpError.Io(e.message ?: e.javaClass.simpleName)
                        }
                    resolve(HttpResult.Err(error).bincodeSerialize())
                }

                override fun onResponse(call: Call, response: Response) {
                    val result =
                        try {
                            response.use { HttpResult.Ok(toResponse(it)) }
                        } catch (e: IOException) {
                            HttpResult.Err(HttpError.Io(e.message ?: e.javaClass.simpleName))
                        }
                    resolve(result.bincodeSerialize())
                }
            },
        )
    }

    companion object {
        private val BODY_METHODS = setOf("POST", "PUT", "PATCH")

        private val shared by lazy {
            OkHttpClient.Builder()
                .connectTimeout(15, TimeUnit.SECONDS)
                .readTimeout(30, TimeUnit.SECONDS)
                .writeTimeout(30, TimeUnit.SECONDS)
                .followRedirects(false)
                .build()
        }

        /**
         * The process's client (one connection pool). The 30 s timeouts are
         * the core's request timeout: a hung request would block its sync
         * round (docs/core.md, Effects).
         */
        fun defaultClient(): OkHttpClient = shared

        /** Throws `IllegalArgumentException` for a malformed URL, or `http://` unless [allowCleartext]. */
        fun build(op: HttpRequest, allowCleartext: Boolean): Request {
            val url = op.url.toHttpUrl()
            require(url.isHttps || allowCleartext) { "plain HTTP is allowed in debug builds only: ${op.url}" }
            val headers = Headers.Builder()
            for (h in op.headers) headers.add(h.name, h.value)
            val built = headers.build()
            val method = op.method.uppercase()
            val content = op.body.content
            val body =
                when {
                    content.isNotEmpty() -> content.toRequestBody(built["Content-Type"]?.toMediaTypeOrNull())
                    method in BODY_METHODS -> ByteArray(0).toRequestBody(null)
                    else -> null
                }
            return Request.Builder().url(url).headers(built).method(method, body).build()
        }

        fun toResponse(response: Response): HttpResponse =
            HttpResponse(
                status = response.code.toUShort(),
                headers = response.headers.map { (name, value) -> HttpHeader(name, value) },
                body = Bytes(response.body.bytes()),
            )
    }
}
