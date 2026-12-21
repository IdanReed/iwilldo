package com.idanreed.iwilldo

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.core.Haptics
import com.idanreed.iwilldo.core.reportLifecycle
import com.idanreed.iwilldo.ui.HomeScreen
import com.idanreed.iwilldo.ui.IWillDoTheme

/** The main activity: renders the core's view model and reports gestures. */
class MainActivity : ComponentActivity() {
    private val core: Core by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        reportLifecycle(core)
        setContent {
            IWillDoTheme(core.view.theme, core::update) {
                Haptics(core.haptics)
                HomeScreen(view = core.view, send = core::update)
            }
        }
    }
}
