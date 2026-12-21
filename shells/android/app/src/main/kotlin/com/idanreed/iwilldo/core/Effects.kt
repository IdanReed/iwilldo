package com.idanreed.iwilldo.core

import android.content.Intent
import android.os.SystemClock
import com.idanreed.iwilldo.effects.AuthEffects
import com.idanreed.iwilldo.effects.HttpEffects
import com.idanreed.iwilldo.effects.PlatformEffects
import com.idanreed.iwilldo.effects.TimeEffects
import com.idanreed.iwilldo.widget.WidgetEffects
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.receiveAsFlow

/** Every shell-performed effect (ADR 0003 §Effects, docs/core.md "Effects"). */
class Effects(
    val time: TimeEffects,
    val http: HttpEffects,
    val auth: AuthEffects,
    val platform: PlatformEffects,
    val widgets: WidgetEffects,
)

/**
 * Effects that need the foreground activity (the browser sign-in, starting
 * an activity, haptics). They queue until an activity collects them, so a
 * request made while the activity is being recreated isn't lost.
 */
sealed interface UiRequest {
    /** AppAuth's authorization intent; the result goes to `AuthEffects.onAuthorizationResult`. */
    data class SignIn(val intent: Intent) : UiRequest

    /** An activity to start from the foreground activity (links). */
    data class Start(val intent: Intent) : UiRequest

    /** `Platform::Haptic`; dropped if no activity shows it within 2 s. */
    data class Haptic(val at: Long = SystemClock.uptimeMillis()) : UiRequest
}

class UiRequests {
    private val channel = Channel<UiRequest>(Channel.UNLIMITED)

    val requests: Flow<UiRequest> = channel.receiveAsFlow()

    fun send(request: UiRequest) {
        channel.trySend(request)
    }
}
