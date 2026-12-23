package com.idanreed.iwilldo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import com.idanreed.iwilldo.shared.ChoiceVm
import com.idanreed.iwilldo.shared.DateChoiceVm
import com.idanreed.iwilldo.shared.DialogEvent
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ProjectForm
import com.idanreed.iwilldo.shared.RuleEnd
import com.idanreed.iwilldo.shared.RuleFreq
import com.idanreed.iwilldo.shared.RuleSpec
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * Screenshot tests render dialogs and sheets inline (in the main window,
 * over a scrim) so one capture holds them; the app uses real windows.
 */
val LocalInlineDialogs = compositionLocalOf { false }

/**
 * The core's open dialog (`ViewModel.dialog`). Lists (the schedule sheet,
 * the project picker, the action menu, assignees) and the date picker are
 * bottom sheets; the repeat-rule editor, the project form and confirmations
 * are dialogs. Every answer is a `DialogEvent`; dismissing is `Cancel`. The
 * quick-add sheet is the editor's ([EditorHost]).
 */
@Composable
fun DialogHost(dialog: DialogVm?, send: (Event) -> Unit) {
    val cancel = { send(Event.Dialog(DialogEvent.Cancel)) }
    when (dialog) {
        null, is DialogVm.Capture -> {}
        is DialogVm.Choose -> ChooseSheet(dialog, send, cancel)
        is DialogVm.Date -> DateSheet(dialog, send, cancel)
        is DialogVm.Confirm ->
            DialogFrame("dialog:confirm", cancel) {
                Text(dialog.title, style = MaterialTheme.typography.titleLarge)
                Spacer(Modifier.height(12.dp))
                Text(dialog.message, style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(16.dp))
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    TextButton(onClick = cancel, modifier = Modifier.testTag("dialog-cancel")) { Text("Cancel") }
                    TextButton(onClick = { send(Event.Dialog(DialogEvent.Confirm)) }, modifier = Modifier.testTag("dialog-confirm")) {
                        Text(dialog.confirm, color = if (dialog.destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary)
                    }
                }
            }
        is DialogVm.Rule -> RuleDialog(dialog, send, cancel)
        is DialogVm.Project -> ProjectDialog(dialog, send, cancel)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SheetFrame(tag: String, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    if (LocalInlineDialogs.current) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.32f))) {
            Surface(
                shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth().heightIn(max = 640.dp).testTag(tag),
            ) {
                Column(Modifier.padding(top = 12.dp, bottom = 16.dp)) {
                    Box(
                        Modifier.align(Alignment.CenterHorizontally)
                            .size(width = 32.dp, height = 4.dp)
                            .clip(CircleShape)
                            .background(MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.4f))
                    )
                    Spacer(Modifier.height(12.dp))
                    content()
                }
            }
        }
    } else {
        ModalBottomSheet(
            onDismissRequest = onDismiss,
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            modifier = Modifier.testTag(tag),
        ) {
            Column(Modifier.navigationBarsPadding().padding(bottom = 8.dp)) { content() }
        }
    }
}

@Composable
fun DialogFrame(tag: String, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val body: @Composable () -> Unit = {
        Surface(
            shape = RoundedCornerShape(24.dp),
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            modifier = Modifier.widthIn(max = 520.dp).fillMaxWidth().testTag(tag),
        ) {
            Column(Modifier.padding(20.dp)) { content() }
        }
    }
    if (LocalInlineDialogs.current) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.32f)).padding(24.dp), contentAlignment = Alignment.Center) { body() }
    } else {
        Dialog(onDismissRequest = onDismiss) { body() }
    }
}

@Composable
private fun ChooseSheet(dialog: DialogVm.Choose, send: (Event) -> Unit, cancel: () -> Unit) {
    SheetFrame("dialog:choose", cancel) {
        Text(
            inlineMarkdown(dialog.title),
            style = MaterialTheme.typography.titleMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 4.dp).testTag("dialog-title"),
        )
        dialog.filter?.let { filter ->
            var text by remember { mutableStateOf(TextFieldValue(filter, TextRange(filter.length))) }
            OutlinedTextField(
                value = text,
                onValueChange = {
                    val changed = it.text != text.text
                    text = it
                    if (changed) send(Event.Dialog(DialogEvent.Filter(it.text)))
                },
                placeholder = { Text("Filter") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).testTag("dialog-filter"),
            )
        }
        Column(Modifier.verticalScroll(rememberScrollState())) {
            val dark = LocalShades.current.dark
            // A leading column only when some entry has an icon or a colour (projects, members).
            val lead = dialog.choices.any { it.icon.isNotEmpty() || it.color != null }
            dialog.choices.forEachIndexed { index, choice -> ChoiceRow(choice, dark, lead) { send(Event.Dialog(DialogEvent.Choose(index.toUInt()))) } }
        }
    }
}

