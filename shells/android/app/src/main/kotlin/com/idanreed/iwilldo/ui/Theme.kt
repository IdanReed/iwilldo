package com.idanreed.iwilldo.ui

import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.sp
import com.idanreed.iwilldo.shared.NatureVm
import com.idanreed.iwilldo.shared.PaletteVm
import com.idanreed.iwilldo.shared.ThemeVm

/*
 * The look (docs/layout.md §Themes): the core's theme. Its palette
 * ([ThemeVm.palette]) colours the panes, the tasks' blocks and all text;
 * the shell mixes no text colour of its own, so the core's contrast tests
 * hold here. Material 3's roles are mapped to the palette once
 * ([colorScheme]), for its controls.
 */

/** The active theme's colours, parsed ([PaletteVm]'s roles). */
@Immutable
data class Shades(
    val dark: Boolean,
    /** The bars around the panes. */
    val window: Color,
    val tree: Color,
    val lists: Color,
    val plan: Color,
    val detail: Color,
    /** Dialogs, sheets, menus and the toast. */
    val popup: Color,
    /** A task's block. */
    val card: Color,
    val cardHover: Color,
    val cardSelected: Color,
    val border: Color,
    val text: Color,
    val muted: Color,
    val accent: Color,
    val onAccent: Color,
    val danger: Color,
    val must: Color,
    val nice: Color,
)

/** `#rrggbb` as an opaque colour, or null. */
fun hexColor(hex: String): Color? =
    if (hex.length == 7 && hex.startsWith("#")) hex.substring(1).toLongOrNull(16)?.let { Color(0xFF000000 or it) } else null

fun shadesOf(palette: PaletteVm, dark: Boolean): Shades {
    fun c(hex: String) = checkNotNull(hexColor(hex)) { "not a #rrggbb colour: $hex" }
    return Shades(
        dark = dark,
        window = c(palette.window),
        tree = c(palette.tree),
        lists = c(palette.lists),
        plan = c(palette.plan),
        detail = c(palette.detail),
        popup = c(palette.popup),
        card = c(palette.card),
        cardHover = c(palette.cardHover),
        cardSelected = c(palette.cardSelected),
        border = c(palette.border),
        text = c(palette.text),
        muted = c(palette.muted),
        accent = c(palette.accent),
        onAccent = c(palette.onAccent),
        danger = c(palette.danger),
        must = c(palette.must),
        nice = c(palette.nice),
    )
}

/**
 * Material's roles in the theme's colours. Every text role is a palette
 * text colour on a surface the core checked it against; the containers are
 * the popup's shade, since Material's own menus, sheets and pickers use them.
 */
fun colorScheme(s: Shades): ColorScheme =
    (if (s.dark) darkColorScheme() else lightColorScheme()).copy(
        primary = s.accent,
        onPrimary = s.onAccent,
        primaryContainer = s.cardSelected,
        onPrimaryContainer = s.text,
        inversePrimary = s.accent,
        secondary = s.accent,
        onSecondary = s.onAccent,
        secondaryContainer = s.cardSelected,
        onSecondaryContainer = s.text,
        tertiary = s.accent,
        onTertiary = s.onAccent,
        tertiaryContainer = s.cardSelected,
        onTertiaryContainer = s.text,
        background = s.window,
        onBackground = s.text,
        surface = s.window,
        onSurface = s.text,
        surfaceVariant = s.cardHover,
        onSurfaceVariant = s.muted,
        surfaceTint = s.window,
        inverseSurface = s.popup,
        inverseOnSurface = s.text,
        error = s.danger,
        onError = s.window,
        errorContainer = s.card,
        // Not the danger colour: Material finds a surface's text colour by
        // comparing its shade with these roles, and a card can equal a popup.
        onErrorContainer = s.text,
        outline = s.muted,
        outlineVariant = s.border,
        scrim = Color.Black,
        surfaceBright = s.popup,
        surfaceDim = s.window,
        surfaceContainer = s.popup,
        surfaceContainerHigh = s.popup,
        surfaceContainerHighest = s.popup,
        surfaceContainerLow = s.popup,
        surfaceContainerLowest = s.popup,
    )

