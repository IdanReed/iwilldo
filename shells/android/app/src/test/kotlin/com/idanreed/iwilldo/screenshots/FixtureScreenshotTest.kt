package com.idanreed.iwilldo.screenshots

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import com.github.takahirom.roborazzi.captureRoboImage
import com.idanreed.iwilldo.FixtureJson
import com.idanreed.iwilldo.capture.CaptureContent
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.PaletteName
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.themed
import com.idanreed.iwilldo.ui.AppContent
import com.idanreed.iwilldo.ui.LocalInlineDialogs
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.ParameterizedRobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * Every `fixtures/viewmodels/<name>.json` through the real composables, light and
 * dark (PLAN §6 T2, the fixture contract): a ViewModel change shows up as a
 * reviewed diff here. The mobile, dialog, overlay and capture fixtures
 * render on a phone (360 × 780 dp); the `app__` ones (the desktop panes) on
 * a landscape tablet, where Android shows the same panes
 * ([TabletScreenshotTest]). Goldens: `src/test/screenshots/`.
 */
@RunWith(ParameterizedRobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w360dp-h780dp-xhdpi", application = TestApp::class)
class PhoneScreenshotTest(private val case: String) {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    @Test fun screenshot() = render(compose, case)

    companion object {
        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        fun cases(): List<Array<Any>> = themed(FixtureJson.names().filterNot { it.startsWith("app__") }) + extraPhoneCases() + themeCases()

        /**
         * The `app__` fixtures on a phone too: what a phone shows of them (the
         * Plan tab, here in each of its four modes); and the Sources tab's other screen, the selected source's
         * lists (`@list`: its entry tapped; the plain shot is the sources).
         */
        private fun extraPhoneCases(): List<Array<Any>> =
            listOf("app__loaded", "app__welcome", "app__loading", "app__toast", "app__editing_new_task", "app__shared", "app__plan_today", "app__plan_week", "app__plan_two_weeks", "app__plan_month")
                .map { arrayOf<Any>("$it@phone") } +
                listOf("mobile__sources@list", "mobile__sources@list_dark", "app__plan_month@phone_dark").map { arrayOf<Any>(it) }

        /** One full screen per theme (docs/layout.md §Themes). */
        private fun themeCases(): List<Array<Any>> = PaletteName.entries.map { arrayOf<Any>("app__plan_week@theme-${it.name.lowercase()}") }
    }
}

@RunWith(ParameterizedRobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w1024dp-h640dp-land-mdpi", application = TestApp::class)
class TabletScreenshotTest(private val case: String) {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    @Test fun screenshot() = render(compose, case)

    companion object {
        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        // Placing a new task is the desktop's: here quick add adds it at once.
        fun cases(): List<Array<Any>> =
            themed(FixtureJson.names().filter { it.startsWith("app__") && !it.startsWith("app__placing_") })
    }
}

/** Each fixture in the light theme, and again dark (`<name>@dark`). */
private fun themed(names: List<String>): List<Array<Any>> = names.flatMap { listOf(arrayOf<Any>(it), arrayOf<Any>("$it@dark")) }

private fun render(compose: androidx.compose.ui.test.junit4.AndroidComposeTestRule<*, *>, case: String) {
    val name = case.substringBefore("@")
    val variant = case.substringAfter("@", "").split("_")
    val fixture = FixtureJson.load<ViewModel>(name)
    val palette = PaletteName.entries.firstOrNull { "theme-${it.name.lowercase()}" in variant }
    val vm = fixture.themed(palette ?: if ("dark" in variant) PaletteName.CLAUDEDARK else PaletteName.CLAUDELIGHT)
    compose.setContent { CompositionLocalProvider(LocalInlineDialogs provides true) { Fixture(name, vm) } }
    compose.waitForIdle()
    if ("list" in variant) {
        // The phone's Sources tab opens on the sources; a tap on the selected one shows its lists.
        val selected = fixture.sources.entries.first { it.selected }
        compose.onNodeWithTag("entry:${selected.title}").performClick()
        compose.waitForIdle()
    }
    compose.onRoot().captureRoboImage(Screenshots.path(case.replace('@', '_')), Screenshots.options)
}

@Composable
private fun Fixture(name: String, vm: ViewModel) {
    val none: (Event) -> Unit = {}
    if (name.startsWith("capture__")) CaptureContent(vm, none, autoFocus = false) {} else AppContent(vm, none)
}
