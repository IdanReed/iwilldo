package com.idanreed.iwilldo

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.ui.IWillDoTheme
import com.idanreed.iwilldo.ui.TaskScreen

/** The only activity: renders the core's view model and reports gestures. */
class MainActivity : ComponentActivity() {
    private val core: Core by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            IWillDoTheme {
                TaskScreen(view = core.view, send = core::update)
            }
        }
    }
}
