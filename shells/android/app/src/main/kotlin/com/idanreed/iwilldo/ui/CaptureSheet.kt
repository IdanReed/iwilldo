package com.idanreed.iwilldo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.CapturePlaceVm
import com.idanreed.iwilldo.shared.CaptureSheetVm
import com.idanreed.iwilldo.shared.CaptureWhen
import com.idanreed.iwilldo.shared.DialogEvent
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.shared.EditEvent
import com.idanreed.iwilldo.shared.EditKind
import com.idanreed.iwilldo.shared.EditingVm
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ViewModel

/** The core's capture sheet while quick add is one; null before the replica is loaded, and for every other editor. */
fun captureSheet(editing: EditingVm?, dialog: DialogVm?): CaptureSheetVm? =
    (dialog as? DialogVm.Capture)?.sheet?.takeIf { editing?.kind == EditKind.CAPTURE }

fun captureSheet(vm: ViewModel): CaptureSheetVm? = captureSheet(vm.editing, vm.dialog)

/**
 * Quick add on one sheet (docs/layout.md "The capture sheet"): the name,
 * when and where. The core has every choice, text and their order; a tap is
 * one `DialogEvent`, and the name goes with `EditEvent.Submit`. The buttons and
 * the name are at its fixed top and the choices scroll under them, above the
 * keyboard: opening it moves nothing.
 * The name's text is the host's ([EditorHost]).
 */
@Composable
fun CaptureSheet(
    sheet: CaptureSheetVm,
    editing: EditingVm,
    name: TextFieldValue,
    onName: (TextFieldValue) -> Unit,
    focus: FocusRequester,
    send: (Event) -> Unit,
    modifier: Modifier = Modifier,
) {
    val shades = LocalShades.current
    val submit = { send(Event.Edit(EditEvent.Submit(name.text))) }
    Surface(
        color = shades.popup,
        shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
        shadowElevation = 8.dp,
        modifier = modifier.widthIn(max = SheetWidth).fillMaxSize().testTag("editor"),
    ) {
        Column(Modifier.navigationBarsPadding().imePadding().padding(top = 8.dp)) {
            Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { send(Event.Edit(EditEvent.Cancel)) }, modifier = Modifier.testTag("editor-cancel")) { Text("Cancel") }
                Text(
                    sheet.title,
                    style = MaterialTheme.typography.titleSmall,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.weight(1f).testTag("editor-title"),
                )
                // Without a name it is dimmed, but a tap still goes to the core, which says what is missing.
                Button(
                    onClick = submit,
                    colors =
                        if (sheet.canAdd) ButtonDefaults.buttonColors()
                        else ButtonDefaults.buttonColors(containerColor = shades.cardSelected, contentColor = shades.muted),
                    modifier = Modifier.testTag("editor-save"),
                ) {
                    Text(sheet.add)
                }
            }
            OutlinedTextField(
                value = name,
                onValueChange = onName,
                placeholder = { Text(editing.placeholder) },
                singleLine = true,
                isError = editing.error != null,
                supportingText = editing.error?.let { e -> { Text(e, modifier = Modifier.testTag("editor-error")) } },
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { submit() }),
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).focusRequester(focus).testTag("editor-field"),
            )
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).testTag("capture-choices")) {
                Notes(sheet.notes)
                When(sheet, send)
                Where(sheet, send, submit)
            }
        }
    }
}

private val SheetWidth = 560.dp

/** What else the typed name says ("Must do"), or didn't get across. */
@Composable
private fun Notes(notes: List<String>) {
    if (notes.isEmpty()) return
    Column(Modifier.padding(horizontal = 16.dp, vertical = 2.dp).testTag("capture-preview")) {
        for (note in notes) Text(note, style = MaterialTheme.typography.bodySmall, color = LocalShades.current.muted)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun When(sheet: CaptureSheetVm, send: (Event) -> Unit) {
    Heading(sheet.whenLabel)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(horizontal = 16.dp)) {
        for (choice in sheet.`when`) {
            FilterChip(
                selected = choice.checked,
                onClick = { send(Event.Dialog(DialogEvent.CaptureWhen(choice.`when`))) },
                label = { Text(choice.label) },
                modifier = Modifier.testTag("when:${choice.label}"),
            )
        }
    }
    sheet.picker?.let { picker ->
        Column(Modifier.testTag("capture-picker")) {
            DateChoices(picker.quick, picker.selected, picker.today, picker.error, onPick = { send(Event.Dialog(DialogEvent.CaptureWhen(CaptureWhen.Day(it)))) })
        }
    }
}

@Composable
private fun Where(sheet: CaptureSheetVm, send: (Event) -> Unit, submit: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Heading(sheet.whereLabel)
        Text(
            sheet.place,
            style = MaterialTheme.typography.bodyMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).padding(end = 16.dp, top = 8.dp, bottom = 4.dp).testTag("capture-place"),
        )
    }
    var filter by remember { mutableStateOf(TextFieldValue(sheet.filter, TextRange(sheet.filter.length))) }
    // The core changed it (what is typed here comes back as it is).
    LaunchedEffect(sheet.filter) { if (sheet.filter != filter.text) filter = TextFieldValue(sheet.filter, TextRange(sheet.filter.length)) }
    OutlinedTextField(
        value = filter,
        onValueChange = {
            val changed = it.text != filter.text
            filter = it
            if (changed) send(Event.Dialog(DialogEvent.CaptureFilter(it.text)))
        },
        placeholder = { Text(sheet.filterPlaceholder) },
        leadingIcon = { Icon(Icons.Search, contentDescription = null) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { submit() }),
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).testTag("capture-filter"),
    )
    for (place in sheet.places) {
        if (place.heading.isNotEmpty()) Heading(place.heading)
        PlaceRow(place) { send(Event.Dialog(DialogEvent.CaptureWhere(place.section))) }
    }
    if (sheet.empty.isNotEmpty()) {
        Text(
            sheet.empty,
            style = MaterialTheme.typography.bodyMedium,
            color = LocalShades.current.muted,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp).testTag("capture-empty"),
        )
    }
}

@Composable
private fun Heading(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = LocalShades.current.muted,
        modifier = Modifier.padding(start = 16.dp, end = 12.dp, top = 8.dp, bottom = 4.dp),
    )
}

/** One place, chosen or not, with its project's icon or colour. */
@Composable
private fun PlaceRow(place: CapturePlaceVm, onPick: () -> Unit) {
    val shades = LocalShades.current
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier =
            Modifier.fillMaxWidth()
                .padding(horizontal = 8.dp)
                .clip(CardShape)
                .then(if (place.checked) Modifier.background(shades.cardSelected) else Modifier)
                .selectable(selected = place.checked, role = Role.RadioButton, onClick = onPick)
                .heightIn(min = 44.dp)
                .padding(horizontal = 8.dp)
                .testTag("place:${place.label}"),
    ) {
        val color = presetColor(place.color, shades.dark)
        Box(Modifier.size(24.dp), contentAlignment = Alignment.Center) {
            when {
                place.icon.isNotEmpty() -> Text(place.icon)
                color != null -> Box(Modifier.size(10.dp).background(color, CircleShape))
            }
        }
        Text(
            place.label,
            style = MaterialTheme.typography.bodyLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).padding(start = 8.dp),
        )
        if (place.checked) Icon(Icons.Check, contentDescription = null, tint = shades.accent) else Spacer(Modifier.size(24.dp))
    }
}
