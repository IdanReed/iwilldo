package com.idanreed.iwilldo

import androidx.activity.ComponentActivity
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.contentColorFor
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ApplicationProvider
import com.idanreed.iwilldo.screenshots.TestApp
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.PaletteName
import com.idanreed.iwilldo.shared.Phase
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.ThemeChoice
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.AppContent
import com.idanreed.iwilldo.ui.LocalInlineDialogs
import com.idanreed.iwilldo.ui.Shades
import com.idanreed.iwilldo.ui.colorScheme
import com.idanreed.iwilldo.ui.focusShown
import com.idanreed.iwilldo.ui.presetColor
import com.idanreed.iwilldo.ui.readableOn
import com.idanreed.iwilldo.ui.shadesOf
import com.idanreed.iwilldo.widget.WidgetEffects
import com.idanreed.iwilldo.widget.WidgetStore
import com.idanreed.iwilldo.widget.WidgetTheme
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private fun contrast(a: Color, b: Color): Float {
    val (hi, lo) = listOf(a.luminance(), b.luminance()).sortedDescending()
    return (hi + 0.05f) / (lo + 0.05f)
}

/** The core's themes as Material's roles (docs/layout.md §Themes). */
class ThemeColorsTest {
    private val themes: List<Pair<PaletteName, Shades>> = Themes.all.map { it.name to shadesOf(it.palette, it.dark) }

    @Test
    fun thereAreEightThemes() = assertEquals(PaletteName.entries.toSet(), themes.map { it.first }.toSet())

    /** Every role Material's controls draw with is one of the theme's own colours. */
    @Test
    fun everyRoleIsThePalettes() {
        val roles: Map<String, (ColorScheme) -> Color> =
            ColorScheme::class.java.methods
                .filter { it.name.startsWith("get") && it.parameterCount == 0 && it.returnType == Long::class.javaPrimitiveType }
                .associate { m -> m.name.removePrefix("get").substringBefore("-") to { c: ColorScheme -> Color((m.invoke(c) as Long).toULong()) } }
                // The "fixed" roles are the same in light and dark by definition; no control here uses them.
                .filterKeys { "Fixed" !in it && it != "Scrim" }
        assertTrue("found the roles: ${roles.keys}", roles.size >= 35)
        for ((name, s) in themes) {
            val own =
                setOf(
                    s.window, s.tree, s.lists, s.plan, s.detail, s.popup, s.card, s.cardHover, s.cardSelected,
                    s.border, s.text, s.muted, s.accent, s.onAccent, s.danger, s.must, s.nice,
                )
            val scheme = colorScheme(s)
            for ((role, get) in roles) assertTrue("$name $role", get(scheme) in own)
        }
    }

    @Test
    fun textReadsOnItsRole() {
        for ((name, s) in themes) {
            val c = colorScheme(s)
            val pairs =
                listOf(
                    c.onPrimary to c.primary,
                    c.onPrimaryContainer to c.primaryContainer,
                    c.onSecondaryContainer to c.secondaryContainer,
                    c.onTertiaryContainer to c.tertiaryContainer,
                    c.onSurface to c.surface,
                    c.onSurface to c.surfaceContainer,
                    c.onSurface to c.surfaceVariant,
                    c.onSurfaceVariant to c.surface,
                    c.onSurfaceVariant to c.surfaceVariant,
                    c.onSurfaceVariant to c.surfaceContainerHigh,
                    c.inverseOnSurface to c.inverseSurface,
                    c.onError to c.error,
                    c.onErrorContainer to c.errorContainer,
                )
            pairs.forEachIndexed { i, (text, on) -> assertTrue("$name pair $i: ${contrast(text, on)}", contrast(text, on) >= 4.5f) }
        }
    }

    /** Material picks a surface's text colour by its shade: on every pane and popup that is the theme's text. */
    @Test
    fun everySurfaceGetsTheThemesText() {
        for ((name, s) in themes) {
            for (surface in listOf(s.window, s.popup, s.card, s.cardSelected)) {
                assertEquals("$name on $surface", s.text, colorScheme(s).contentColorFor(surface))
            }
        }
    }

