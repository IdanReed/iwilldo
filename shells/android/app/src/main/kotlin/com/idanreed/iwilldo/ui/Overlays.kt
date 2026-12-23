package com.idanreed.iwilldo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.Modifiers
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.OverlayVm
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.TrashRowVm
import com.idanreed.iwilldo.shared.ViewModel

/** A full-screen view over the panes (search, trash, settings, help). */
@Composable
fun OverlayScreen(overlay: OverlayVm, vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    Pane(LocalShades.current.lists) {
        when (overlay) {
            is OverlayVm.Search -> SearchScreen(overlay, send, modifier)
            is OverlayVm.Trash -> TrashScreen(overlay, vm, send, modifier)
            is OverlayVm.Settings -> SettingsScreen(overlay.value, vm, send, modifier)
            is OverlayVm.Help -> HelpScreen(overlay, send, modifier)
        }
    }
}

@Composable
fun OverlayTopBar(title: String, send: (Event) -> Unit, actions: @Composable () -> Unit = {}) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 4.dp)) {
        IconButton(onClick = { send(Event.Nav(NavEvent.Back)) }, modifier = Modifier.testTag("overlay-back")) {
            Icon(Icons.Back, contentDescription = "Back")
        }
        Text(title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f).testTag("overlay-title"))
        actions()
    }
}

/** Search (PLAN §5): every keystroke is `NavEvent.SearchQuery`; a tap on a hit goes to the task. */
@Composable
private fun SearchScreen(search: OverlayVm.Search, send: (Event) -> Unit, modifier: Modifier) {
    var query by remember { mutableStateOf(TextFieldValue(search.query, TextRange(search.query.length))) }
    val focus = remember { FocusRequester() }
    val autoFocus = !LocalInlineDialogs.current
    LaunchedEffect(Unit) { if (autoFocus) runCatching { focus.requestFocus() } }
    Column(modifier.fillMaxSize().testTag("overlay:search")) {
        Box {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp)) {
                IconButton(onClick = { send(Event.Nav(NavEvent.Back)) }, modifier = Modifier.testTag("overlay-back")) {
                    Icon(Icons.Back, contentDescription = "Back")
                }
                TextField(
                    value = query,
                    onValueChange = {
                        val changed = it.text != query.text
                        query = it
                        if (changed) send(Event.Nav(NavEvent.SearchQuery(it.text)))
                    },
                    placeholder = { Text("Search tasks") },
                    singleLine = true,
                    colors =
                        TextFieldDefaults.colors(
                            focusedContainerColor = Color.Transparent,
                            unfocusedContainerColor = Color.Transparent,
                        ),
                    modifier = Modifier.weight(1f).focusRequester(focus).testTag("search-field"),
                )
            }
        }
        if (search.note.isNotEmpty()) {
            Text(
                search.note,
                style = MaterialTheme.typography.bodySmall,
                color = LocalShades.current.muted,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp).testTag("search-note"),
            )
        }
        LazyColumn(Modifier.weight(1f).testTag("search-results")) {
            items(search.results, key = { it.row.item.toString() }) { row ->
                TaskRow(
                    row,
                    RowActions(
                        toggle = { send(Event.Pointer(PointerEvent.ToggleDone(row.row))) },
                        tap = { send(Event.Pointer(PointerEvent.Activate(row.row))) },
                    ),
                )
            }
        }
    }
}

