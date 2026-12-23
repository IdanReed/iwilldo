package com.idanreed.iwilldo.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.AccountVm
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.PaletteChoiceVm
import com.idanreed.iwilldo.shared.PaletteName
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.SettingsVm
import com.idanreed.iwilldo.shared.ThemeChoice
import com.idanreed.iwilldo.shared.ViewModel

/**
 * Settings (PLAN §5): the account, the server (debug builds: and the OIDC
 * issuer), sync, the theme, the current space (rename, members, invites,
 * delete), switching and creating spaces, the profile, agent tokens. Each
 * action is one `SettingsEvent`; results and errors are the core's.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SettingsScreen(settings: SettingsVm, vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    fun settings(event: SettingsEvent) = send(Event.Settings(event))
    val dark = vm.theme.dark
    Column(modifier.fillMaxSize().testTag("overlay:settings")) {
        OverlayTopBar("Settings", send)
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
            settings.error?.let {
                Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
                    Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(12.dp).testTag("settings-error"))
                }
            }

            Section("Account") {
                when (val account = settings.account) {
                    AccountVm.SignedOut -> {
                        Text("Not signed in. Sign in to sync your spaces.", style = MaterialTheme.typography.bodyMedium)
                        Button(onClick = { settings(SettingsEvent.SignIn) }, modifier = Modifier.testTag("sign-in")) { Text("Sign in") }
                    }
                    AccountVm.SigningIn -> Text("Signing in…", modifier = Modifier.testTag("signing-in"))
                    is AccountVm.SignedIn -> {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            AssigneeChip(com.idanreed.iwilldo.shared.ChipVm(account.name, account.name.take(1).uppercase(), account.color))
                            Column(Modifier.weight(1f).padding(start = 8.dp)) {
                                Text(account.name, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("account-name"))
                                Text(account.email, style = ChipText, color = LocalShades.current.muted)
                            }
                            OutlinedButton(onClick = { settings(SettingsEvent.SignOut) }, modifier = Modifier.testTag("sign-out")) { Text("Sign out") }
                        }
                        Profile(account, dark) { name, color -> settings(SettingsEvent.SetProfile(name, color)) }
                    }
                }
            }

            Section("Sync") {
                Text(vm.sync.label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.testTag("settings-sync"))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = { settings(SettingsEvent.SyncNow) }, modifier = Modifier.testTag("sync-now")) { Text("Sync now") }
                }
                // Debug builds may point at another server and issuer (PLAN §4).
                if (settings.issuer != null) {
                    var server by remember(settings.serverUrl) { mutableStateOf(settings.serverUrl) }
                    var issuer by remember(settings.issuer) { mutableStateOf(settings.issuer.orEmpty()) }
                    OutlinedTextField(server, { server = it }, label = { Text("Server") }, singleLine = true, modifier = Modifier.fillMaxWidth().testTag("server-url"))
                    OutlinedTextField(issuer, { issuer = it }, label = { Text("Sign-in issuer") }, singleLine = true, modifier = Modifier.fillMaxWidth().testTag("server-issuer"))
                    TextButton(onClick = { settings(SettingsEvent.SetServer(server.trim(), issuer.trim())) }, modifier = Modifier.testTag("server-save")) {
                        Text("Use this server")
                    }
                } else {
                    Text(settings.serverUrl, style = ChipText, color = LocalShades.current.muted, modifier = Modifier.testTag("server-url-label"))
                }
            }

            Section("Theme") {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    ThemeChoice.entries.forEachIndexed { i, choice ->
                        SegmentedButton(
                            selected = settings.theme == choice,
                            onClick = { settings(SettingsEvent.SetTheme(choice)) },
                            shape = SegmentedButtonDefaults.itemShape(i, ThemeChoice.entries.size),
                            icon = {},
                            modifier = Modifier.testTag("theme:${choice.name.lowercase()}"),
                        ) {
                            Text(choice.name.lowercase().replaceFirstChar { it.uppercase() })
                        }
                    }
                }
                Palettes(settings.palettes) { settings(SettingsEvent.SetPalette(it)) }
            }

            settings.space?.let { space ->
                Section("Space") {
                    if (space.isOwner) {
                        var name by remember(space.name) { mutableStateOf(space.name) }
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            OutlinedTextField(name, { name = it }, label = { Text("Name") }, singleLine = true, modifier = Modifier.weight(1f).testTag("space-name"))
                            TextButton(onClick = { settings(SettingsEvent.RenameSpace(name.trim())) }, enabled = name.trim() != space.name) { Text("Rename") }
                        }
                    } else {
                        Text(space.name, style = MaterialTheme.typography.bodyLarge)
                    }
                    Text("Members", style = MaterialTheme.typography.labelLarge)
                    // Signed out, the only member is this device's placeholder ("me · owner"): say what
                    // sharing needs instead (T5 D20).
                    val signedOut = settings.account == AccountVm.SignedOut
                    if (signedOut) {
                        Text(
                            "Sign in to share this space with others.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = LocalShades.current.muted,
                            modifier = Modifier.testTag("members-signed-out"),
                        )
                    }
                    for (member in space.members.takeUnless { signedOut }.orEmpty()) {
                        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().testTag("member:${member.chip.label}")) {
                            AssigneeChip(member.chip)
                            Column(Modifier.weight(1f).padding(start = 8.dp)) {
                                Text(
                                    member.chip.label + (if (member.isYou) " (you)" else "") + (if (member.isOwner) " · owner" else ""),
                                    style = MaterialTheme.typography.bodyMedium,
                                )
                                Text(member.email, style = ChipText, color = LocalShades.current.muted)
                            }
                            if (space.isOwner && !member.isOwner) {
                                TextButton(onClick = { settings(SettingsEvent.RemoveMember(member.user)) }) {
                                    Text("Remove", color = MaterialTheme.colorScheme.error)
                                }
                            }
                        }
                    }
                    for (invite in space.invites.takeUnless { signedOut }.orEmpty()) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("Invited: $invite", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                            if (space.isOwner) TextButton(onClick = { settings(SettingsEvent.CancelInvite(invite)) }) { Text("Cancel") }
                        }
                    }
                    if (space.isOwner) {
                        var username by remember { mutableStateOf("") }
                        // Invites go through the server: signed out, there is nobody to invite yet.
                        if (!signedOut) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                OutlinedTextField(username, { username = it }, label = { Text("Invite by username") }, singleLine = true, modifier = Modifier.weight(1f).testTag("invite-username"))
                                TextButton(
                                    onClick = {
                                        settings(SettingsEvent.Invite(username.trim()))
                                        username = ""
                                    },
                                    enabled = username.isNotBlank(),
                                    modifier = Modifier.testTag("invite"),
                                ) {
                                    Text("Invite")
                                }
                            }
                        }
                        TextButton(onClick = { settings(SettingsEvent.DeleteSpace) }, modifier = Modifier.testTag("delete-space")) {
                            Text("Delete this space", color = MaterialTheme.colorScheme.error)
                        }
                    }
                }
            }

            Section("Spaces") {
                vm.space?.let { current ->
                    Text("Current: ${current.name}", style = MaterialTheme.typography.bodyMedium)
                    for (other in current.others) {
                        TextButton(onClick = { settings(SettingsEvent.SwitchSpace(other.id)) }, modifier = Modifier.testTag("switch:${other.name}")) {
                            Text("Switch to ${other.name}")
                        }
                    }
                }
                var newSpace by remember { mutableStateOf("") }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(newSpace, { newSpace = it }, label = { Text("New space") }, singleLine = true, modifier = Modifier.weight(1f).testTag("new-space"))
                    TextButton(
                        onClick = {
                            settings(SettingsEvent.CreateSpace(newSpace.trim()))
                            newSpace = ""
                        },
                        enabled = newSpace.isNotBlank(),
                    ) {
                        Text("Create")
                    }
                }
            }

            Section("Agent tokens") {
                Text("For Claude Code's MCP and the REST helper.", style = ChipText, color = LocalShades.current.muted)
                settings.newToken?.let { token ->
                    val context = LocalContext.current
                    Surface(color = MaterialTheme.colorScheme.tertiaryContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp)) {
                            Text("Copy this token now: it is shown once.", style = MaterialTheme.typography.labelMedium)
                            Text(token, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("new-token"))
                            Row {
                                TextButton(onClick = {
                                    context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText("IWillDo token", token))
                                }) { Text("Copy") }
                                TextButton(onClick = { settings(SettingsEvent.DismissToken) }) { Text("Done") }
                            }
                        }
                    }
                }
                for (token in settings.tokens) {
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.testTag("token:${token.name}")) {
                        Column(Modifier.weight(1f)) {
                            Text(token.name, style = MaterialTheme.typography.bodyMedium)
                            Text(token.created, style = ChipText, color = LocalShades.current.muted)
                        }
                        TextButton(onClick = { settings(SettingsEvent.RevokeToken(token.agent)) }) { Text("Revoke", color = MaterialTheme.colorScheme.error) }
                    }
                }
                var tokenName by remember { mutableStateOf("") }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(tokenName, { tokenName = it }, label = { Text("Token name") }, singleLine = true, modifier = Modifier.weight(1f).testTag("token-name"))
                    TextButton(
                        onClick = {
                            settings(SettingsEvent.CreateToken(tokenName.trim()))
                            tokenName = ""
                        },
                        enabled = tokenName.isNotBlank(),
                        modifier = Modifier.testTag("create-token"),
                    ) {
                        Text("Create")
                    }
                }
            }

            Section("About") { Text(settings.about, style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("about")) }
            Spacer(Modifier.height(32.dp))
        }
    }
}

@Composable
private fun Section(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(title, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
        content()
    }
    HorizontalDivider()
}

/**
 * The colour themes (docs/layout.md §Themes), the dark ones first, each a
 * tile in its own colours: its name on a task's block on the plan's shade.
 * Picking one is `SetPalette`; the core makes it its side's theme.
 */
