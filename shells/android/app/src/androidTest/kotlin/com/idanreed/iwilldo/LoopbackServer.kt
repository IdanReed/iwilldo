package com.idanreed.iwilldo

import java.io.BufferedInputStream
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

/**
 * A raw HTTP/1.1 server on the device's loopback, one thread per connection,
 * `Connection: close` on every answer. [respond] maps a request to the raw
 * answer (status line, headers and body). Every request is recorded.
 */
class LoopbackServer(private val respond: (Request) -> String) : AutoCloseable {
    data class Request(val method: String, val path: String, val headers: Map<String, String>, val body: String) {
        fun header(name: String): String? = headers[name.lowercase()]
    }

    private val socket = ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"))
    val port: Int = socket.localPort
    val base: String = "http://127.0.0.1:$port"
    val requests = CopyOnWriteArrayList<Request>()

    init {
        thread(name = "loopback-server", isDaemon = true) {
            while (!socket.isClosed) {
                val connection = runCatching { socket.accept() }.getOrNull() ?: break
                thread(name = "loopback-connection", isDaemon = true) { serve(connection) }
            }
        }
    }

    private fun serve(connection: Socket) {
        connection.use { s ->
            val input = BufferedInputStream(s.getInputStream())
            val requestLine = input.line() ?: return
            val (method, path) = requestLine.split(" ").let { it[0] to it[1] }
            val headers = HashMap<String, String>()
            while (true) {
                val line = input.line() ?: return
                if (line.isEmpty()) break
                val colon = line.indexOf(':')
                if (colon > 0) headers[line.substring(0, colon).trim().lowercase()] = line.substring(colon + 1).trim()
            }
            val length = headers["content-length"]?.toIntOrNull() ?: 0
            val body = ByteArray(length)
            var read = 0
            while (read < length) {
                val n = input.read(body, read, length - read)
                if (n < 0) break
                read += n
            }
            val request = Request(method, path, headers, String(body, 0, read))
            requests += request
            s.getOutputStream().apply {
                write(respond(request).toByteArray())
                flush()
            }
        }
    }

    override fun close() {
        socket.close()
    }

    companion object {
        /** A complete answer with a body. */
        fun answer(status: String, contentType: String, body: String): String {
            val bytes = body.toByteArray()
            return "HTTP/1.1 $status\r\nContent-Type: $contentType\r\nContent-Length: ${bytes.size}\r\n" +
                "Connection: close\r\n\r\n$body"
        }

        fun json(body: String) = answer("200 OK", "application/json", body)

        val notFound = answer("404 Not Found", "text/plain", "not found")

        private fun InputStream.line(): String? {
            val out = StringBuilder()
            while (true) {
                val c = read()
                if (c < 0) return if (out.isEmpty()) null else out.toString()
                if (c == '\n'.code) return out.toString().removeSuffix("\r")
                out.append(c.toChar())
            }
        }
    }
}
