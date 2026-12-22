package com.idanreed.iwilldo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import com.idanreed.iwilldo.plan.DragList
import com.idanreed.iwilldo.plan.EntriesTarget
import com.idanreed.iwilldo.plan.LocalPaneDrag
import com.idanreed.iwilldo.plan.rememberBounds
import com.idanreed.iwilldo.plan.HeaderInfo
import com.idanreed.iwilldo.plan.listKey
import com.idanreed.iwilldo.plan.planLists
import com.idanreed.iwilldo.plan.sourceLists
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ItemRef
import com.idanreed.iwilldo.shared.ListRef
import com.idanreed.iwilldo.shared.Modifiers
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.PlanMode
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.Source
import com.idanreed.iwilldo.shared.SourceEntryVm
import com.idanreed.iwilldo.shared.ViewModel

/**
 * The Plan destination (PLAN §5 Mobile): the two weeks as one continuous
 * list with sticky day headers, or Today alone; the previous and next week.
 * Dragging a task past a header moves it to that day.
 */
@Composable
fun PlanPane(vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val plan = vm.plan
    Column(modifier) {
        PaneHeader {
            val weeks = plan.mode == PlanMode.TWOWEEKS
            if (weeks) {
                IconButton(onClick = { send(Event.Command(CommandId.PREVWEEK)) }, modifier = Modifier.testTag("prev-week")) {
                    Icon(Icons.ChevronLeft, contentDescription = "Previous week")
                }
            }
            Text(
                plan.title,
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(horizontal = if (weeks) 0.dp else 12.dp).testTag("plan-title"),
            )
            // Today alone: its day's count here, instead of a header repeating the title (T5 D13).
            val single = plan.days.singleOrNull()
            if (single != null && single.list.subtitle.isNotEmpty()) {
                Text(
                    single.list.subtitle,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(end = 8.dp).testTag("plan-subtitle"),
                )
            }
            if (weeks) {
                IconButton(onClick = { send(Event.Command(CommandId.NEXTWEEK)) }, modifier = Modifier.testTag("next-week")) {
                    Icon(Icons.ChevronRight, contentDescription = "Next week")
                }
                IconButton(onClick = { send(Event.Command(CommandId.THISWEEK)) }, modifier = Modifier.testTag("this-week")) {
                    Icon(Icons.Today, contentDescription = "This week", tint = MaterialTheme.colorScheme.primary)
                }
            }
            PlanModeToggle(plan.mode, send)
        }
        // The core's wording for an empty day, for days the drag preview empties.
        val empty = plan.days.flatMap { it.list.rows }.firstOrNull { it.kind == RowKind.PLACEHOLDER }?.title
        val headers =
            plan.days.associate { day ->
                day.date to
                    HeaderInfo(
                        subtitle = day.list.subtitle,
                        dim = day.isPast,
                        placeholder = day.list.rows.firstOrNull { it.kind == RowKind.PLACEHOLDER },
                        emptyText = empty,
                        hidden = plan.days.size == 1,
                    )
            }
        DragList(
            planLists(plan.days, withExtras = true),
            send,
            tag = "plan-list",
            headers = headers,
            selectMode = vm.layout.selectMode,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun PlanModeToggle(mode: PlanMode, send: (Event) -> Unit) {
    SingleChoiceSegmentedButtonRow(Modifier.padding(end = 8.dp).height(32.dp)) {
        listOf(PlanMode.TWOWEEKS to "2w", PlanMode.TODAY to "1d").forEachIndexed { i, (m, label) ->
            SegmentedButton(
                selected = mode == m,
                onClick = { send(Event.Nav(NavEvent.SetPlanMode(m))) },
                shape = SegmentedButtonDefaults.itemShape(i, 2),
                icon = {},
                modifier = Modifier.width(48.dp).testTag("plan-mode:${if (m == PlanMode.TODAY) "today" else "two_weeks"}"),
            ) {
                Text(label, style = MaterialTheme.typography.labelSmall)
            }
        }
    }
}

/**
 * The Sources destination's content: the selected source's lists (Today:
 * the overdue group and today's list; Inbox, Stash: one list; a project:
 * its sections), with section headers. Long-press drag reorders and moves
 * between them.
 */
@Composable
fun SourceLists(vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier, navigation: (@Composable () -> Unit)? = null) {
    val selected = vm.sources.entries.firstOrNull { it.selected }
    // A source with one list named as the source (the Inbox, the Stash): the pane's header is its header (T5 D13).
    val only = vm.sources.lists.singleOrNull()?.takeIf { it.title == selected?.title }
    Column(modifier) {
        PaneHeader {
            if (navigation != null) navigation() else Spacer(Modifier.width(12.dp))
            selected?.let { EntryIcon(it) }
            Text(
                selected?.title ?: "",
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(horizontal = 8.dp).testTag("source-title"),
            )
            if (only != null && only.subtitle.isNotEmpty()) {
                Text(
                    only.subtitle,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 8.dp).testTag("source-subtitle"),
                )
            }
            if (selected != null && selected.source !is Source.Today && selected.source !is Source.Stash) {
                IconButton(
                    onClick = {
                        send(Event.Pointer(PointerEvent.Click(selected.row, Modifiers(range = false, toggle = false))))
                        send(Event.Command(CommandId.ACTIONMENU))
                    },
                    modifier = Modifier.testTag("source-menu"),
                ) {
                    Icon(Icons.More, contentDescription = "Project actions")
                }
            }
        }
        val headers =
            vm.sources.lists.associate { list ->
                listKey(list.list) to
                    HeaderInfo(
                        subtitle = list.subtitle,
                        placeholder = list.rows.firstOrNull { it.kind == RowKind.PLACEHOLDER },
                        foldId = (list.list as? ListRef.Section)?.id,
                        action = if (list.list is ListRef.Overdue) "Roll to today" to Event.Command(CommandId.ROLLOVERDUE) else null,
                        hidden = list === only,
                    )
            }
        DragList(
            sourceLists(vm.sources.lists),
            send,
            tag = "sources-list",
            headers = headers,
            selectMode = vm.layout.selectMode,
            modifier = Modifier.weight(1f),
        )
    }
}

/**
 * The sources (PLAN §5): Today, Inbox, Stash, then the project tree
 * (folders → projects), with counts. A tap selects a source (`Click` on its
 * row; a folder toggles), the chevron folds a node, the menu button opens
 * the core's action menu for the node (rename, edit, new project, folder or
 * section, move, delete).
 */
@Composable
fun SourceEntries(vm: ViewModel, send: (Event) -> Unit, onPicked: () -> Unit, modifier: Modifier = Modifier, dropTarget: Boolean = false) {
    val colors = MaterialTheme.colorScheme
    val state = rememberLazyListState()
    val bounds = rememberBounds()
    val panes = LocalPaneDrag.current
    val rows by rememberUpdatedState(vm.sources.entries.map { it.row })
    if (dropTarget && panes != null) {
        // Wide layouts: a task dragged onto an entry moves to that source.
        DisposableEffect(panes) {
            val target = EntriesTarget(state, { rows }, { bounds.rect })
            panes.register("entries", target)
            onDispose { panes.unregister("entries", target) }
        }
    }
    // A new project goes at the top of the tree: `NewBelow` on the Inbox's entry
    // (the core's "New project"), run on it without selecting it (T5 D3).
    val inbox = vm.sources.entries.firstOrNull { it.source is Source.Inbox }
    LazyColumn(modifier.then(bounds.modifier).testTag("entries"), state = state) {
        items(vm.sources.entries, key = { itemKeyOf(it) }) { entry ->
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier =
                    Modifier.fillMaxWidth()
                        .height(44.dp)
                        .background(if (entry.selected) colors.secondaryContainer else colors.surfaceContainerLow)
                        .clickable {
                            if (entry.isFolder) {
                                send(Event.Pointer(PointerEvent.Activate(entry.row)))
                            } else {
                                send(Event.Pointer(PointerEvent.Click(entry.row, Modifiers(range = false, toggle = false))))
                                onPicked()
                            }
                        }
                        .padding(start = (8 + 16 * entry.depth.toInt()).dp, end = 4.dp)
                        .testTag("entry:${entry.title}"),
            ) {
                val id = (entry.row.item as? ItemRef.Folder)?.id ?: (entry.row.item as? ItemRef.Project)?.id
                if (entry.hasChildren && id != null) {
                    IconButton(onClick = { send(Event.Pointer(PointerEvent.ToggleExpanded(id))) }, modifier = Modifier.size(28.dp)) {
                        Icon(
                            Icons.ExpandMore,
                            contentDescription = if (entry.expanded) "Collapse" else "Expand",
                            modifier = Modifier.rotate(if (entry.expanded) 0f else -90f),
                        )
                    }
                } else {
                    Spacer(Modifier.width(28.dp))
                }
                EntryIcon(entry)
                Text(
                    entry.title,
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f).padding(start = 8.dp),
                )
                if (entry.overdue.isNotEmpty()) {
                    Text(entry.overdue, style = ChipText, color = LocalExtraColors.current.overdue, modifier = Modifier.padding(horizontal = 4.dp))
                }
                Text(entry.count, style = ChipText, color = LocalExtraColors.current.muted, modifier = Modifier.padding(horizontal = 4.dp))
                if (entry.source !is Source.Today && entry.source !is Source.Stash) {
                    IconButton(
                        onClick = {
                            send(Event.Pointer(PointerEvent.Click(entry.row, Modifiers(range = false, toggle = false))))
                            send(Event.Command(CommandId.ACTIONMENU))
                        },
                        modifier = Modifier.size(32.dp).testTag("entry-menu:${entry.title}"),
                    ) {
                        Icon(Icons.More, contentDescription = "Actions for ${entry.title}", modifier = Modifier.size(18.dp))
                    }
                } else {
                    Spacer(Modifier.width(32.dp))
                }
            }
        }
        if (inbox != null) {
            item(key = "new-project") {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier =
                        Modifier.fillMaxWidth()
                            .height(44.dp)
                            .clickable { send(Event.Pointer(PointerEvent.Run(inbox.row, CommandId.NEWBELOW))) }
                            .padding(start = 8.dp + 28.dp, end = 4.dp)
                            .testTag("new-project"),
                ) {
                    Icon(Icons.Add, contentDescription = null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(20.dp))
                    Text("New project", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(start = 8.dp))
                }
            }
        }
    }
}

