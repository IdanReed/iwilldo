package com.idanreed.iwilldo.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.DetailVm
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.NatureVm
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowKind

/**
 * The detail (PLAN §5: the description, checklist, nature, assignee, home,
 * day, stash and recurrence) for the focused task, template or occurrence:
 * the mobile detail screen, or the side panel on wide screens. Every
 * control is a command on the focused row (the detail's row is focused)
 * or a pointer event on its own rows; edits open the core's editor.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun DetailPane(detail: DetailVm, shared: Boolean, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    val dark = colors.surface.run { red + green + blue } < 1.5f
    fun command(id: CommandId) = send(Event.Command(id))
    Column(modifier.fillMaxSize().testTag("detail")) {
        Surface(color = colors.surface) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 4.dp)) {
                IconButton(onClick = { send(Event.Nav(NavEvent.Back)) }, modifier = Modifier.testTag("detail-back")) {
                    Icon(Icons.Back, contentDescription = "Back")
                }
                Text(
                    when (detail.kind) {
                        RowKind.TEMPLATE -> "Recurring template"
                        RowKind.UPCOMING -> "Upcoming"
                        else -> "Task"
                    },
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f),
                )
                IconButton(onClick = { command(CommandId.ACTIONMENU) }, modifier = Modifier.testTag("detail-menu")) {
                    Icon(Icons.More, contentDescription = "More actions")
                }
            }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (detail.kind == RowKind.TASK) {
                    Checkbox(
                        checked = detail.done,
                        onCheckedChange = { send(Event.Pointer(PointerEvent.ToggleDone(detail.row))) },
                        modifier = Modifier.testTag("detail-done"),
                    )
                }
                Text(
                    inlineMarkdown(detail.title, colors.primary),
                    style = MaterialTheme.typography.titleLarge,
                    textDecoration = if (detail.done) TextDecoration.LineThrough else TextDecoration.None,
                    modifier =
                        Modifier.weight(1f)
                            .clickable(enabled = detail.kind != RowKind.UPCOMING) { command(CommandId.EDITTITLE) }
                            .padding(vertical = 6.dp)
                            .testTag("detail-title"),
                )
            }
            Text(detail.home, style = MaterialTheme.typography.labelMedium, color = LocalExtraColors.current.muted, modifier = Modifier.clickable { command(CommandId.MOVETOPROJECT) }.testTag("detail-home"))
            Spacer8()
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                NatureVm.entries.forEach { n ->
                    val (label, id) =
                        when (n) {
                            NatureVm.RED -> "Must" to CommandId.NATURERED
                            NatureVm.GREEN -> "Nice" to CommandId.NATUREGREEN
                            NatureVm.UNKNOWN -> "Unsorted" to CommandId.NATUREUNKNOWN
                        }
                    FilterChip(
                        selected = detail.nature == n,
                        onClick = { command(id) },
                        label = { Text(label) },
                        leadingIcon = natureColor(n)?.let { c -> { NatureDot(c) } },
                        modifier = Modifier.testTag("nature:${n.name.lowercase()}"),
                    )
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AssistChip(
                    onClick = { command(CommandId.PICKDATE) },
                    label = { Text(detail.day ?: "No day") },
                    leadingIcon = { Icon(Icons.Event, null, modifier = Modifier.size(16.dp)) },
                    modifier = Modifier.testTag("detail-day"),
                )
                if (detail.stashed) AssistChip(onClick = { command(CommandId.STASH) }, label = { Text("Stashed") })
                if (shared) {
                    AssistChip(
                        onClick = { command(CommandId.ASSIGN) },
                        label = { Text(detail.assignee?.label ?: "Anyone") },
                        leadingIcon = detail.assignee?.let { a -> { AssigneeChip(a, dark) } },
                        modifier = Modifier.testTag("detail-assignee"),
                    )
                }
                detail.recurrence?.let { rule ->
                    AssistChip(
                        onClick = { command(CommandId.CONVERTTOTEMPLATE) },
                        label = { Text(rule) },
                        leadingIcon = { Icon(Icons.Repeat, null, modifier = Modifier.size(16.dp)) },
                        modifier = Modifier.testTag("detail-recurrence"),
                    )
                }
            }
            Spacer8()
            HorizontalDivider()
            Spacer8()
            // The description: rendered Markdown; a tap edits it as text.
            Column(Modifier.fillMaxWidth().clickable(enabled = detail.kind != RowKind.UPCOMING) { command(CommandId.EDITDESCRIPTION) }.testTag("detail-description")) {
                if (detail.description.isEmpty()) {
                    Text("Add a description", style = MaterialTheme.typography.bodyMedium, color = LocalExtraColors.current.muted)
                } else {
                    MarkdownText(detail.description)
                }
            }
            Spacer8()
            HorizontalDivider()
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(detail.checklist.title, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                Text(detail.checklist.subtitle, style = ChipText, color = LocalExtraColors.current.muted)
                if (detail.kind != RowKind.UPCOMING) {
                    TextButton(onClick = { command(CommandId.ADDCHECKLISTITEM) }, modifier = Modifier.testTag("checklist-add")) { Text("Add item") }
                }
            }
            for (item in detail.checklist.rows + detail.checklist.done) {
                if (item.kind == RowKind.PLACEHOLDER) continue
                TaskRow(
                    item,
                    RowActions(
                        toggle = { send(Event.Pointer(PointerEvent.ToggleDone(item.row))) },
                        tap = { send(Event.Pointer(PointerEvent.Activate(item.row))) },
                    ),
                    tag = "checklist:${item.title}",
                )
            }
            Spacer8()
            HorizontalDivider()
            Spacer8()
            // The core's own actions for this row, with their enabled flags.
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                for (action in detail.actions) {
                    OutlinedButton(
                        onClick = { command(action.command) },
                        enabled = action.enabled,
                        modifier = Modifier.testTag("action:${action.label}"),
                    ) {
                        Text(action.label, style = MaterialTheme.typography.labelMedium)
                    }
                }
            }
            Spacer8()
            Text(detail.created, style = MaterialTheme.typography.labelSmall, color = LocalExtraColors.current.muted)
        }
    }
}

@Composable
private fun NatureDot(color: androidx.compose.ui.graphics.Color) {
    androidx.compose.foundation.Canvas(Modifier.size(8.dp)) { drawCircle(color) }
}

@Composable
private fun Spacer8() = androidx.compose.foundation.layout.Spacer(Modifier.height(8.dp))
