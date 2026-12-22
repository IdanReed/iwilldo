package com.idanreed.iwilldo

import androidx.activity.ComponentActivity
import androidx.core.view.WindowCompat
import com.idanreed.iwilldo.screenshots.TestApp
import com.idanreed.iwilldo.ui.applySystemBars
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The system bars' icons follow the app's theme (`ThemeVm.dark`), not the
 * system's (T5 D10): on a light system an in-app dark theme gets light icons,
 * and on a dark system an in-app light theme gets dark ones.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = TestApp::class)
class SystemBarsTest {
    private fun lightIcons(activity: ComponentActivity): Pair<Boolean, Boolean> =
        WindowCompat.getInsetsController(activity.window, activity.window.decorView).let {
            // "Appearance light" = dark icons for a light bar.
            !it.isAppearanceLightStatusBars to !it.isAppearanceLightNavigationBars
        }

    @Test
    fun aDarkAppThemeOnALightSystemGetsLightIcons() {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        activity.applySystemBars(dark = true)
        assertTrue(lightIcons(activity).first)
        assertTrue(lightIcons(activity).second)
        activity.applySystemBars(dark = false)
        assertFalse(lightIcons(activity).first)
        assertFalse(lightIcons(activity).second)
    }

    @Test
    @Config(qualifiers = "+night")
    fun aLightAppThemeOnADarkSystemGetsDarkIcons() {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        activity.applySystemBars(dark = false)
        assertFalse(lightIcons(activity).first)
        activity.applySystemBars(dark = true)
        assertTrue(lightIcons(activity).first)
    }
}
