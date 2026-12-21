package com.idanreed.iwilldo.effects

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import com.idanreed.iwilldo.shared.PlatformOperation
import com.idanreed.iwilldo.shared.TodayWidgetVm
import com.idanreed.iwilldo.shared.WidgetsOperation

/**
 * The core's fire-and-forget `Platform` requests (never resolved). [haptic]
 * hands the feedback to the screen (a view performs it, no permission
 * needed); `CloseWindow` is for capture-only surfaces, which Android doesn't
 * have yet (the share target and QS tile come in M3).
 */
class PlatformEffects(
    private val context: Context,
    private val events: ServerEvents,
    private val haptic: () -> Unit,
) {
    fun handle(op: PlatformOperation) {
        when (op) {
            is PlatformOperation.OpenUrl ->
                try {
                    context.startActivity(
                        Intent(Intent.ACTION_VIEW, Uri.parse(op.url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    )
                } catch (e: ActivityNotFoundException) {
                    Log.w(TAG, "no app opens ${op.url}")
                }
            is PlatformOperation.CopyText -> {
                val clipboard = context.getSystemService(ClipboardManager::class.java)
                clipboard?.setPrimaryClip(ClipData.newPlainText("IWillDo", op.text))
            }
            is PlatformOperation.Haptic -> haptic()
            is PlatformOperation.ListenEvents -> events.listen(op.url, op.bearer)
            is PlatformOperation.StopEvents -> events.stop()
            is PlatformOperation.CloseWindow -> {}
        }
    }

    private companion object {
        const val TAG = "iwilldo"
    }
}

/**
 * The core's `Widgets` effect: the Today widget's latest view model. The
 * Glance widget that renders it (with toggling done) is M3's; for now it is
 * kept for whoever asks (and for tests).
 */
class WidgetEffects {
    @Volatile
    var latest: TodayWidgetVm? = null
        private set

    fun handle(op: WidgetsOperation) {
        when (op) {
            is WidgetsOperation.Update -> latest = op.today
        }
    }
}
