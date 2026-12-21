package com.idanreed.iwilldo.core

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import com.idanreed.iwilldo.shared.AppEvent
import com.idanreed.iwilldo.shared.Event

/**
 * Reports the activity coming to the screen and leaving it as
 * `AppEvent.Foreground` / `Background` (docs/core.md, Lifecycle): the core
 * then syncs, re-opens the live-update stream and re-arms its clock, or
 * stops listening.
 */
fun ComponentActivity.reportLifecycle(core: Core) {
    lifecycle.addObserver(
        object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = core.update(Event.App(AppEvent.Foreground))

            override fun onStop(owner: LifecycleOwner) = core.update(Event.App(AppEvent.Background))
        }
    )
}

/** Performs `Platform::Haptic`: one feedback per bump of [count] (the core's requests). */
@Composable
fun Haptics(count: Int) {
    val haptics = LocalHapticFeedback.current
    LaunchedEffect(count) {
        if (count > 0) haptics.performHapticFeedback(HapticFeedbackType.LongPress)
    }
}
