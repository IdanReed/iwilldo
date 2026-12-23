package com.idanreed.iwilldo.core

import android.content.Context
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.idanreed.iwilldo.BuildConfig
import com.idanreed.iwilldo.shared.AppEvent
import com.idanreed.iwilldo.shared.CoreFfi
import com.idanreed.iwilldo.shared.CruxShell
import com.idanreed.iwilldo.shared.Effect
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.PlatformInfo
import com.idanreed.iwilldo.shared.PlatformKind
import com.idanreed.iwilldo.shared.Requests
import com.idanreed.iwilldo.shared.ViewModel
import java.util.concurrent.atomic.AtomicInteger
import kotlin.random.Random
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * The shell's side of the Crux bridge (docs/core.md): it sends events,
 * hands every shell-bound effect (`Render`, `Http`, `Time`, `Auth`,
 * `Platform`, `Widgets`) to [Effects], and exposes the current [ViewModel]
 * as a [StateFlow] and as Compose state. No behaviour lives here; `Store`
 * never shows up (Rust handles it on its own worker thread, over
 * `DeviceStore`). Crux 0.20 generates no shell-side Core class, so this is
 * hand-written (Idid S2 gotcha 1).
 *
 * **One per process**, owned by [com.idanreed.iwilldo.IWillDoApp]: the
 * activities, the share target, the Quick Settings tile, the widget and the
 * background sync all talk to the same Rust core. Process death ends it;
 * tests restart it with `IWillDoApp.restartCore`.
 *
 * Threading: effects may arrive on Rust worker threads, and during
 * [CoreFfi.update] itself, so they are always posted to the main thread and
 * handled there (the shell never re-enters the FFI from inside `update`);
 * [update] may be called from any thread.
 */
class Core(context: Context, dbPath: String, private val effects: Effects) {
    private val main = Handler(Looper.getMainLooper())

    @Volatile
    private var closed = false

    private val ffi =
        CoreFfi(
            object : CruxShell {
                override fun processEffects(bytes: ByteArray) {
                    main.post { handle(bytes) }
                }
            },
            dbPath,
            filesDir(context),
        )

    private val _view = MutableStateFlow(ViewModel.bincodeDeserialize(ffi.view()))

    /** The latest view model; re-read from Rust on every `Render`. */
    val view: StateFlow<ViewModel> = _view.asStateFlow()

    /** The same, as Compose snapshot state. */
    var viewState: ViewModel by mutableStateOf(_view.value)
        private set

    /** Events this core has been sent (tests: a gesture that must send nothing). */
    val sent = AtomicInteger()

    init {
        opened.incrementAndGet()
        update(Event.App(AppEvent.Start(platformInfo(context))))
    }

    /** Sends an event to the core (any thread). */
    fun update(event: Event) {
        onMain {
            if (!closed) {
                sent.incrementAndGet()
                // Debug builds log every event (tests read them from logcat).
                if (BuildConfig.DEBUG) android.util.Log.d(TAG, event.toString().take(240))
                ffi.update(event.bincodeSerialize())
            }
        }
    }

    private fun handle(bytes: ByteArray) {
        if (closed) return
        for (request in Requests.bincodeDeserialize(bytes).value) {
            val id = request.id
            val resolve: (ByteArray) -> Unit = { output -> onMain { if (!closed) ffi.resolve(id, output) } }
            when (val effect = request.effect) {
                is Effect.Render -> {
                    val vm = ViewModel.bincodeDeserialize(ffi.view())
                    _view.value = vm
                    viewState = vm
                    effects.widgets.theme(vm)
                }
                is Effect.Http -> effects.http.handle(effect.value, resolve)
                is Effect.Time -> effects.time.handle(effect.value, resolve)
                is Effect.Auth -> effects.auth.handle(effect.value, resolve)
                // Notifications: performed, never resolved.
                is Effect.Platform -> effects.platform.handle(effect.value)
                is Effect.Widgets -> effects.widgets.handle(effect.value)
            }
        }
    }

    private fun onMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else main.post(block)
    }

    /**
     * Frees the Rust core; that finishes pending writes before returning.
     * Only tests (a "relaunch" with a fresh core) and process death end it.
     */
    fun close() {
        check(Looper.myLooper() == Looper.getMainLooper()) { "close the core on the main thread" }
        if (closed) return
        closed = true
        effects.platform.stopEvents()
        ffi.close()
    }

    companion object {
        const val DB_NAME = "iwilldo.db"
        private const val TAG = "iwilldo-event"

        /** How many Rust cores this process has opened (tests: "a new core"). */
        val opened = AtomicInteger()

        fun databasePath(context: Context): String = context.getDatabasePath(DB_NAME).absolutePath

        fun filesDir(context: Context): String = context.filesDir.absolutePath

        fun platformInfo(context: Context): PlatformInfo {
            val night =
                context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK ==
                    Configuration.UI_MODE_NIGHT_YES
            return PlatformInfo(
                kind = PlatformKind.ANDROID,
                // A random node per process mints ids that can't collide with
                // another process's on the same replica.
                processNode = Random.nextLong().toULong(),
                filesDir = filesDir(context),
                systemDark = night,
                appVersion = BuildConfig.VERSION_NAME,
                debug = BuildConfig.DEBUG,
                captureOnly = false,
            )
        }
    }
}
