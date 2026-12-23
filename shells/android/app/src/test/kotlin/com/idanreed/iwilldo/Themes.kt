package com.idanreed.iwilldo

import com.idanreed.iwilldo.shared.OverlayVm
import com.idanreed.iwilldo.shared.PaletteChoiceVm
import com.idanreed.iwilldo.shared.PaletteName
import com.idanreed.iwilldo.shared.ThemeChoice
import com.idanreed.iwilldo.shared.ThemeVm
import com.idanreed.iwilldo.shared.ViewModel

/** The core's eight themes, as the settings fixture offers them. */
object Themes {
    val all: List<PaletteChoiceVm> by lazy {
        (FixtureJson.load<ViewModel>("overlay__settings").overlay as OverlayVm.Settings).value.palettes
    }

    fun vm(name: PaletteName, choice: ThemeChoice = ThemeChoice.SYSTEM): ThemeVm =
        all.single { it.name == name }.let { ThemeVm(choice, it.dark, name, it.palette) }
}

/** The view model as the core has it with the theme [name] on screen. */
fun ViewModel.themed(name: PaletteName): ViewModel {
    val shown = copy(theme = Themes.vm(name, theme.choice))
    val settings = (overlay as? OverlayVm.Settings)?.value ?: return shown
    return shown.copy(overlay = OverlayVm.Settings(settings.copy(palettes = settings.palettes.map { it.copy(selected = it.name == name) })))
}
