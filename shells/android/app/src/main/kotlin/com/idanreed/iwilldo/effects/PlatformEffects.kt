package com.idanreed.iwilldo.effects

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import com.idanreed.iwilldo.core.UiRequest
import com.idanreed.iwilldo.core.UiRequests
import com.idanreed.iwilldo.shared.PlatformOperation

/**
 * The core's fire-and-forget `Platform` requests (never resolved). Haptics
 * go to the foreground activity; the live-update stream to [ServerEvents]
 * (the core opens it in the foreground only and stops it on `Background`).
 * `CloseWindow` is for capture-only processes, which Android doesn't run:
 * the share target and the capture dialog share the app's core.
 */
class PlatformEffects(
    private val context: Context,
    private val ui: UiRequests,
    private val events: ServerEvents,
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
            is PlatformOperation.Haptic -> ui.send(UiRequest.Haptic())
            is PlatformOperation.ListenEvents -> events.listen(op.url, op.bearer)
            is PlatformOperation.StopEvents -> events.stop()
            is PlatformOperation.CloseWindow -> {}
        }
    }

    /** Closes the live-update stream (the core is closing). */
    fun stopEvents() = events.stop()

    private companion object {
        const val TAG = "iwilldo"
    }
}
