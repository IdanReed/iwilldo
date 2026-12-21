package com.idanreed.iwilldo.effects

import android.os.Handler
import android.os.Looper
import com.idanreed.iwilldo.shared.TimeOperation
import com.idanreed.iwilldo.shared.TimeResult
import java.util.TimeZone

/**
 * The core's `Time` effect (ADR 0003): `Now` answers the wall clock and the
 * zone's UTC offset at that instant (the core derives "today" from it);
 * `After` answers once, after the delay, and is never cancelled (the core
 * ignores stale timers by generation). Timers run on the main looper, which
 * doesn't tick in deep sleep; `AppEvent.Foreground` makes the core re-arm.
 */
class TimeEffects(
    private val clock: () -> Long = System::currentTimeMillis,
    private val zone: () -> TimeZone = TimeZone::getDefault,
) {
    private val main by lazy { Handler(Looper.getMainLooper()) }

    fun handle(op: TimeOperation, resolve: (ByteArray) -> Unit) {
        when (op) {
            is TimeOperation.Now -> resolve(now().bincodeSerialize())
            is TimeOperation.After ->
                main.postDelayed(
                    { resolve(TimeResult.Elapsed.bincodeSerialize()) },
                    op.millis.toLong().coerceAtLeast(0),
                )
        }
    }

    /** The reading `Now` answers. */
    fun now(): TimeResult.Now {
        val now = clock()
        return TimeResult.Now(now, zone().getOffset(now).toLong())
    }
}
