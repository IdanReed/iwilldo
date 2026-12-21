package com.idanreed.iwilldo.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import com.idanreed.iwilldo.shared.AppEvent
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ThemeVm

/**
 * Material 3 in the core's effective theme ([ThemeVm.dark]: the user's
 * choice, `System` resolved with what the shell reports). The system's
 * setting is reported with `AppEvent.SystemTheme` whenever it changes.
 */
@Composable
fun IWillDoTheme(theme: ThemeVm, send: (Event) -> Unit, content: @Composable () -> Unit) {
    val systemDark = isSystemInDarkTheme()
    val currentSend by rememberUpdatedState(send)
    LaunchedEffect(systemDark) { currentSend(Event.App(AppEvent.SystemTheme(systemDark))) }
    MaterialTheme(colorScheme = if (theme.dark) darkColorScheme() else lightColorScheme()) {
        Surface(modifier = Modifier.fillMaxSize(), content = content)
    }
}
