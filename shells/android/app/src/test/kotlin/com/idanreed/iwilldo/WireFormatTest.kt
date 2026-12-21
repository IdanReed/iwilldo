package com.idanreed.iwilldo

import com.idanreed.iwilldo.shared.AppEvent
import com.idanreed.iwilldo.shared.AuthResult
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.Effect
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.HttpResponse
import com.idanreed.iwilldo.shared.HttpResult
import com.idanreed.iwilldo.shared.ItemRef
import com.idanreed.iwilldo.shared.ListRef
import com.idanreed.iwilldo.shared.PlatformOperation
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.Requests
import com.idanreed.iwilldo.shared.RowRef
import com.idanreed.iwilldo.shared.TimeOperation
import com.idanreed.iwilldo.shared.TimeResult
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
        // Event::App = 0, AppEvent::Foreground = 1
        assertArrayEquals(bytes(0, 0, 0, 0, 1, 0, 0, 0), Event.App(AppEvent.Foreground).bincodeSerialize())
        // Event::Command = 1, CommandId::ToggleDone = 19
        assertArrayEquals(bytes(1, 0, 0, 0, 19, 0, 0, 0), Event.Command(CommandId.TOGGLEDONE).bincodeSerialize())
        // Event::Capture = 7, text "a" (u64 length + UTF-8)
        assertArrayEquals(bytes(7, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 97), Event.Capture("a").bincodeSerialize())
    }

    @Test
    fun aDropNamesItsRowsAndTarget() {
        // Event::Pointer = 2, PointerEvent::Drop = 3, one row (Day "d", Task
        // "t"), DropAt::Row = 0 (Day "d", Task "u"), Edge::Bottom = 1.
        val drop =
            Event.Pointer(
                PointerEvent.Drop(
                    listOf(RowRef(ListRef.Day("d"), ItemRef.Task("t"))),
                    DropAt.Row(RowRef(ListRef.Day("d"), ItemRef.Task("u")), Edge.BOTTOM),
                )
            )
        assertArrayEquals(
            bytes(
                2, 0, 0, 0, 3, 0, 0, 0,
                1, 0, 0, 0, 0, 0, 0, 0,
                1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 100,
                0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 116,
                0, 0, 0, 0,
                1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 100,
                0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 117,
                1, 0, 0, 0,
            ),
            drop.bincodeSerialize(),
        )
    }

    @Test
    fun outputsEncode() {
        // TimeResult::Now = 0, epoch_ms i64 1, utc_offset_ms i64 -1
        assertArrayEquals(
            bytes(0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255),
            TimeResult.Now(1, -1).bincodeSerialize(),
        )
        // AuthResult::None = 1
        assertArrayEquals(bytes(1, 0, 0, 0), AuthResult.None.bincodeSerialize())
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

    @Test
    fun timeAndPlatformRequestsDecode() {
        // Two requests: Time::After { millis: 2000 } with id 4 (Effect::Time
        // = 2, After = 1, u64 millis), then Platform::Haptic with id 5
        // (Effect::Platform = 4, Haptic = 2).
        val wire =
            bytes(
                2, 0, 0, 0, 0, 0, 0, 0,
                4, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 208, 7, 0, 0, 0, 0, 0, 0,
                5, 0, 0, 0, 4, 0, 0, 0, 2, 0, 0, 0,
            )
        val requests = Requests.bincodeDeserialize(wire).value
        assertEquals(listOf(4u, 5u), requests.map { it.id })
        assertEquals(Effect.Time(TimeOperation.After(2000uL)), requests[0].effect)
        assertEquals(Effect.Platform(PlatformOperation.Haptic), requests[1].effect)
    }
}
