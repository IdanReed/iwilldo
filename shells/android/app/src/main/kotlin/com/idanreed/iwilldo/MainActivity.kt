package com.idanreed.iwilldo

import android.content.ActivityNotFoundException
import android.os.Bundle
import android.os.SystemClock
import android.view.HapticFeedbackConstants
import androidx.activity.ComponentActivity
import androidx.activity.compose.ReportDrawnWhen
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.idanreed.iwilldo.core.UiRequest
import com.idanreed.iwilldo.shared.Phase
import com.idanreed.iwilldo.ui.AppContent
import com.idanreed.iwilldo.ui.applySystemBars

/**
 * The app's activity: renders the core's view model (`AppContent`) and
 * performs the effects that need an activity (the browser sign-in, links,
 * haptics). Everything else is the process's core ([IWillDoApp]).
 */
class MainActivity : ComponentActivity() {
    private val app get() = application as IWillDoApp

    private val signIn =
        registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
            app.signIn.onAuthorizationResult(result.resultCode, result.data)
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applySystemBars(app.core.viewState.theme.dark)
        setContent {
            val core = app.core
            val view = LocalView.current
            val owner = LocalLifecycleOwner.current
            LaunchedEffect(owner) {
                owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
                    app.ui.requests.collect { request ->
                        when (request) {
                            is UiRequest.SignIn ->
                                try {
                                    signIn.launch(request.intent)
                                } catch (e: ActivityNotFoundException) {
                                    app.signIn.onAuthorizationUnavailable()
                                }
                            is UiRequest.Start ->
                                try {
                                    startActivity(request.intent)
                                } catch (e: ActivityNotFoundException) {
                                    // Nothing opens it; the core asked fire-and-forget.
                                }
                            is UiRequest.Haptic ->
                                if (SystemClock.uptimeMillis() - request.at < 2_000) {
                                    view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                                }
                        }
                    }
                }
            }
            // The status bar's icons follow the app's theme, not the system's.
            val dark = core.viewState.theme.dark
            LaunchedEffect(dark) { applySystemBars(dark) }
            // "Fully drawn" in the system's start times: the tasks, not the spinner.
            ReportDrawnWhen { core.viewState.phase != Phase.LOADING }
            // Test tags double as resource ids for UI Automator (real-time gesture tests).
            Box(Modifier.fillMaxSize().semantics { testTagsAsResourceId = true }) {
                AppContent(core.viewState, core::update)
            }
        }
    }
}
