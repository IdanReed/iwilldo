package com.idanreed.iwilldo.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SuggestionChip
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
    val shades = LocalShades.current
    fun command(id: CommandId) = send(Event.Command(id))
    // An upcoming occurrence is a read-only projection of its template (T5 D9).
    val editable = detail.kind != RowKind.UPCOMING
    Pane(shades.detail, modifier) {
        Column(Modifier.fillMaxSize().testTag("detail")) {
            Box {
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
                        inlineMarkdown(detail.title, shades.accent),
                        style = MaterialTheme.typography.titleLarge,
                        textDecoration = if (detail.done) TextDecoration.LineThrough else TextDecoration.None,
                        modifier =
                            Modifier.weight(1f)
                                .clickable(enabled = detail.kind != RowKind.UPCOMING) { command(CommandId.EDITTITLE) }
                                .padding(vertical = 6.dp)
                                .testTag("detail-title"),
                    )
                }
                Text(
                    detail.home,
                    style = MaterialTheme.typography.labelMedium,
                    color = LocalShades.current.muted,
                    modifier = Modifier.clickable(enabled = editable) { command(CommandId.MOVETOPROJECT) }.testTag("detail-home"),
                )
                if (!editable) {
                    Spacer8()
                    Text(
                        "Upcoming: a preview of a recurring template. Change the template to change it.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = LocalShades.current.muted,
                        modifier = Modifier.testTag("detail-upcoming-note"),
                    )
                }
                Spacer8()
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    // The core's nature actions, in its words; an occurrence has none.
                    for (action in detail.actions) {
                        val nature = natureOf(action.command) ?: continue
                        // "Clear nature" is something to do, not a state.
                        val current = nature != NatureVm.UNKNOWN && detail.nature == nature
                        FilterChip(
                            selected = current,
                            onClick = { if (action.enabled) command(action.command) },
                            // The core disables the nature the task has; its chip is lit, not dimmed.
                            enabled = action.enabled || current,
                            label = { Text(action.label) },
                            leadingIcon = natureColor(nature)?.let { c -> { NatureDot(c) } },
                            modifier = Modifier.testTag("nature:${nature.name.lowercase()}"),
                        )
                    }
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    AssistChip(
                        onClick = { command(CommandId.PICKDATE) },
                        enabled = editable,
                        label = { Text(detail.day ?: "No day") },
                        leadingIcon = { Icon(Icons.Event, null, modifier = Modifier.size(16.dp)) },
                        modifier = Modifier.testTag("detail-day"),
                    )
                    if (detail.stashed) AssistChip(onClick = { command(CommandId.STASH) }, label = { Text("Stashed") })
                    if (shared) {
                        AssistChip(
                            onClick = { command(CommandId.ASSIGN) },
                            label = { Text(detail.assignee?.label ?: "Anyone") },
                            leadingIcon = detail.assignee?.let { a -> { AssigneeChip(a) } },
                            modifier = Modifier.testTag("detail-assignee"),
                        )
                    }
                    detail.recurrence?.let { rule ->
                        AssistChip(
                            onClick = { command(CommandId.CONVERTTOTEMPLATE) },
                            enabled = editable,
                            label = { Text(rule) },
                            leadingIcon = { Icon(Icons.Repeat, null, modifier = Modifier.size(16.dp)) },
                            modifier = Modifier.testTag("detail-recurrence"),
                        )
                    }
                }
                Spacer8()
                HorizontalDivider()
                Spacer8()
                // The description: rendered Markdown; a tap edits it as text. An
                // occurrence shows its template's, and nothing to add.
                if (editable || detail.description.isNotEmpty()) {
                    Column(Modifier.fillMaxWidth().clickable(enabled = editable) { command(CommandId.EDITDESCRIPTION) }.testTag("detail-description")) {
                        if (detail.description.isEmpty()) {
                            Text("Add a description", style = MaterialTheme.typography.bodyMedium, color = LocalShades.current.muted)
                        } else {
                            MarkdownText(detail.description)
                        }
                    }
                    Spacer8()
                    HorizontalDivider()
                }
                // The checklist (an occurrence's empty one isn't drawn).
                val items = detail.checklist.rows + detail.checklist.done
                if (editable || items.any { it.kind != RowKind.PLACEHOLDER }) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(detail.checklist.title, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                        Text(detail.checklist.subtitle, style = ChipText, color = LocalShades.current.muted)
                        if (editable) {
                            TextButton(onClick = { command(CommandId.ADDCHECKLISTITEM) }, modifier = Modifier.testTag("checklist-add")) { Text("Add item") }
                        }
                    }
                }
                for (item in items) {
                    if (item.kind == RowKind.PLACEHOLDER) continue
                    TaskRow(
                        item,
                        if (editable) {
                            RowActions(
                                toggle = { send(Event.Pointer(PointerEvent.ToggleDone(item.row))) },
                                tap = { send(Event.Pointer(PointerEvent.Activate(item.row))) },
                            )
                        } else {
                            RowActions()
                        },
                        tag = "checklist:${item.title}",
                        margin = 0.dp,
                        draggable = false,
                    )
                }
                Spacer8()
                HorizontalDivider()
                Spacer8()
                // The core's own actions for this row, with their enabled flags,
                // less those the controls above already are (T5 D14).
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (action in detailButtons(detail, shared)) {
                        SuggestionChip(
                            onClick = { command(action.command) },
                            enabled = action.enabled,
                            label = { Text(action.label) },
                            modifier = Modifier.testTag("action:${action.label}"),
                        )
                    }
                }
                Spacer8()
                Text(detail.created, style = MaterialTheme.typography.labelSmall, color = LocalShades.current.muted)
            }
        }
    }
}

/** The nature a command sets, or null for any other command. */
private fun natureOf(command: CommandId): NatureVm? =
    when (command) {
        CommandId.NATURERED -> NatureVm.RED
        CommandId.NATUREGREEN -> NatureVm.GREEN
        CommandId.NATUREUNKNOWN -> NatureVm.UNKNOWN
        else -> null
    }

/**
 * The commands the detail's own controls run (the done box, the title, the
 * nature chips, the day chip, the assignee chip in a shared space, the
 * repeat chip, the description, "Add item"): its buttons leave them out
 * rather than repeat them.
 */
fun inlineCommands(detail: DetailVm, shared: Boolean): Set<CommandId> {
    if (detail.kind == RowKind.UPCOMING) return emptySet()
    val inline =
        mutableSetOf(
            CommandId.EDITTITLE,
            CommandId.NATURERED,
            CommandId.NATUREGREEN,
            CommandId.NATUREUNKNOWN,
            CommandId.PICKDATE,
            CommandId.EDITDESCRIPTION,
            CommandId.ADDCHECKLISTITEM,
        )
    if (detail.kind == RowKind.TASK) inline += CommandId.TOGGLEDONE
    if (shared) inline += CommandId.ASSIGN
    if (detail.recurrence != null) inline += CommandId.CONVERTTOTEMPLATE
    return inline
}

/** The detail's buttons: the core's actions for its row that no control above runs. */
fun detailButtons(detail: DetailVm, shared: Boolean): List<com.idanreed.iwilldo.shared.ActionVm> {
    val inline = inlineCommands(detail, shared)
    return detail.actions.filterNot { it.command in inline }
}

@Composable
private fun NatureDot(color: androidx.compose.ui.graphics.Color) {
    androidx.compose.foundation.Canvas(Modifier.size(8.dp)) { drawCircle(color) }
}

@Composable
private fun Spacer8() = androidx.compose.foundation.layout.Spacer(Modifier.height(8.dp))
