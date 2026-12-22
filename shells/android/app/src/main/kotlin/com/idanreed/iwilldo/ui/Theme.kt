package com.idanreed.iwilldo.ui

import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.sp
import com.idanreed.iwilldo.shared.NatureVm
import com.idanreed.iwilldo.shared.ThemeVm

/*
 * The look (PLAN §5): dense and calm, no backgrounds or decorative
 * animation, dark and light, nature as a small coloured marker, member and
 * project colours on chips. The core picks the effective theme
 * ([ThemeVm.dark]: the user's choice, `System` resolved with what the shell
 * reported); the shell only maps it to Material 3.
 */

private val Light: ColorScheme =
    lightColorScheme(
        primary = Color(0xFF3F51B5),
        onPrimary = Color.White,
        primaryContainer = Color(0xFFDDE1FF),
        onPrimaryContainer = Color(0xFF00105C),
        secondaryContainer = Color(0xFFE2E1EC),
        surface = Color(0xFFFCFCFF),
        surfaceContainerLow = Color(0xFFF5F5FA),
        surfaceContainer = Color(0xFFEFEFF4),
        surfaceContainerHigh = Color(0xFFE9E9EF),
        surfaceContainerHighest = Color(0xFFE3E3E9),
        background = Color(0xFFFCFCFF),
    )

private val Dark: ColorScheme =
    darkColorScheme(
        primary = Color(0xFFB9C3FF),
        onPrimary = Color(0xFF08218A),
        primaryContainer = Color(0xFF2A3A9A),
        onPrimaryContainer = Color(0xFFDDE1FF),
        secondaryContainer = Color(0xFF3A3B47),
        surface = Color(0xFF131316),
        surfaceContainerLow = Color(0xFF1A1A1F),
        surfaceContainer = Color(0xFF1F1F24),
        surfaceContainerHigh = Color(0xFF29292E),
        surfaceContainerHighest = Color(0xFF343439),
        background = Color(0xFF131316),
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

/** Colours the scheme doesn't have: nature markers and the overdue accent. */
@Immutable
data class ExtraColors(val red: Color, val green: Color, val overdue: Color, val muted: Color)

private val LightExtra = ExtraColors(red = Color(0xFFD32F2F), green = Color(0xFF2E7D32), overdue = Color(0xFFC62828), muted = Color(0xFF75757E))
private val DarkExtra = ExtraColors(red = Color(0xFFEF5350), green = Color(0xFF66BB6A), overdue = Color(0xFFEF9A9A), muted = Color(0xFF9696A0))

val LocalExtraColors = staticCompositionLocalOf { LightExtra }

@Composable
fun IWillDoTheme(theme: ThemeVm, surface: Boolean = true, content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (theme.dark) Dark else Light, typography = DenseTypography) {
        androidx.compose.runtime.CompositionLocalProvider(LocalExtraColors provides if (theme.dark) DarkExtra else LightExtra) {
            if (surface) Surface(modifier = Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface, content = content) else content()
        }
    }
}

/** The nature marker's colour, or null for "unknown" (no marker). */
@Composable
fun natureColor(nature: NatureVm): Color? =
    when (nature) {
        NatureVm.RED -> LocalExtraColors.current.red
        NatureVm.GREEN -> LocalExtraColors.current.green
        NatureVm.UNKNOWN -> null
    }

/**
 * A colour the core names: one of the presets (`red orange yellow green
 * teal blue purple pink`, the fork's palette) or `#rrggbb`. Null for none
 * or anything else.
 */
fun presetColor(name: String?, dark: Boolean): Color? {
    if (name.isNullOrEmpty()) return null
    if (name.startsWith("#") && name.length == 7) {
        return name.substring(1).toLongOrNull(16)?.let { Color(0xFF000000 or it) }
    }
    val (light, night) =
        when (name) {
            "red" -> 0xFFE53935 to 0xFFEF7A78
            "orange" -> 0xFFF57C00 to 0xFFFFB061
            "yellow" -> 0xFFF9A825 to 0xFFFFD95A
            "green" -> 0xFF43A047 to 0xFF7BCB7F
            "teal" -> 0xFF00897B to 0xFF4DC2B3
            "blue" -> 0xFF1E88E5 to 0xFF72B6F2
            "purple" -> 0xFF8E24AA to 0xFFC27AD6
            "pink" -> 0xFFD81B60 to 0xFFF27AA3
            else -> return null
        }
    return Color(if (dark) night else light)
}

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

/** A selected row's background: the accent, lightly over the surface (clear in both themes, calm). */
@Composable
fun selectedTint(): Color = MaterialTheme.colorScheme.run { primary.copy(alpha = 0.16f).compositeOver(surface) }

/** Small label text for chips and meta lines. */
val ChipText: TextStyle
    @Composable get() = MaterialTheme.typography.labelSmall
