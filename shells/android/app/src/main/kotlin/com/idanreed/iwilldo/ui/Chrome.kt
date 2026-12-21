package com.idanreed.iwilldo.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.DialogEvent
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ToastVm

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
        modifier = modifier.fillMaxWidth().padding(8.dp).testTag("toast"),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.padding(start = 16.dp, end = 8.dp, top = 4.dp, bottom = 4.dp),
        ) {
            Text(toast.message, modifier = Modifier.weight(1f).testTag("toast-message"))
            if (toast.undo) {
                TextButton(
                    onClick = { send(Event.Command(CommandId.UNDO)) },
                    modifier = Modifier.testTag("toast-undo"),
                ) {
                    Text("Undo", color = MaterialTheme.colorScheme.inversePrimary)
                }
            }
        }
    }
}

/**
 * The core's open dialog (`ViewModel.dialog`). Lists (the schedule sheet,
 * the project picker, the action menu) and the date picker's shortcuts are
 * bottom sheets; confirmations are alert dialogs. Every answer is a
 * `DialogEvent`; dismissing is `Cancel`. The rule and project editors and the
 * quick-add preview arrive with the full shell (M3).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DialogHost(dialog: DialogVm?, send: (Event) -> Unit) {
    val cancel = { send(Event.Dialog(DialogEvent.Cancel)) }
    when (dialog) {
        null -> {}
        is DialogVm.Choose ->
            ModalBottomSheet(
                onDismissRequest = cancel,
                sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
                modifier = Modifier.testTag("dialog:choose"),
            ) {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    Text(
                        dialog.title,
                        style = MaterialTheme.typography.titleMedium,
                        modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                    )
                    dialog.choices.forEachIndexed { index, choice ->
                        ListItem(
                            headlineContent = { Text(choice.label) },
                            supportingContent = choice.detail.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
                            modifier =
                                Modifier.fillMaxWidth()
                                    .clickable(enabled = choice.enabled) {
                                        send(Event.Dialog(DialogEvent.Choose(index.toUInt())))
                                    }
                                    .alpha(if (choice.enabled) 1f else 0.38f)
                                    .testTag("choice:${choice.label}"),
                        )
                    }
                }
            }
        is DialogVm.Date ->
            ModalBottomSheet(
                onDismissRequest = cancel,
                sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
                modifier = Modifier.testTag("dialog:date"),
            ) {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    Text(
                        dialog.title,
                        style = MaterialTheme.typography.titleMedium,
                        modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                    )
                    for (quick in dialog.quick) {
                        ListItem(
                            headlineContent = { Text(quick.label) },
                            supportingContent = { Text(quick.date) },
                            modifier =
                                Modifier.fillMaxWidth()
                                    .clickable { send(Event.Dialog(DialogEvent.Date(quick.date))) }
                                    .testTag("date:${quick.label}"),
                        )
                    }
                    if (dialog.selected != null) {
                        ListItem(
                            headlineContent = { Text("No date") },
                            modifier =
                                Modifier.fillMaxWidth()
                                    .clickable { send(Event.Dialog(DialogEvent.Date(null))) }
                                    .testTag("date:clear"),
                        )
                    }
                }
            }
        is DialogVm.Confirm ->
            AlertDialog(
                onDismissRequest = cancel,
                title = { Text(dialog.title) },
                text = { Text(dialog.message) },
                confirmButton = {
                    TextButton(
                        onClick = { send(Event.Dialog(DialogEvent.Confirm)) },
                        modifier = Modifier.testTag("dialog-confirm"),
                    ) {
                        Text(
                            dialog.confirm,
                            color =
                                if (dialog.destructive) MaterialTheme.colorScheme.error
                                else MaterialTheme.colorScheme.primary,
                        )
                    }
                },
                dismissButton = {
                    TextButton(onClick = cancel, modifier = Modifier.testTag("dialog-cancel")) { Text("Cancel") }
                },
            )
        is DialogVm.Rule,
        is DialogVm.Project,
        is DialogVm.Capture ->
            AlertDialog(
                onDismissRequest = cancel,
                text = { Text("This editor comes with the full app.") },
                confirmButton = {
                    TextButton(onClick = cancel, modifier = Modifier.testTag("dialog-cancel")) { Text("Close") }
                },
            )
    }
}