private fun itemKeyOf(entry: SourceEntryVm): String =
    when (val item = entry.row.item) {
        is ItemRef.Folder -> "folder:${item.id}"
        is ItemRef.Project -> "project:${item.id}"
        else -> entry.title
    }

@Composable
fun EntryIcon(entry: SourceEntryVm) {
    val dark = MaterialTheme.colorScheme.surface.run { red + green + blue } < 1.5f
    val color = presetColor(entry.color, dark)
    Box(Modifier.size(20.dp), contentAlignment = Alignment.Center) {
        when {
            entry.icon.isNotEmpty() -> Text(entry.icon, style = MaterialTheme.typography.bodyMedium)
            entry.source is Source.Today -> Icon(Icons.Today, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(18.dp))
            entry.source is Source.Inbox -> Icon(Icons.Inbox, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
            entry.source is Source.Stash -> Icon(Icons.Stash, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
            entry.isFolder -> Icon(Icons.Folder, null, tint = color ?: MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
            else -> Box(Modifier.size(10.dp).clip(CircleShape).background(color ?: MaterialTheme.colorScheme.outline))
        }
    }
}

/** The sources pane of the wide layout: the entries above the selected source's lists. */
@Composable
fun SourcesColumn(vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    Column(modifier) {
        SourceEntries(vm, send, onPicked = {}, modifier = Modifier.fillMaxWidth().weight(0.4f))
        Box(Modifier.fillMaxWidth().height(1.dp).background(MaterialTheme.colorScheme.outlineVariant))
        SourceLists(vm, send, Modifier.fillMaxSize().weight(0.6f))
    }
}
