package com.idanreed.iwilldo.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.ActionVm
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.SelectionVm
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.Source
import com.idanreed.iwilldo.shared.SyncState
import com.idanreed.iwilldo.shared.ToastVm
import com.idanreed.iwilldo.shared.ViewModel

/**
 * The core's toast: its message and, after destructive actions and moves,
 * an Undo button (PLAN §5: "an undo snackbar follows every destructive
 * action or move"). The core decides when it goes away.
 */
@Composable
fun ToastBar(toast: ToastVm?, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    toast ?: return
    Surface(
        color = MaterialTheme.colorScheme.inverseSurface,
        contentColor = MaterialTheme.colorScheme.inverseOnSurface,
        shape = MaterialTheme.shapes.small,
        border = BorderStroke(1.dp, LocalShades.current.border),
        shadowElevation = 4.dp,
        modifier = modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp).testTag("toast"),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.padding(start = 16.dp, end = 8.dp, top = 2.dp, bottom = 2.dp).height(40.dp),
        ) {
            Text(toast.message, modifier = Modifier.weight(1f).testTag("toast-message"), maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (toast.undo) {
                TextButton(onClick = { send(Event.Command(CommandId.UNDO)) }, modifier = Modifier.testTag("toast-undo")) {
                    Text("Undo", color = MaterialTheme.colorScheme.inversePrimary)
                }
            }
        }
    }
}

/**
 * The app bar: the space and its sync status, Yours/All (shared spaces),
 * search, and the menu (undo, redo, select, sync, trash, settings, help).
 */
@Composable
fun MainTopBar(
    vm: ViewModel,
    send: (Event) -> Unit,
    navigation: (@Composable () -> Unit)? = null,
    add: Boolean = false,
    /** The wide layout: the menu also shows or hides the sources pane and the stash beside it. */
    wide: Boolean = false,
) {
    Surface(color = LocalShades.current.window, modifier = Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.height(56.dp).padding(horizontal = 4.dp)) {
            if (navigation != null) navigation() else Box(Modifier.size(12.dp))
            Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
                Text(
                    vm.space?.name ?: "IWillDo",
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.testTag("space"),
                )
                SyncLabel(vm, send)
            }
            if (vm.space?.shared == true) {
                FilterChip(
                    selected = vm.space?.yoursOnly == true,
                    onClick = { send(Event.Command(CommandId.TOGGLEYOURS)) },
                    label = { Text(if (vm.space?.yoursOnly == true) "Yours" else "All") },
                    modifier = Modifier.padding(horizontal = 4.dp).testTag("yours"),
                )
            }
            if (add) AddButton(send, Modifier.padding(horizontal = 4.dp))
            IconButton(onClick = { send(Event.Nav(NavEvent.OpenSearch)) }, modifier = Modifier.testTag("search")) {
                Icon(Icons.Search, contentDescription = "Search")
            }
            OverflowMenu(vm, send, wide)
        }
    }
}

/** "Synced just now", "Offline · 3 changes waiting"; a tap syncs now. */
@Composable
fun SyncLabel(vm: ViewModel, send: (Event) -> Unit) {
    val extra = LocalShades.current
    val color =
        when (vm.sync.state) {
            SyncState.ERROR -> extra.danger
            else -> extra.muted
        }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.clickable { send(Event.Settings(SettingsEvent.SyncNow)) },
    ) {
        if (vm.sync.state == SyncState.OFFLINE) Icon(Icons.CloudOff, null, tint = color, modifier = Modifier.size(12.dp).padding(end = 2.dp))
        Text(
            vm.sync.label,
            style = MaterialTheme.typography.labelSmall,
            color = color,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.testTag("sync-status"),
        )
    }
}

@Composable
private fun OverflowMenu(vm: ViewModel, send: (Event) -> Unit, wide: Boolean) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { open = true }, modifier = Modifier.testTag("menu")) { Icon(Icons.More, contentDescription = "More") }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            fun item(label: String, tag: String, icon: ImageVector? = null, event: Event): @Composable () -> Unit = {
                DropdownMenuItem(
                    text = { Text(label) },
                    leadingIcon = icon?.let { { Icon(it, null) } },
                    onClick = {
                        open = false
                        send(event)
                    },
                    modifier = Modifier.testTag("menu:$tag"),
                )
            }
            item("Undo", "undo", Icons.Undo, Event.Command(CommandId.UNDO))()
            item("Redo", "redo", Icons.Redo, Event.Command(CommandId.REDO))()
            HorizontalDivider()
            item("Select tasks", "select", Icons.Select, Event.Nav(NavEvent.SelectMode(true)))()
            if (wide) {
                // The core's sources pane (off in zen); turning it on ends zen.
                val shown = vm.layout.sourcesVisible
                item(if (shown) "Hide the sources" else "Show the sources", "sources", Icons.Project, Event.Command(CommandId.TOGGLESOURCES))()
                // The stash beside the selected source; the Stash selected is that list already.
                if (shown && vm.sources.selected !is Source.Stash) {
                    item(if (vm.sources.stash != null) "Close the stash" else "Open the stash", "stash", Icons.Stash, Event.Command(CommandId.TOGGLESTASH))()
                }
            }
            item("Sync now", "sync", Icons.Sync, Event.Settings(SettingsEvent.SyncNow))()
            item("Trash", "trash", Icons.Delete, Event.Nav(NavEvent.OpenTrash))()
            item("Settings", "settings", null, Event.Nav(NavEvent.OpenSettings))()
            item("Help", "help", null, Event.Command(CommandId.HELP))()
        }
    }
}