@Composable
private fun Palettes(palettes: List<PaletteChoiceVm>, pick: (PaletteName) -> Unit) {
    Column(Modifier.fillMaxWidth().selectableGroup(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((dark, side) in palettes.groupBy { it.dark }) {
            Text(if (dark) "Dark themes" else "Light themes", style = MaterialTheme.typography.labelLarge)
            for (pair in side.chunked(2)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (choice in pair) PaletteTile(choice, Modifier.weight(1f)) { pick(choice.name) }
                    if (pair.size == 1) Spacer(Modifier.weight(1f))
                }
            }
        }
    }
}

@Composable
private fun PaletteTile(choice: PaletteChoiceVm, modifier: Modifier, onPick: () -> Unit) {
    val own = remember(choice.palette) { shadesOf(choice.palette, choice.dark) }
    val shades = LocalShades.current
    Box(
        modifier
            .clip(CardShape)
            .background(own.plan)
            .border(if (choice.selected) 2.dp else 1.dp, if (choice.selected) shades.accent else shades.border, CardShape)
            .selectable(selected = choice.selected, role = Role.RadioButton, onClick = onPick)
            .padding(8.dp)
            .testTag("palette:${choice.name.name.lowercase()}")
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier.fillMaxWidth().heightIn(min = 36.dp).background(own.card, RoundedCornerShape(6.dp)).padding(horizontal = 8.dp, vertical = 4.dp),
        ) {
            Box(Modifier.size(10.dp).background(own.accent, CircleShape))
            Text(choice.label, style = MaterialTheme.typography.bodySmall, color = own.text, modifier = Modifier.weight(1f))
            if (choice.selected) Icon(Icons.Check, contentDescription = null, tint = own.accent, modifier = Modifier.size(18.dp))
        }
    }
}

/** The member profile: the name others see and a colour (a preset, or none). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Profile(account: AccountVm.SignedIn, dark: Boolean, save: (String, String) -> Unit) {
    var name by remember(account.name) { mutableStateOf(account.name) }
    var color by remember(account.color) { mutableStateOf(account.color.orEmpty()) }
    OutlinedTextField(name, { name = it }, label = { Text("Your name") }, singleLine = true, modifier = Modifier.fillMaxWidth().testTag("profile-name"))
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        ColorSwatch(null, color.isEmpty(), dark, "profile-color:none") { color = "" }
        for (c in listOf("red", "orange", "yellow", "green", "teal", "blue", "purple", "pink")) {
            ColorSwatch(c, color == c, dark, "profile-color:$c") { color = c }
        }
    }
    TextButton(
        onClick = { save(name.trim(), color) },
        enabled = name.trim() != account.name || color != account.color.orEmpty(),
        modifier = Modifier.testTag("profile-save"),
    ) {
        Text("Save profile")
    }
}
