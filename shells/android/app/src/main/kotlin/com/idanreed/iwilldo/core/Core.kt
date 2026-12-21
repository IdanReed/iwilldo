package com.idanreed.iwilldo.core

import android.app.Application
import android.content.Context
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import com.idanreed.iwilldo.BuildConfig
import com.idanreed.iwilldo.effects.AuthEffects
import com.idanreed.iwilldo.effects.HttpEffects
import com.idanreed.iwilldo.effects.PlatformEffects
import com.idanreed.iwilldo.effects.ServerEvents
import com.idanreed.iwilldo.effects.SessionStore
import com.idanreed.iwilldo.effects.TimeEffects
import com.idanreed.iwilldo.effects.WidgetEffects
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

/**
 * The shell's side of the Crux bridge (docs/core.md): it sends events,
 * performs the shell-bound effects (`Render`, `Http`, `Time`, `Auth`,
 * `Platform`, `Widgets`) and exposes the current [ViewModel] as Compose
 * state. No behaviour lives here; `Store` never shows up (Rust handles it on
 * its own worker thread, over `DeviceStore`). Crux 0.20 generates no
 * shell-side Core class, so this is hand-written (Idid S2 gotcha 1).
 *
 * One Rust core per activity's [AndroidViewModel] scope (M2): it survives
 * configuration changes, and finishing the activity closes it, which flushes
 * its pending writes. The next launch opens a new core on the same file. The
 * activity reports `Foreground`/`Background` from its lifecycle.
 *
 * Threading: effects may arrive on Rust worker threads, and during
 * [CoreFfi.update] itself, so they are always posted to the main thread and
 * handled there; [update] may be called from any thread.
 */
class Core(application: Application) : AndroidViewModel(application) {
    private val main = Handler(Looper.getMainLooper())
    private val http = HttpEffects()
    private val time = TimeEffects()
    private val auth = AuthEffects.of(SessionStore(application))
    private val platform =
        PlatformEffects(
            application,
            ServerEvents(HttpEffects.defaultClient()) { hint ->
                update(Event.App(AppEvent.ServerHint(hint.space, hint.seq)))
            },
            haptic = { haptics++ },
        )
    val widgets = WidgetEffects()

    @Volatile
    private var closed = false

    private val ffi =
        CoreFfi(
            object : CruxShell {
                override fun processEffects(bytes: ByteArray) {
                    main.post { handle(bytes) }
                }
            },
            databasePath(application),
            filesDir(application),
        )

    /** The latest view model; re-read from Rust on every `Render`. */
    var view: ViewModel by mutableStateOf(ViewModel.bincodeDeserialize(ffi.view()))
        private set

    /** Bumped by every `Platform::Haptic`; the screen performs the feedback. */
    var haptics by mutableIntStateOf(0)
        private set

    /** Events this core has sent (tests: a gesture that must send nothing). */
    val sent = AtomicInteger()

    init {
        opened.incrementAndGet()
        update(Event.App(AppEvent.Start(platformInfo(application))))
    }

    /** Sends an event to the core (any thread). */
    fun update(event: Event) {
        onMain {
            if (!closed) {
                sent.incrementAndGet()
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
                is Effect.Render -> view = ViewModel.bincodeDeserialize(ffi.view())
                is Effect.Http -> http.handle(effect.value, resolve)
                is Effect.Time -> time.handle(effect.value, resolve)
                is Effect.Auth -> auth.handle(effect.value, resolve)
                // Notifications: performed, never resolved.
                is Effect.Platform -> platform.handle(effect.value)
                is Effect.Widgets -> widgets.handle(effect.value)
            }
        }
    }

    private fun onMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else main.post(block)
    }

    override fun onCleared() {
        close()
    }

    /** Frees the Rust core; that finishes pending writes before returning. */
    fun close() {
        check(Looper.myLooper() == Looper.getMainLooper()) { "close the core on the main thread" }
        if (closed) return
        closed = true
        platform.handle(com.idanreed.iwilldo.shared.PlatformOperation.StopEvents)
        ffi.close()
    }

    companion object {
        const val DB_NAME = "iwilldo.db"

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