/** Select mode's bar: the count and a way out (`NavEvent.SelectMode(false)`). */
@Composable
fun SelectTopBar(selection: SelectionVm, send: (Event) -> Unit) {
    Surface(color = MaterialTheme.colorScheme.secondaryContainer, modifier = Modifier.fillMaxWidth().testTag("select-bar")) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.height(56.dp).padding(horizontal = 4.dp)) {
            IconButton(onClick = { send(Event.Nav(NavEvent.SelectMode(false))) }, modifier = Modifier.testTag("select-close")) {
                Icon(Icons.Close, contentDescription = "Done selecting")
            }
            Text(
                selection.label.ifEmpty { "Tap tasks to select them" },
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.weight(1f).testTag("select-label"),
            )
        }
    }
}

/**
 * The bulk commands select mode's bar shows as buttons, in this order, with
 * their icon and a short label; every other action of the core's is in the
 * bar's overflow menu.
 */
private val PrimaryBulk: List<Triple<CommandId, ImageVector, String>> =
    listOf(
        Triple(CommandId.PICKDATE, Icons.Event, "Schedule"),
        Triple(CommandId.STASH, Icons.Stash, "Stash"),
        Triple(CommandId.MOVETOPROJECT, Icons.MoveTo, "Move"),
        Triple(CommandId.TRASH, Icons.Delete, "Trash"),
    )

/** The selection's actions as (the bar's buttons, the overflow menu's entries), in the core's order. */
fun splitBulkActions(actions: List<ActionVm>): Pair<List<ActionVm>, List<ActionVm>> {
    val primary = PrimaryBulk.mapNotNull { (command, _, _) -> actions.firstOrNull { it.command == command } }
    return primary to actions.filterNot { it in primary }
}

/**
 * The bulk actions the core offers for the selection (`SelectionVm.actions`):
 * schedule, stash, move and trash as buttons, and a More menu with the rest
 * (done, today, reset, assign, nature, copy, cut, delete), so every action
 * is in reach on a phone's width.
 */
@Composable
fun SelectActions(selection: SelectionVm, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    if (selection.actions.isEmpty()) return
    val (primary, rest) = splitBulkActions(selection.actions)
    Surface(color = LocalShades.current.window, modifier = modifier.fillMaxWidth().testTag("bulk-bar")) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceEvenly,
            modifier = Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 4.dp),
        ) {
            for (action in primary) {
                val (_, icon, short) = PrimaryBulk.first { it.first == action.command }
                BulkButton(icon, short, action.label, action.enabled, "bulk:${action.label}") { send(Event.Command(action.command)) }
            }
            if (rest.isNotEmpty()) {
                var open by remember { mutableStateOf(false) }
                Box {
                    BulkButton(Icons.More, "More", "More actions", true, "bulk-more") { open = true }
                    DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                        for (action in rest) {
                            DropdownMenuItem(
                                text = { Text(action.label) },
                                enabled = action.enabled,
                                onClick = {
                                    open = false
                                    send(Event.Command(action.command))
                                },
                                modifier = Modifier.testTag("bulk:${action.label}"),
                            )
                        }
                    }
                }
            }
        }
    }
}

/** One of select mode's buttons: an icon over a short label. */
@Composable
private fun BulkButton(icon: ImageVector, short: String, description: String, enabled: Boolean, tag: String, onClick: () -> Unit) {
    val color = if (enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f)
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
        modifier =
            Modifier.clip(MaterialTheme.shapes.medium)
                .clickable(enabled = enabled, onClickLabel = description, onClick = onClick)
                .semantics { contentDescription = description }
                .widthIn(min = 64.dp)
                .padding(horizontal = 8.dp, vertical = 6.dp)
                .testTag(tag),
    ) {
        Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(22.dp))
        Text(short, style = MaterialTheme.typography.labelSmall, color = color, maxLines = 1)
    }
}

/** "2 cut": paste them after the focused row, or let go. */
@Composable
fun ClipboardBanner(selection: SelectionVm, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val label = selection.clipboard ?: return
    Row(
        verticalAlignment = Alignment.CenterVertically,
        // Neutral, not an error: a cut is a pending move.
        modifier =
            modifier.fillMaxWidth().background(MaterialTheme.colorScheme.secondaryContainer).padding(horizontal = 16.dp).height(40.dp).testTag("clipboard-banner"),
    ) {
        Text(label, style = MaterialTheme.typography.labelLarge, modifier = Modifier.weight(1f).testTag("clipboard"))
        TextButton(onClick = { send(Event.Command(CommandId.PASTE)) }, modifier = Modifier.testTag("paste")) { Text("Paste") }
        TextButton(onClick = { send(Event.Command(CommandId.ESCAPE)) }) { Text("Cancel") }
    }
}

/** A small header above a pane's list (the plan's week, the selected source). */
@Composable
fun PaneHeader(content: @Composable RowScope.() -> Unit) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().height(48.dp).background(LocalPane.current).padding(horizontal = 4.dp),
    ) {
        content()
    }
}
