package com.idanreed.iwilldo.plan

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.core.Haptics
import com.idanreed.iwilldo.core.reportLifecycle
import com.idanreed.iwilldo.ui.IWillDoTheme

/**
 * The plan's drag screen as its own activity (and launcher entry, "IWillDo
 * Plan"), so it stays apart from the bridge screen. It opens its own core on
 * the same replica file. M3 replaces both with the app's real navigation
 * (the Plan and Sources destinations).
 */
class PlanActivity : ComponentActivity() {
    private val core: Core by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        reportLifecycle(core)
        setContent {
            IWillDoTheme(core.view.theme, core::update) {
                Haptics(core.haptics)
                PlanScreen(view = core.view, send = core::update)
            }
        }
    }
}