/**
 * What a list dialog's entry shows after its label: its detail (a path, an
 * email, a date), never a desktop key hint (`ChoiceVm.hint`: a touch screen
 * has no keymap; for one round the core still repeats the hint in `detail`).
 * T5 D5.
 */
fun choiceDetail(choice: ChoiceVm): String = choice.detail.takeUnless { it == choice.hint }.orEmpty()

/**
 * One entry of a list dialog on one line: the label, and its detail (a
 * day's date, a project's path, a member's email) muted at the end, so the
 * schedule sheet's dozen entries stay short (T5 D15).
 */
@Composable
private fun ChoiceRow(choice: ChoiceVm, dark: Boolean, lead: Boolean, onPick: () -> Unit) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier =
            Modifier.fillMaxWidth()
                .clickable(enabled = choice.enabled, onClick = onPick)
                .alpha(if (choice.enabled) 1f else 0.38f)
                .heightIn(min = 44.dp)
                .padding(horizontal = 24.dp, vertical = 4.dp)
                .testTag("choice:${choice.label}"),
    ) {
        if (lead) {
            val color = presetColor(choice.color, dark)
            Box(Modifier.width(28.dp), contentAlignment = Alignment.CenterStart) {
                when {
                    choice.icon.isNotEmpty() -> Text(choice.icon)
                    color != null -> Box(Modifier.size(10.dp).clip(CircleShape).background(color))
                }
            }
        }
        Text(choice.label, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        val detail = choiceDetail(choice)
        if (detail.isNotEmpty()) {
            Text(
                detail,
                style = MaterialTheme.typography.labelMedium,
                color = LocalShades.current.muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 12.dp).widthIn(max = 180.dp).testTag("choice-detail:${choice.label}"),
            )
        }
        if (choice.checked) Icon(Icons.Check, contentDescription = "Current", tint = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(start = 8.dp))
    }
}

@Composable
private fun DateSheet(dialog: DialogVm.Date, send: (Event) -> Unit, cancel: () -> Unit) {
    SheetFrame("dialog:date", cancel) {
        Text(dialog.title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 24.dp, vertical = 4.dp))
        DateChoices(dialog.quick, dialog.selected, dialog.today, dialog.error, onPick = { send(Event.Dialog(DialogEvent.Date(it))) }) {
            if (dialog.selected != null) {
                TextButton(onClick = { send(Event.Dialog(DialogEvent.Date(null))) }, modifier = Modifier.testTag("date:clear")) { Text("No date") }
            }
        }
    }
}

