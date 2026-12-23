package com.idanreed.iwilldo.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.DialogEvent
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.shared.EditEvent
import com.idanreed.iwilldo.shared.EditKind
import com.idanreed.iwilldo.shared.EditingVm
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ViewModel

/**
 * The editor and the toast over the screen. An editor sits on the keyboard
 * with the toast above it. The capture sheet has a fixed top instead, so
 * that nothing in it moves when the keyboard opens (a tap on its way to
 * "Tomorrow" would land on a place), and the toast lies over its end.
 */
@Composable
fun EditorLayer(editing: EditingVm?, vm: ViewModel, send: (Event) -> Unit, toast: Modifier = Modifier, autoFocus: Boolean = !LocalInlineDialogs.current) {
    val sheet = captureSheet(editing, vm.dialog) != null
    Box(Modifier.fillMaxSize().statusBarsPadding(), contentAlignment = Alignment.BottomCenter) {
        Column(
            if (sheet) Modifier.fillMaxSize().padding(top = SheetTop) else Modifier.fillMaxWidth(),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            if (!sheet) ToastBar(vm.toast, send, Modifier.navigationBarsPadding().then(toast))
            editing?.let { EditorHost(it, vm.dialog, send, autoFocus = autoFocus) }
        }
        if (sheet) ToastBar(vm.toast, send, Modifier.navigationBarsPadding().imePadding().then(toast))
    }
}

/** What shows above the capture sheet: the screen it is over, and room to tap it away. */
private val SheetTop = 24.dp

/**
 * The core's open editor (`ViewModel.editing`): a text field seeded with
 * its text, anchored above the keyboard. The typed text stays here until
 * it is submitted (`EditEvent.Submit`, or `SubmitAndNext` to chain new
 * tasks and checklist items); the quick-add editor also sends every
 * keystroke (`DialogEvent.Filter`) so the core can preview what it will
 * create, and is the [CaptureSheet] once the replica is loaded. Validation
 * errors are the core's (`EditingVm.error`).
 */
@Composable
fun EditorHost(editing: EditingVm, dialog: DialogVm?, send: (Event) -> Unit, modifier: Modifier = Modifier, autoFocus: Boolean = !LocalInlineDialogs.current) {
    var value by
        remember(editing.kind, editing.row, editing.text) {
            mutableStateOf(TextFieldValue(editing.text, TextRange(editing.text.length)))
        }
    val focus = remember { FocusRequester() }
    val sheet = captureSheet(editing, dialog)
    if (autoFocus) LaunchedEffect(editing.kind, editing.row, sheet != null) { runCatching { focus.requestFocus() } }
    val onChange: (TextFieldValue) -> Unit = {
        val changed = it.text != value.text
        value = it
        if (changed && editing.kind == EditKind.CAPTURE) send(Event.Dialog(DialogEvent.Filter(it.text)))
    }
    if (sheet != null) {
        CaptureSheet(sheet, editing, value, onChange, focus, send, modifier)
        return
    }
    val chains = editing.kind in setOf(EditKind.NEWTASK, EditKind.NEWCHECKLISTITEM, EditKind.CHECKLISTITEM)
    val submit = { send(Event.Edit(EditEvent.Submit(value.text))) }
    val next = { send(Event.Edit(EditEvent.SubmitAndNext(value.text))) }
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shadowElevation = 8.dp,
        modifier = modifier.fillMaxWidth().testTag("editor"),
    ) {
        Column(Modifier.navigationBarsPadding().imePadding().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(editorTitle(editing.kind), style = MaterialTheme.typography.titleSmall, modifier = Modifier.testTag("editor-title"))
            if (dialog is DialogVm.Capture && dialog.preview.isNotEmpty()) {
                Column(Modifier.testTag("capture-preview")) {
                    for (line in dialog.preview) {
                        Text(line, style = MaterialTheme.typography.bodySmall, color = LocalShades.current.muted)
                    }
                }
            }
            OutlinedTextField(
                value = value,
                onValueChange = onChange,
                placeholder = { Text(editing.placeholder) },
                singleLine = !editing.multiline,
                minLines = if (editing.multiline) 5 else 1,
                maxLines = if (editing.multiline) 12 else 1,
                isError = editing.error != null,
                supportingText = editing.error?.let { e -> { Text(e, modifier = Modifier.testTag("editor-error")) } },
                keyboardOptions =
                    KeyboardOptions(
                        capitalization = KeyboardCapitalization.Sentences,
                        imeAction = if (editing.multiline) ImeAction.Default else if (chains) ImeAction.Next else ImeAction.Done,
                    ),
                keyboardActions = KeyboardActions(onDone = { submit() }, onNext = { next() }),
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).focusRequester(focus).testTag("editor-field"),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Spacer(Modifier.weight(1f))
                TextButton(onClick = { send(Event.Edit(EditEvent.Cancel)) }, modifier = Modifier.testTag("editor-cancel")) { Text("Cancel") }
                if (chains) {
                    TextButton(onClick = next, modifier = Modifier.testTag("editor-next")) { Text("Save + next") }
                }
                Button(onClick = submit, modifier = Modifier.testTag("editor-save")) { Text(if (editing.kind == EditKind.CAPTURE) "Add" else "Save") }
            }
        }
    }
}

private fun editorTitle(kind: EditKind): String =
    when (kind) {
        EditKind.TITLE -> "Title"
        EditKind.DESCRIPTION -> "Description (Markdown)"
        EditKind.NEWTASK -> "New task"
        EditKind.CHECKLISTITEM -> "Checklist item"
        EditKind.NEWCHECKLISTITEM -> "New checklist item"
        EditKind.TREETITLE -> "Rename"
        EditKind.NEWSECTION -> "New section"
        EditKind.NEWFOLDER -> "New folder"
        EditKind.NEWPROJECT -> "New project"
        EditKind.CAPTURE -> "Quick add"
    }
