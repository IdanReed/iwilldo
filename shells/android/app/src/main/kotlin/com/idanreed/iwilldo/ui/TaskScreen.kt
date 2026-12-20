package com.idanreed.iwilldo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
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
import com.idanreed.iwilldo.shared.ListId
import com.idanreed.iwilldo.shared.ListVm
import com.idanreed.iwilldo.shared.TaskVm
import com.idanreed.iwilldo.shared.ViewModel

@Composable
fun IWillDoTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
        Surface(modifier = Modifier.fillMaxSize(), content = content)
    }
}

/**
 * The M0 spike screen: the core's two lists, a field to add to the Inbox,
 * tap to toggle, and a server check. Text fields are local until submitted;
 * everything else is the view model.
 */
@Composable
fun TaskScreen(view: ViewModel, send: (Event) -> Unit) {
    var title by rememberSaveable { mutableStateOf("") }
    var serverUrl by rememberSaveable { mutableStateOf("") }

    Column(
        modifier = Modifier.fillMaxSize().safeDrawingPadding().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = title,
                onValueChange = { title = it },
                label = { Text("New task") },
                singleLine = true,
                modifier = Modifier.weight(1f).testTag("new-task"),
            )
            Button(
                onClick = {
                    send(Event.Add(ListId.INBOX, title))
                    title = ""
                },
                modifier = Modifier.testTag("add"),
            ) {
                Text("Add")
            }
        }

        view.error?.let { error ->
            Text(error, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("error"))
        }

        LazyColumn(modifier = Modifier.weight(1f).fillMaxWidth().testTag("lists")) {
            for (list in view.lists) {
                item(key = "header:${list.id}") { ListHeader(list) }
                if (list.tasks.isEmpty()) {
                    item(key = "empty:${list.id}") {
                        Text(
                            "No tasks",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(vertical = 8.dp),
                        )
                    }
                }
                items(list.tasks, key = { it.id }) { task ->
                    TaskRow(task, onToggle = { send(Event.Toggle(task.id)) })
                }
            }
        }

        HorizontalDivider()
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = serverUrl,
                onValueChange = { serverUrl = it },
                label = { Text("Server URL") },
                singleLine = true,
                modifier = Modifier.weight(1f).testTag("server-url"),
            )
            OutlinedButton(onClick = { send(Event.CheckServer(serverUrl)) }, modifier = Modifier.testTag("check-server")) {
                Text("Check server")
            }
        }
        Text(view.server, style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("server-status"))
    }
}

@Composable
private fun ListHeader(list: ListVm) {
    Text(
        list.title,
        style = MaterialTheme.typography.titleMedium,
        modifier = Modifier.padding(top = 12.dp, bottom = 4.dp).testTag("header:${list.title}"),
    )
}

@Composable
private fun TaskRow(task: TaskVm, onToggle: () -> Unit) {
    val focused = if (task.focused) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier =
            Modifier.fillMaxWidth()
                .background(focused)
                .toggleable(value = task.done, role = Role.Checkbox, onValueChange = { onToggle() })
                .testTag("task:${task.title}")
                .padding(vertical = 4.dp),
    ) {
        Checkbox(checked = task.done, onCheckedChange = null)
        Text(
            task.title,
            textDecoration = if (task.done) TextDecoration.LineThrough else TextDecoration.None,
            modifier = Modifier.padding(start = 8.dp),
        )
    }
}