/**
 * The core's quick dates, and "Pick a date…", which opens Material's
 * calendar; [onPick] gets an ISO date. For the schedule's date sheet and the
 * capture sheet's picker; [more] are further buttons beside the last one.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DateChoices(
    quick: List<DateChoiceVm>,
    selected: String?,
    today: String,
    error: String?,
    onPick: (String) -> Unit,
    more: @Composable () -> Unit = {},
) {
    var picking by remember { mutableStateOf(false) }
    // A date the core couldn't read (the picker stays open, F2).
    error?.let {
        Text(
            it,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.error,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 4.dp).testTag("date-error"),
        )
    }
    for (choice in quick) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier =
                Modifier.fillMaxWidth()
                    .clickable { onPick(choice.date) }
                    .heightIn(min = 44.dp)
                    .padding(horizontal = 24.dp)
                    .testTag("date:${choice.label}"),
        ) {
            Text(choice.label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(shortDate(choice.date), style = MaterialTheme.typography.labelMedium, color = LocalShades.current.muted)
            if (choice.date == selected) Icon(Icons.Check, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(start = 8.dp))
        }
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        TextButton(onClick = { picking = true }, modifier = Modifier.testTag("date:pick")) { Text("Pick a date…") }
        more()
    }
    if (picking) {
        val initial = (selected ?: today).let { runCatching { LocalDate.parse(it) }.getOrNull() }
        val state = rememberDatePickerState(initialSelectedDateMillis = initial?.atStartOfDay(ZoneOffset.UTC)?.toInstant()?.toEpochMilli())
        DatePickerDialog(
            onDismissRequest = { picking = false },
            confirmButton = {
                TextButton(
                    onClick = {
                        picking = false
                        state.selectedDateMillis?.let { ms ->
                            val date = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                            onPick(date.toString())
                        }
                    },
                    modifier = Modifier.testTag("date-picker-ok"),
                ) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { picking = false }) { Text("Cancel") } },
        ) {
            DatePicker(state)
        }
    }
}

private val ShortDate = DateTimeFormatter.ofPattern("EEE d MMM", Locale.ENGLISH)

/**
 * An ISO date the core gives as data ("2026-12-18") in the words the core
 * uses everywhere else ("Fri 18 Dec"); anything else unchanged (T5 D12).
 */
fun shortDate(iso: String): String = runCatching { LocalDate.parse(iso).format(ShortDate) }.getOrDefault(iso)

/** A field of the rule editor an error can sit under. */
enum class RuleField { INTERVAL, MONTH_DAY, MONTH, COUNT, UNTIL }

/**
 * The rule editor's field the core's error is about, by its words ("Day of
 * month must be 1 to 31"), so it shows under that field; null for an error
 * about the whole rule (it stays under the title). Only where to draw it:
 * the core decides what is wrong (T5 D19; a field in the error would be
 * the core's own way to say it, a contract request).
 */
fun ruleErrorField(error: String?): RuleField? =
    when {
        error == null -> null
        error.startsWith("Repeat at least every") -> RuleField.INTERVAL
        error.startsWith("Day of month") -> RuleField.MONTH_DAY
        error.startsWith("Month") -> RuleField.MONTH
        error.startsWith("Repeat at least once") -> RuleField.COUNT
        error.startsWith("End date") -> RuleField.UNTIL
        else -> null
    }

/** The weekday chips of the rule editor, Monday first (the core's 0 = Monday). */
private val WEEKDAYS = listOf("Mo", "Tu", "We", "Th", "Fr", "Sa", "Su")