/** The trash: restore or delete forever (after the core's confirmation). */
@Composable
private fun TrashScreen(trash: OverlayVm.Trash, vm: ViewModel, send: (Event) -> Unit, modifier: Modifier) {
    val shades = LocalShades.current
    fun on(row: TrashRowVm, command: CommandId) {
        send(Event.Pointer(PointerEvent.Click(row.row, Modifiers(range = false, toggle = false))))
        send(Event.Command(command))
    }
    Column(modifier.fillMaxSize().testTag("overlay:trash")) {
        OverlayTopBar("Trash", send)
        if (trash.rows.isEmpty()) {
            // Nothing to list: the core's note where the list would be, not under an empty screen (T5 D11).
            Box(Modifier.weight(1f).fillMaxWidth().padding(top = 96.dp), contentAlignment = Alignment.TopCenter) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Icon(Icons.Delete, contentDescription = null, tint = LocalShades.current.muted, modifier = Modifier.size(40.dp))
                    Text(
                        trash.note,
                        style = MaterialTheme.typography.bodyLarge,
                        color = LocalShades.current.muted,
                        modifier = Modifier.padding(16.dp).testTag("trash-note"),
                    )
                }
            }
            return@Column
        }
        LazyColumn(Modifier.weight(1f)) {
            items(trash.rows, key = { it.row.item.toString() }) { row ->
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier =
                        Modifier.fillMaxWidth()
                            .padding(horizontal = CardMargin, vertical = CardGap / 2)
                            .clip(CardShape)
                            .background(if (row.selected) shades.cardSelected else shades.card)
                            .clickable {
                                send(Event.Pointer(PointerEvent.Click(row.row, Modifiers(range = false, toggle = vm.layout.selectMode))))
                            }
                            .heightIn(min = RowHeight)
                            .padding(start = 12.dp, end = 4.dp)
                            .testTag("trash:${row.title}"),
                ) {
                    Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
                        Text(
                            inlineMarkdown(row.title),
                            style = MaterialTheme.typography.bodyLarge,
                            color = if (row.done) shades.muted else shades.text,
                            textDecoration = if (row.done) TextDecoration.LineThrough else TextDecoration.None,
                        )
                        Text(row.subtitle, style = ChipText, color = LocalShades.current.muted)
                        row.home?.let { HomeChip(it) }
                    }
                    TextButton(onClick = { on(row, CommandId.RESTOREFROMTRASH) }, modifier = Modifier.testTag("restore:${row.title}")) { Text("Restore") }
                    TextButton(onClick = { on(row, CommandId.REMOVEFROMLIST) }, modifier = Modifier.testTag("purge:${row.title}")) {
                        // The confirmation's word, and the GUI's (T5 X8).
                        Text("Delete forever", color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
        Text(
            trash.note,
            style = MaterialTheme.typography.bodySmall,
            color = LocalShades.current.muted,
            modifier = Modifier.padding(16.dp).testTag("trash-note"),
        )
    }
}

/**
 * This shell's gestures (what Help explains on a touch screen, T5 D5):
 * (gesture, what it does). Each one sends the core's event; the words are
 * the shell's, since the gestures are.
 */
val Gestures: List<Pair<String, String>> =
    listOf(
        "Tap a task" to "Open its details: title, nature, day, checklist, description, repeat.",
        "Tap its box" to "Mark it done (again to undo).",
        "Long-press and drag" to "Move it: up and down a list, past a day's header to another day, onto a section or, on a tablet, onto another pane.",
        "Swipe it, or tap its calendar" to "The schedule sheet: today, tomorrow, a day this week, next Monday, the stash, the inbox, a date or a project.",
        "+" to "Add a task: its name and, if you like, a day and a place.",
        "Menu › Select tasks" to "Select mode: tap tasks to select them, then schedule, stash, move or trash them all (More has the rest).",
        "Undo on the snackbar" to "Take back the last move or removal (Undo and Redo are also in the menu).",
        "Done · n" to "Fold or unfold a section's done tasks.",
        "⋮ on a project" to "New project, folder or section, rename, icon and colour, move, delete.",
    )

/**
 * Help on a touch screen: the gestures. The core's help (`OverlayVm.Help`)
 * is its keyboard commands with the desktop's keys; Android has no keymap,
 * and the commands that apply on a phone are in the menus and the action
 * sheets, so the shell explains its gestures instead.
 */
@Suppress("UNUSED_PARAMETER")
@Composable
private fun HelpScreen(help: OverlayVm.Help, send: (Event) -> Unit, modifier: Modifier) {
    val muted = LocalShades.current.muted
    Column(modifier.fillMaxSize().testTag("overlay:help")) {
        OverlayTopBar("Help", send)
        LazyColumn(Modifier.weight(1f).padding(horizontal = 16.dp).testTag("help-list")) {
            item(key = "gestures") {
                Text("Gestures", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(top = 16.dp, bottom = 4.dp))
            }
            items(Gestures, key = { "gesture:${it.first}" }) { (gesture, meaning) ->
                Column(Modifier.fillMaxWidth().padding(vertical = 6.dp).testTag("gesture:$gesture")) {
                    Text(gesture, style = MaterialTheme.typography.bodyLarge)
                    Text(meaning, style = MaterialTheme.typography.bodyMedium, color = muted)
                }
            }
        }
    }
}
