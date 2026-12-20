package com.idanreed.iwilldo

import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.Effect
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.HttpResponse
import com.idanreed.iwilldo.shared.HttpResult
import com.idanreed.iwilldo.shared.ListId
import com.idanreed.iwilldo.shared.Requests
import com.novi.serde.Bytes
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The generated Kotlin types speak the same bincode as the Rust core. The
 * byte fixtures are asserted on the Rust side too
 * (crates/ffi/tests/bridge.rs, `wire_format_fixtures`) and in Swift
 * (shells/ios/Tests/IWillDoKitTests/WireFormatTests.swift), so a drift on
 * any side fails a test. Change all three together.
 */
class WireFormatTest {
    private fun bytes(vararg b: Int) = ByteArray(b.size) { b[it].toByte() }

    @Test
    fun eventsEncodeAsVariantIndicesAndFields() {
        // Event::Start = 0, node u64
        assertArrayEquals(bytes(0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0), Event.Start(1uL).bincodeSerialize())
        // Event::Add = 1, ListId::Today = 1, title "a" (u64 length + UTF-8)
        assertArrayEquals(
            bytes(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 97),
            Event.Add(ListId.TODAY, "a").bincodeSerialize(),
        )
        // Event::Command = 3, CommandId::ToggleDone = 3
        assertArrayEquals(bytes(3, 0, 0, 0, 3, 0, 0, 0), Event.Command(CommandId.TOGGLEDONE).bincodeSerialize())
        // Event::Drag = 5, Inbox = 0, from_index u32 1, Today = 1, to_index u32 2
        assertArrayEquals(
            bytes(5, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0),
            Event.Drag(ListId.INBOX, 1u, ListId.TODAY, 2u).bincodeSerialize(),
        )
    }

    @Test
    fun httpResultEncodes() {
        // HttpResult::Ok = 0, status u16 200, no headers (u64 0), body "ok"
        assertArrayEquals(
            bytes(0, 0, 0, 0, 200, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 111, 107),
            HttpResult.Ok(HttpResponse(200u, emptyList(), Bytes("ok".toByteArray()))).bincodeSerialize(),
        )
    }

    @Test
    fun httpRequestBatchDecodes() {
        // Vec len 1 (u64), id 3 (u32), Effect::Http = 1, method "GET", url "u",
        // no headers, empty body.
        val wire =
            bytes(
                1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 71, 69, 84, 1, 0, 0, 0, 0, 0,
                0, 0, 117, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            )
        val requests = Requests.bincodeDeserialize(wire).value
        assertEquals(1, requests.size)
        assertEquals(3u, requests[0].id)
        val effect = requests[0].effect
        assertTrue("an Http effect: $effect", effect is Effect.Http)
        val http = (effect as Effect.Http).value
        assertEquals("GET", http.method)
        assertEquals("u", http.url)
        assertTrue(http.headers.isEmpty())
        assertEquals(0, http.body.content.size)
    }
}
