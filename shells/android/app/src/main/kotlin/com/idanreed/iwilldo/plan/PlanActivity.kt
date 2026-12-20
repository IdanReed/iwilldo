package com.idanreed.iwilldo.plan

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.ui.IWillDoTheme

/**
 * The S3 spike's plan screen as its own activity (and launcher entry, "IWillDo
 * Plan"), so it doesn't disturb the S2 spike screen. It opens its own core on
 * the same replica file. M3 replaces both with the app's real navigation.
 */
class PlanActivity : ComponentActivity() {
    private val core: Core by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            IWillDoTheme {
                PlanScreen(view = core.view, send = core::update)
            }
        }
    }
}
