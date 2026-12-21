package com.idanreed.iwilldo

import android.app.Application
import android.content.res.Configuration
import androidx.compose.runtime.mutableStateOf
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.core.Effects
import com.idanreed.iwilldo.core.UiRequests
import com.idanreed.iwilldo.effects.AppAuthSignIn
import com.idanreed.iwilldo.effects.AuthEffects
import com.idanreed.iwilldo.effects.HttpEffects
import com.idanreed.iwilldo.effects.PlatformEffects
import com.idanreed.iwilldo.effects.ServerEvents
import com.idanreed.iwilldo.effects.SessionStore
import com.idanreed.iwilldo.effects.TimeEffects
import com.idanreed.iwilldo.shared.AppEvent
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.sync.SyncWorker
import com.idanreed.iwilldo.widget.WidgetEffects

/**
 * Owns the process's single [Core] and its effect handlers: the activities,
 * the share target, the Quick Settings tile's capture dialog, the widget's
 * actions and the background sync all use the same Rust core.
 *
 * The process coming to the screen and leaving it is `AppEvent.Foreground`
 * / `Background` (the core syncs, re-opens the live-update stream and
 * re-arms its clock; on background it stops the stream: SSE only in the
 * foreground). System theme changes are `AppEvent.SystemTheme`.
 */
class IWillDoApp : Application() {
    val ui = UiRequests()

    lateinit var signIn: AppAuthSignIn
        private set

    lateinit var effects: Effects
        private set

    // Compose state, so a screen follows a test's `restartCore` to the new core.
    private val current = mutableStateOf<Core?>(null)

    /** The process's core. */
    val core: Core
        get() = checkNotNull(current.value) { "the core starts in onCreate" }

    override fun onCreate() {
        super.onCreate()
        signIn = AppAuthSignIn(this, ui)
        effects =
            Effects(
                time = TimeEffects(),
                http = HttpEffects(),
                auth = AuthEffects.of(SessionStore(this), signIn),
                platform =
                    PlatformEffects(
                        this,
                        ui,
                        ServerEvents(HttpEffects.defaultClient()) { hint ->
                            core.update(Event.App(AppEvent.ServerHint(hint.space, hint.seq)))
                        },
                    ),
                widgets = WidgetEffects(this),
            )
        current.value = newCore()
        ProcessLifecycleOwner.get().lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onStart(owner: LifecycleOwner) = core.update(Event.App(AppEvent.Foreground))

                override fun onStop(owner: LifecycleOwner) = core.update(Event.App(AppEvent.Background))
            }
        )
        SyncWorker.schedule(this)
    }

    private fun newCore() = Core(this, Core.databasePath(this), effects)

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        val dark = newConfig.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        core.update(Event.App(AppEvent.SystemTheme(dark)))
    }

    /**
     * Tests only: close the Rust core (flushing its writes) and start a new
     * one on the same database, as a relaunched process would. [whileClosed]
     * runs in between (a test may reset or seed the replica there).
     */
    fun restartCore(whileClosed: () -> Unit = {}) {
        check(BuildConfig.DEBUG) { "restartCore is a test hook" }
        core.close()
        whileClosed()
        current.value = newCore()
    }
}
