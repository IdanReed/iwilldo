package com.idanreed.iwilldo.core

import android.app.Application
import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import com.idanreed.iwilldo.effects.HttpEffects
import com.idanreed.iwilldo.shared.CoreFfi
import com.idanreed.iwilldo.shared.CruxShell
import com.idanreed.iwilldo.shared.Effect
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.Requests
import com.idanreed.iwilldo.shared.ViewModel
import java.util.concurrent.atomic.AtomicInteger
import kotlin.random.Random

/**
 * The shell's side of the Crux bridge: it sends events, performs the
 * shell-bound effects (`Render`, `Http`) and exposes the current [ViewModel]
 * as Compose state. No behaviour lives here; `Store` never shows up (Rust
 * handles it on its own worker thread, over SQLite). Crux 0.20 generates no
 * shell-side Core class, so this is hand-written (Idid S2 gotcha 1).
 *
 * One Rust core per activity's [AndroidViewModel] scope (M0): it survives
 * configuration changes, and finishing the activity closes it, which flushes
 * its pending writes. The next launch opens a new core on the same file.
 *
 * Threading: effects may arrive on Rust worker threads, and during
 * [CoreFfi.update] itself, so they are always posted to the main thread and
 * handled there; [update] may be called from any thread.
 */
class Core(application: Application) : AndroidViewModel(application) {
    private val main = Handler(Looper.getMainLooper())
    private val http = HttpEffects()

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
        )

    /** The latest view model; re-read from Rust on every `Render`. */
    var view: ViewModel by mutableStateOf(ViewModel.bincodeDeserialize(ffi.view()))
        private set

    init {
        opened.incrementAndGet()
        // A random node per core mints task ids that can't collide with
        // another core's (or process's) on the same replica.
        update(Event.Start(Random.nextLong().toULong()))
    }

    /** Sends an event to the core (any thread). */
    fun update(event: Event) {
        onMain {
            if (!closed) ffi.update(event.bincodeSerialize())
        }
    }

    private fun handle(bytes: ByteArray) {
        if (closed) return
        for (request in Requests.bincodeDeserialize(bytes).value) {
            val id = request.id
            when (val effect = request.effect) {
                is Effect.Render -> view = ViewModel.bincodeDeserialize(ffi.view())
                is Effect.Http ->
                    http.handle(effect.value) { output ->
                        onMain { if (!closed) ffi.resolve(id, output) }
                    }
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
        ffi.close()
    }

    companion object {
        const val DB_NAME = "iwilldo.db"

        /** How many Rust cores this process has opened (tests: "a new core"). */
        val opened = AtomicInteger()

        fun databasePath(context: Context): String = context.getDatabasePath(DB_NAME).absolutePath
    }
}
