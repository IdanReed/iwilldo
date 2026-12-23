package com.idanreed.iwilldo.widget

import android.content.Context
import android.util.Log
import androidx.glance.appwidget.updateAll
import com.idanreed.iwilldo.shared.Phase
import com.idanreed.iwilldo.shared.ThemeChoice
import com.idanreed.iwilldo.shared.ThemeVm
import com.idanreed.iwilldo.shared.TodayWidgetVm
import com.idanreed.iwilldo.shared.ViewModel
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
 * `files/widget/today.bin` (bincode), as is the app's theme, so the widget redraws after a reboot
 * or a process death without waiting for the core.
 */
class WidgetEffects(private val context: Context) {
    fun handle(op: WidgetsOperation) {
        when (op) {
            is WidgetsOperation.Update -> WidgetStore.put(context, op.today)
        }
    }

    /** The app's theme, from each view model once the replica is loaded (before that it is the core's default). */
    fun theme(vm: ViewModel) {
        if (vm.phase != Phase.LOADING) WidgetStore.putTheme(context, vm.theme)
    }
}

/**
 * The widget's colours: the app's theme. The launcher draws the widget, by
 * day and by night, while the app may not run, and the core's view model
 * has only the theme on screen. So the last [light] and the last [dark] one
 * are kept: with `ThemeChoice.SYSTEM` the launcher switches between them
 * (one that was never on screen is the other's), else [current] is both.
 */
data class WidgetTheme(val current: ThemeVm, val light: ThemeVm?, val dark: ThemeVm?) {
    val day: ThemeVm
        get() = if (current.choice == ThemeChoice.SYSTEM) light ?: current else current

    val night: ThemeVm
        get() = if (current.choice == ThemeChoice.SYSTEM) dark ?: current else current

    companion object {
        /** [old] with [theme] now on screen. */
        fun next(old: WidgetTheme?, theme: ThemeVm): WidgetTheme =
            WidgetTheme(theme, light = if (theme.dark) old?.light else theme, dark = if (theme.dark) theme else old?.dark)
    }
}

/** The last `TodayWidgetVm` the core sent, and the app's theme. Writes and redraws run on one background thread, in order. */
object WidgetStore {
    private const val TAG = "WidgetStore"
    private val io = Executors.newSingleThreadExecutor { Thread(it, "widget-store") }
    private val scope = CoroutineScope(SupervisorJob() + io.asCoroutineDispatcher())
    private val state = MutableStateFlow<TodayWidgetVm?>(null)
    private val themes = MutableStateFlow<WidgetTheme?>(null)

    @Volatile
    private var loaded = false

    /** The stored view model; the running widget session recomposes on every put. */
    fun flow(context: Context): StateFlow<TodayWidgetVm?> {
        load(context)
        return state
    }

    fun get(context: Context): TodayWidgetVm? = flow(context).value

    /** The stored theme; null until the app has loaded once. */
    fun theme(context: Context): StateFlow<WidgetTheme?> {
        load(context)
        return themes
    }

    fun putTheme(context: Context, theme: ThemeVm) {
        val app = context.applicationContext
        load(app)
        val old = themes.value
        val next = WidgetTheme.next(old, theme)
        if (next == old) return
        themes.value = next
        scope.launch {
            write(app, if (theme.dark) DARK else LIGHT, theme.bincodeSerialize())
            write(app, CURRENT, theme.bincodeSerialize())
            redraw(app)
        }
    }

    fun put(context: Context, today: TodayWidgetVm) {
        val app = context.applicationContext
        load(app)
        if (state.value == today) return
        state.value = today
        val bytes = today.bincodeSerialize()
        scope.launch {
            write(app, TODAY, bytes)
            redraw(app)
        }
    }

    private suspend fun redraw(app: Context) {
        runCatching { TodayWidget().updateAll(app) }.onFailure { Log.w(TAG, "could not redraw the widget", it) }
    }

    /** Tests: waits for queued writes and redraws. */
    fun awaitWrites() {
        io.submit {}.get()
    }

    /** Tests: forgets the in-memory copy, as a new process would. */
    fun forgetCached() {
        loaded = false
        state.value = null
        themes.value = null
    }

    @Synchronized
    private fun load(context: Context) {
        if (loaded) return
        loaded = true
        read(context, TODAY, TodayWidgetVm::bincodeDeserialize)?.let { if (state.value == null) state.value = it }
        val current = read(context, CURRENT, ThemeVm::bincodeDeserialize) ?: return
        val light = read(context, LIGHT, ThemeVm::bincodeDeserialize)
        val dark = read(context, DARK, ThemeVm::bincodeDeserialize)
        if (themes.value == null) themes.value = WidgetTheme(current, light, dark)
    }

    private const val TODAY = "today"
    private const val CURRENT = "theme"
    private const val LIGHT = "theme-light"
    private const val DARK = "theme-dark"

    private fun file(context: Context, name: String) = File(context.applicationContext.filesDir, "widget/$name.bin")

    /** A stored view model, or null: none yet, or one of another version of the app. */
    private fun <T> read(context: Context, name: String, decode: (ByteArray) -> T): T? {
        val f = file(context, name)
        if (!f.exists()) return null
        return runCatching { decode(f.readBytes()) }.onFailure { Log.w(TAG, "unreadable widget data", it) }.getOrNull()
    }

    private fun write(context: Context, name: String, bytes: ByteArray) {
        val f = file(context, name)
        f.parentFile?.mkdirs()
        val tmp = File(f.parentFile, "$name.tmp")
        tmp.writeBytes(bytes)
        if (!tmp.renameTo(f)) Log.w(TAG, "could not store the widget data")
    }
}