    /** A member's initials read on every member colour. */
    @Test
    fun initialsReadOnTheMembersColour() {
        for (dark in listOf(false, true)) {
            for (preset in listOf("red", "orange", "yellow", "green", "teal", "blue", "purple", "pink")) {
                val fill = presetColor(preset, dark)!!
                assertTrue("$preset $dark: ${contrast(readableOn(fill), fill)}", contrast(readableOn(fill), fill) >= 4.5f)
            }
        }
    }

    /** The focus ring marks the open detail's row on a wide layout, and where a paste goes; a phone's lists have none. */
    @Test
    fun theFocusRingShowsWhereItMeansSomething() {
        val detail = FixtureJson.load<ViewModel>("app__detail_task")
        assertTrue(focusShown(detail, wide = true))
        assertFalse(focusShown(detail, wide = false))
        assertFalse(focusShown(FixtureJson.load("app__loaded"), wide = true))
        assertTrue(focusShown(FixtureJson.load("app__clipboard_cut"), wide = false))
    }
}

/** Choosing a theme in Settings. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w360dp-h780dp-xhdpi", application = TestApp::class)
class ThemeChoiceTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun aTileSetsItsTheme() {
        val sent = mutableListOf<Event>()
        val vm = FixtureJson.load<ViewModel>("overlay__settings").themed(PaletteName.GRUVBOXLIGHT)
        compose.setContent { CompositionLocalProvider(LocalInlineDialogs provides true) { AppContent(vm, { sent += it }) } }
        for (name in PaletteName.entries) {
            val tile = compose.onNodeWithTag("palette:${name.name.lowercase()}").performScrollTo()
            if (name == PaletteName.GRUVBOXLIGHT) tile.assertIsSelected() else tile.assertIsNotSelected()
            tile.performClick()
        }
        assertEquals(PaletteName.entries.map { Event.Settings(SettingsEvent.SetPalette(it)) }, sent)
    }
}

/** The widget wears the app's theme, also while the app doesn't run. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = TestApp::class)
class WidgetThemeTest {
    private val light = Themes.vm(PaletteName.GITHUBLIGHT)
    private val dark = Themes.vm(PaletteName.TOKYONIGHT)
    private val context = ApplicationProvider.getApplicationContext<TestApp>()

    @After fun forget() = WidgetStore.forgetCached()

    @Test
    fun theSystemsThemeSwitchesBetweenTheLastTwo() {
        val first = WidgetTheme.next(null, light)
        // The dark one was never on screen yet: the light one's colours stay.
        assertEquals(light to light, first.day to first.night)
        val both = WidgetTheme.next(first, dark)
        assertEquals(light to dark, both.day to both.night)
        val again = WidgetTheme.next(both, light)
        assertEquals(light to dark, again.day to again.night)
    }

    @Test
    fun aChosenSideIsBoth() {
        val chosen = dark.copy(choice = ThemeChoice.DARK)
        val theme = WidgetTheme.next(WidgetTheme.next(null, light), chosen)
        assertEquals(chosen to chosen, theme.day to theme.night)
    }

    @Test
    fun theThemeOutlivesTheProcess() {
        val effects = WidgetEffects(context)
        val vm = FixtureJson.load<ViewModel>("app__loaded")
        // Before the replica is loaded the core shows its default, not the user's choice.
        effects.theme(vm.copy(phase = Phase.LOADING))
        assertNull(WidgetStore.theme(context).value)
        effects.theme(vm.copy(theme = light))
        effects.theme(vm.copy(theme = dark))
        WidgetStore.put(context, vm.widget)
        WidgetStore.awaitWrites()
        WidgetStore.forgetCached()
        assertEquals(WidgetTheme(dark, light, dark), WidgetStore.theme(context).value)
        assertEquals(vm.widget, WidgetStore.get(context))
    }
}
