package com.idanreed.iwilldo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ListVm
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.Phase
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowVm
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.Source
import com.idanreed.iwilldo.shared.ViewModel

/**
 * The M2 bridge screen: a minimal view of the core's [ViewModel] (M3 C3
 * builds the real Plan and Sources destinations on the same bridge). It
 * shows the phase, the space and sync status, a quick-capture line, the
 * Today/Inbox/Stash sources with their lists, and the core's toast and
 * dialogs. Text fields are local until submitted; everything else is the
 * view model.
 */
@Composable
fun HomeScreen(view: ViewModel, send: (Event) -> Unit) {
    Box(Modifier.fillMaxSize().safeDrawingPadding()) {
        Column(modifier = Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Header(view, send)
            when (view.phase) {
                Phase.LOADING -> Text("Loading…", modifier = Modifier.testTag("loading"))
                Phase.WELCOME -> Welcome(send)
                Phase.READY -> Ready(view, send, Modifier.weight(1f))
            }
        }
        ToastBar(view.toast, send, Modifier.align(Alignment.BottomCenter))
    }
    DialogHost(view.dialog, send)
}

@Composable
private fun Header(view: ViewModel, send: (Event) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(Modifier.weight(1f)) {
            Text(
                view.space?.name ?: "IWillDo",
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.testTag("space"),
            )
            Text(
                view.sync.label,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.testTag("sync-status"),
            )
        }
        if (view.phase == Phase.READY) {
            OutlinedButton(
                onClick = { send(Event.Settings(SettingsEvent.SyncNow)) },
                modifier = Modifier.testTag("sync-now"),
            ) {
                Text("Sync")
            }
        }
    }
}

@Composable
private fun Welcome(send: (Event) -> Unit) {
    Text("Welcome to IWillDo. Sign in to sync your spaces.", modifier = Modifier.testTag("welcome"))
    Button(onClick = { send(Event.Settings(SettingsEvent.SignIn)) }, modifier = Modifier.testTag("sign-in")) {
        Text("Sign in")
    }
}

@Composable
private fun Ready(view: ViewModel, send: (Event) -> Unit, modifier: Modifier) {
    var text by rememberSaveable { mutableStateOf("") }
    val submit = {
        if (text.isNotBlank()) send(Event.Capture(text))
        text = ""
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(
            value = text,
            onValueChange = { text = it },
            label = { Text("Add a task (@today #project !r +stash)") },
            singleLine = true,
            modifier = Modifier.weight(1f).testTag("capture"),
        )
        Button(onClick = submit, modifier = Modifier.testTag("add")) { Text("Add") }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((label, source) in listOf("Today" to Source.Today, "Inbox" to Source.Inbox, "Stash" to Source.Stash)) {
            FilterChip(
                selected = view.sources.selected == source,
                onClick = { send(Event.Nav(NavEvent.SelectSource(source))) },
                label = { Text(label) },
                modifier = Modifier.testTag("source:$label"),
            )
        }
    }
    LazyColumn(modifier = modifier.fillMaxWidth().testTag("lists")) {
        for (list in view.sources.lists) {
            item(key = "header:${list.title}") { ListHeader(list) }
            items(list.rows + list.done, key = { "${list.title}:${it.row}" }) { row ->
                when (row.kind) {
                    RowKind.PLACEHOLDER ->
                        Text(
                            "No tasks",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(vertical = 8.dp).testTag("empty:${list.title}"),
                        )
                    else -> TaskRow(row) { send(Event.Pointer(PointerEvent.ToggleDone(row.row))) }
                }
            }
        }
    }
}

@Composable
private fun ListHeader(list: ListVm) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 12.dp, bottom = 4.dp)) {
        Text(list.title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
        Text(list.subtitle, style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
private fun TaskRow(row: RowVm, onToggle: () -> Unit) {
    val background = if (row.focused) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier =
            Modifier.fillMaxWidth()
                .background(background)
                .toggleable(value = row.done, role = Role.Checkbox, onValueChange = { onToggle() })
                .testTag("task:${row.title}")
                .padding(vertical = 4.dp),
    ) {
        Checkbox(checked = row.done, onCheckedChange = null)
        Column(Modifier.padding(start = 8.dp)) {
            Text(row.title, textDecoration = if (row.done) TextDecoration.LineThrough else TextDecoration.None)
            row.day?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
        }
    }
}