/** Slightly smaller than Material's defaults: dense lists (PLAN §5 Look). */
private val DenseTypography: Typography =
    Typography().run {
        copy(
            bodyLarge = bodyLarge.copy(fontSize = 15.sp, lineHeight = 20.sp),
            bodyMedium = bodyMedium.copy(fontSize = 14.sp, lineHeight = 18.sp),
            titleMedium = titleMedium.copy(fontSize = 15.sp, lineHeight = 20.sp),
            titleSmall = titleSmall.copy(fontSize = 13.sp, lineHeight = 18.sp),
            labelSmall = labelSmall.copy(fontSize = 11.sp, lineHeight = 14.sp),
        )
    }

val LocalShades = staticCompositionLocalOf<Shades> { error("no IWillDoTheme") }

/** The shade of the pane around, for what must cover the rows under it (sticky headers). */
val LocalPane = compositionLocalOf { Color.Unspecified }

/** Whether the core's focused row has its ring: where the focus means something to a finger (see [focusShown]). */
val LocalFocusShown = compositionLocalOf { false }

@Composable
fun IWillDoTheme(theme: ThemeVm, surface: Boolean = true, content: @Composable () -> Unit) {
    val shades = remember(theme.palette, theme.dark) { shadesOf(theme.palette, theme.dark) }
    MaterialTheme(colorScheme = remember(shades) { colorScheme(shades) }, typography = DenseTypography) {
        CompositionLocalProvider(LocalShades provides shades, LocalPane provides shades.window, LocalContentColor provides shades.text) {
            if (surface) Surface(modifier = Modifier.fillMaxSize(), color = shades.window, content = content) else content()
        }
    }
}

/** A pane in its shade ([Shades.tree], `lists`, `plan`, `detail`). */
@Composable
fun Pane(color: Color, modifier: Modifier = Modifier, content: @Composable BoxScope.() -> Unit) {
    CompositionLocalProvider(LocalPane provides color) { Box(modifier.background(color), content = content) }
}

/** The nature marker's colour, or null for "unknown" (no marker). */
@Composable
fun natureColor(nature: NatureVm): Color? =
    when (nature) {
        NatureVm.RED -> LocalShades.current.must
        NatureVm.GREEN -> LocalShades.current.nice
        NatureVm.UNKNOWN -> null
    }

/**
 * A colour the core names: one of the presets (`red orange yellow green
 * teal blue purple pink`, in the desktop's values) or `#rrggbb`. Null for
 * none or anything else. For markers and fills, never for text.
 */
fun presetColor(name: String?, dark: Boolean): Color? {
    if (name.isNullOrEmpty()) return null
    val (light, night) =
        when (name) {
            "red" -> 0xFFDC2626 to 0xFFF87171
            "orange" -> 0xFFEA580C to 0xFFFB923C
            "yellow" -> 0xFFCA8A04 to 0xFFFACC15
            "green" -> 0xFF16A34A to 0xFF4ADE80
            "teal" -> 0xFF0D9488 to 0xFF2DD4BF
            "blue" -> 0xFF2563EB to 0xFF60A5FA
            "purple" -> 0xFF9333EA to 0xFFC084FC
            "pink" -> 0xFFDB2777 to 0xFFF472B6
            else -> return hexColor(name)
        }
    return Color(if (dark) night else light)
}

/** Near-black or white, whichever reads better on [fill] (a member's or a project's colour; the desktop's rule). */
fun readableOn(fill: Color): Color = if (fill.luminance() > 0.179f) Color(0xFF141414) else Color.White

/**
 * Edge to edge with the system bars' icons for the app's theme ([ThemeVm.dark],
 * the core's choice), not the system's: an in-app dark theme on a light system
 * gets light icons (T5 D10). The navigation bar keeps Android's default scrims
 * for three-button navigation.
 */
fun ComponentActivity.applySystemBars(dark: Boolean) {
    val transparent = android.graphics.Color.TRANSPARENT
    val lightScrim = android.graphics.Color.argb(0xe6, 0xFF, 0xFF, 0xFF)
    val darkScrim = android.graphics.Color.argb(0x80, 0x1b, 0x1b, 0x1b)
    enableEdgeToEdge(
        statusBarStyle = if (dark) SystemBarStyle.dark(transparent) else SystemBarStyle.light(transparent, transparent),
        navigationBarStyle = if (dark) SystemBarStyle.dark(darkScrim) else SystemBarStyle.light(lightScrim, darkScrim),
    )
}

/** Small label text for chips and meta lines. */
val ChipText: TextStyle
    @Composable get() = MaterialTheme.typography.labelSmall