/**
 * The repeat-rule editor: frequency, interval, weekdays, day of month,
 * month and end. The core builds and checks the RRULE: an invalid rule keeps
 * the dialog open with its error (shown in `text`).
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RuleDialog(dialog: DialogVm.Rule, send: (Event) -> Unit, cancel: () -> Unit) {
    var spec by remember(dialog.rule) { mutableStateOf(dialog.rule) }
    var interval by remember(dialog.rule) { mutableStateOf(dialog.rule.interval.toString()) }
    var monthDay by remember(dialog.rule) { mutableStateOf(dialog.rule.monthDay?.toString().orEmpty()) }
    var month by remember(dialog.rule) { mutableStateOf(dialog.rule.month?.toString().orEmpty()) }
    var count by remember(dialog.rule) { mutableStateOf((dialog.rule.end as? RuleEnd.Count)?.count?.toString() ?: "10") }
    var until by remember(dialog.rule) { mutableStateOf((dialog.rule.end as? RuleEnd.Until)?.date ?: "") }
    // The error goes under the field it names while that field is shown; else under the title.
    val end = spec.end
    val shown =
        when (ruleErrorField(dialog.error)) {
            RuleField.INTERVAL -> RuleField.INTERVAL
            RuleField.MONTH_DAY -> RuleField.MONTH_DAY.takeIf { spec.freq == RuleFreq.MONTHLY || spec.freq == RuleFreq.YEARLY }
            RuleField.MONTH -> RuleField.MONTH.takeIf { spec.freq == RuleFreq.YEARLY }
            RuleField.COUNT -> RuleField.COUNT.takeIf { end is RuleEnd.Count }
            RuleField.UNTIL -> RuleField.UNTIL.takeIf { end is RuleEnd.Until }
            null -> null
        }
    fun errorAt(field: RuleField): String? = dialog.error.takeIf { shown == field }
    DialogFrame("dialog:rule", cancel) {
        Text(dialog.title, style = MaterialTheme.typography.titleLarge)
        // The rule in words; with an error at a field, the core's text is that error, shown there instead.
        if (shown == null) {
            Spacer(Modifier.height(4.dp))
            Text(
                dialog.text,
                style = MaterialTheme.typography.bodyMedium,
                color = if (dialog.error != null) MaterialTheme.colorScheme.error else LocalShades.current.muted,
                modifier = Modifier.testTag("rule-text"),
            )
        }
        Spacer(Modifier.height(12.dp))
        Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                RuleFreq.entries.forEachIndexed { i, f ->
                    SegmentedButton(
                        selected = spec.freq == f,
                        onClick = { spec = spec.copy(freq = f) },
                        shape = SegmentedButtonDefaults.itemShape(i, RuleFreq.entries.size),
                        icon = {},
                        modifier = Modifier.testTag("rule-freq:${f.name.lowercase()}"),
                    ) {
                        Text(f.name.lowercase().replaceFirstChar { it.uppercase() }, style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
            NumberField("Every", interval, { interval = it }, "rule-interval", errorAt(RuleField.INTERVAL))
            if (spec.freq == RuleFreq.WEEKLY) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    WEEKDAYS.forEachIndexed { i, label ->
                        val day = i.toUInt()
                        FilterChip(
                            selected = day in spec.weekdays,
                            onClick = {
                                val days = if (day in spec.weekdays) spec.weekdays - day else (spec.weekdays + day).sorted()
                                spec = spec.copy(weekdays = days)
                            },
                            label = { Text(label) },
                            modifier = Modifier.testTag("rule-day:$i"),
                        )
                    }
                }
            }
            if (spec.freq == RuleFreq.MONTHLY || spec.freq == RuleFreq.YEARLY) {
                NumberField("Day of month", monthDay, { monthDay = it }, "rule-month-day", errorAt(RuleField.MONTH_DAY))
            }
            if (spec.freq == RuleFreq.YEARLY) NumberField("Month (1–12)", month, { month = it }, "rule-month", errorAt(RuleField.MONTH))
            Text("Ends", style = MaterialTheme.typography.labelLarge)
            EndOption("Never", end is RuleEnd.Never, "rule-end:never") { spec = spec.copy(end = RuleEnd.Never) }
            EndOption("After a number of times", end is RuleEnd.Count, "rule-end:count") { spec = spec.copy(end = RuleEnd.Count(0u)) }
            if (end is RuleEnd.Count) NumberField("Times", count, { count = it }, "rule-count", errorAt(RuleField.COUNT))
            EndOption("On a date", end is RuleEnd.Until, "rule-end:until") { spec = spec.copy(end = RuleEnd.Until("")) }
            if (end is RuleEnd.Until) {
                val error = errorAt(RuleField.UNTIL)
                OutlinedTextField(
                    until,
                    { until = it },
                    label = { Text("Until (YYYY-MM-DD)") },
                    singleLine = true,
                    isError = error != null,
                    supportingText = error?.let { e -> { Text(e, modifier = Modifier.testTag("rule-error")) } },
                    modifier = Modifier.fillMaxWidth().testTag("rule-until"),
                )
            }
        }
        Spacer(Modifier.height(12.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(onClick = cancel, modifier = Modifier.testTag("dialog-cancel")) { Text("Cancel") }
            Button(
                onClick = {
                    val built =
                        spec.copy(
                            interval = interval.toUIntOrNull() ?: 0u,
                            monthDay = if (spec.freq == RuleFreq.MONTHLY || spec.freq == RuleFreq.YEARLY) monthDay.toUIntOrNull() else null,
                            month = if (spec.freq == RuleFreq.YEARLY) month.toUIntOrNull() else null,
                            weekdays = if (spec.freq == RuleFreq.WEEKLY) spec.weekdays else emptyList(),
                            end =
                                when (spec.end) {
                                    is RuleEnd.Count -> RuleEnd.Count(count.toUIntOrNull() ?: 0u)
                                    is RuleEnd.Until -> RuleEnd.Until(until.trim())
                                    RuleEnd.Never -> RuleEnd.Never
                                },
                        )
                    send(Event.Dialog(DialogEvent.Rule(built)))
                },
                modifier = Modifier.testTag("dialog-save"),
            ) {
                Text("Save")
            }
        }
    }
}

@Composable
private fun EndOption(label: String, selected: Boolean, tag: String, onPick: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().clickable(onClick = onPick).testTag(tag)) {
        RadioButton(selected = selected, onClick = onPick)
        Text(label, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun NumberField(label: String, value: String, onChange: (String) -> Unit, tag: String, error: String? = null) {
    OutlinedTextField(
        value = value,
        onValueChange = { v -> onChange(v.filter { it.isDigit() }.take(4)) },
        label = { Text(label) },
        singleLine = true,
        isError = error != null,
        supportingText = error?.let { e -> { Text(e, modifier = Modifier.testTag("rule-error")) } },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
        modifier = Modifier.fillMaxWidth().testTag(tag),
    )
}

/**
 * The project form: title, icon (an emoji), colour (a preset or none) and
 * default assignee. A refusal keeps it open with a toast (the core's).
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ProjectDialog(dialog: DialogVm.Project, send: (Event) -> Unit, cancel: () -> Unit) {
    var form by remember(dialog.form) { mutableStateOf(dialog.form) }
    val dark = LocalShades.current.dark
    DialogFrame("dialog:project", cancel) {
        Text("Project", style = MaterialTheme.typography.titleLarge)
        Spacer(Modifier.height(12.dp))
        Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    form.icon,
                    { form = form.copy(icon = it.take(8)) },
                    label = { Text("Icon") },
                    singleLine = true,
                    modifier = Modifier.width(88.dp).testTag("project-icon"),
                )
                OutlinedTextField(
                    form.title,
                    { form = form.copy(title = it) },
                    label = { Text("Title") },
                    singleLine = true,
                    modifier = Modifier.weight(1f).testTag("project-title"),
                )
            }
            Text("Colour", style = MaterialTheme.typography.labelLarge)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                ColorSwatch(null, form.color.isEmpty(), dark, "color:none") { form = form.copy(color = "") }
                for (c in dialog.colors) ColorSwatch(c, form.color == c, dark, "color:$c") { form = form.copy(color = c) }
            }
            if (dialog.members.isNotEmpty()) {
                Text("Default assignee", style = MaterialTheme.typography.labelLarge)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = form.defaultAssignee.isEmpty(),
                        onClick = { form = form.copy(defaultAssignee = "") },
                        label = { Text("None") },
                        modifier = Modifier.testTag("default-assignee:none"),
                    )
                    for (m in dialog.members) {
                        // A member is named by its user id (ChoiceVm.id, F2).
                        FilterChip(
                            selected = form.defaultAssignee == m.id,
                            onClick = { form = form.copy(defaultAssignee = m.id) },
                            label = { Text(m.label) },
                            leadingIcon = presetColor(m.color, dark)?.let { c -> { Box(Modifier.size(8.dp).clip(CircleShape).background(c)) } },
                            modifier = Modifier.testTag("default-assignee:${m.label}"),
                        )
                    }
                }
            }
        }
        Spacer(Modifier.height(12.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(onClick = cancel, modifier = Modifier.testTag("dialog-cancel")) { Text("Cancel") }
            Button(onClick = { send(Event.Dialog(DialogEvent.Project(form))) }, modifier = Modifier.testTag("dialog-save")) { Text("Save") }
        }
    }
}

@Composable
fun ColorSwatch(name: String?, selected: Boolean, dark: Boolean, tag: String, onPick: () -> Unit) {
    val color = presetColor(name, dark)
    Box(
        contentAlignment = Alignment.Center,
        modifier =
            Modifier.size(32.dp)
                .clip(CircleShape)
                .background(color ?: MaterialTheme.colorScheme.surfaceVariant)
                .clickable(onClick = onPick)
                .testTag(tag),
    ) {
        if (selected) Icon(Icons.Check, contentDescription = "Selected", tint = if (color == null) MaterialTheme.colorScheme.onSurface else readableOn(color), modifier = Modifier.size(18.dp))
        else if (color == null) Text("–", style = MaterialTheme.typography.labelMedium)
    }
}
