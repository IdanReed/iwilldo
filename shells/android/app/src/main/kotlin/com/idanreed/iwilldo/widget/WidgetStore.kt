package com.idanreed.iwilldo.widget

import android.content.Context
import android.util.Log
import androidx.glance.appwidget.updateAll
import com.idanreed.iwilldo.shared.TodayWidgetVm
import com.idanreed.iwilldo.shared.WidgetsOperation
import java.io.File
import java.util.concurrent.Executors
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/**
 * The core's `Widgets` effect: `Update { today }` stores the Today widget's
 * view model and redraws every placed widget. It is kept in memory and in
 * `files/widget/today.bin` (bincode), so the widget redraws after a reboot
 * or a process death without waiting for the core.
 */
class WidgetEffects(private val context: Context) {
    fun handle(op: WidgetsOperation) {
        when (op) {
            is WidgetsOperation.Update -> WidgetStore.put(context, op.today)
        }
    }
}

/** The last `TodayWidgetVm` the core sent. Writes and redraws run on one background thread, in order. */
object WidgetStore {
    private const val TAG = "WidgetStore"
    private val io = Executors.newSingleThreadExecutor { Thread(it, "widget-store") }
    private val scope = CoroutineScope(SupervisorJob() + io.asCoroutineDispatcher())
    private val state = MutableStateFlow<TodayWidgetVm?>(null)

    @Volatile
    private var loaded = false

    /** The stored view model; the running widget session recomposes on every put. */
    fun flow(context: Context): StateFlow<TodayWidgetVm?> {
        load(context)
        return state
    }

    fun get(context: Context): TodayWidgetVm? = flow(context).value

    fun put(context: Context, today: TodayWidgetVm) {
        val app = context.applicationContext
        loaded = true
        if (state.value == today) return
        state.value = today
        val bytes = today.bincodeSerialize()
        scope.launch {
            write(app, bytes)
            runCatching { TodayWidget().updateAll(app) }.onFailure { Log.w(TAG, "could not redraw the widget", it) }
        }
    }

    /** Tests: waits for queued writes and redraws. */
    fun awaitWrites() {
        io.submit {}.get()
    }

    /** Tests: forgets the in-memory copy, as a new process would. */
    fun forgetCached() {
        loaded = false
        state.value = null
    }

    @Synchronized
    private fun load(context: Context) {
        if (loaded) return
        loaded = true
        val f = file(context)
        if (!f.exists()) return
        runCatching { TodayWidgetVm.bincodeDeserialize(f.readBytes()) }
            .onSuccess { if (state.value == null) state.value = it }
            .onFailure { Log.w(TAG, "unreadable widget data", it) }
    }

    private fun file(context: Context) = File(context.applicationContext.filesDir, "widget/today.bin")

    private fun write(context: Context, bytes: ByteArray) {
        val f = file(context)
        f.parentFile?.mkdirs()
        val tmp = File(f.parentFile, "today.tmp")
        tmp.writeBytes(bytes)
        if (!tmp.renameTo(f)) Log.w(TAG, "could not store the widget data")
    }
}
