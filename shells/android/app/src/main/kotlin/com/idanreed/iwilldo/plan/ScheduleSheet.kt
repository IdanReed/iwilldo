package com.idanreed.iwilldo.plan

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ListId
import com.idanreed.iwilldo.shared.ListVm
import kotlinx.coroutines.launch

/**
 * The schedule sheet (stub): the one-tap way to move a task where a drag
 * can't reach. In the spike only Today and Inbox work; each sends one
 * `Event.Drag` to the end of that list. The rest are placeholders for M3.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ScheduleSheet(lists: List<ListVm>, taskId: String, send: (Event) -> Unit, onDismiss: () -> Unit) {
    val task = lists.firstNotNullOfOrNull { l -> l.tasks.find { it.id == taskId } }
    if (task == null) {
        LaunchedEffect(Unit) { onDismiss() }
        return
    }
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val moveTo = { list: ListId ->
        moveToEndEvent(lists, taskId, list)?.let(send)
        scope.launch { state.hide() }.invokeOnCompletion { onDismiss() }
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = state, modifier = Modifier.testTag("schedule-sheet")) {
        Text(
            task.title,
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
        )
        SheetAction("Today", "sheet:today") { moveTo(ListId.TODAY) }
        SheetAction("Tomorrow", "sheet:tomorrow", null)
        SheetAction("Stash", "sheet:stash", null)
        SheetAction("Inbox", "sheet:inbox") { moveTo(ListId.INBOX) }
        SheetAction("Pick date…", "sheet:pick-date", null)
        SheetAction("Move to project…", "sheet:move-to-project", null)
    }
}

/** One sheet action; `onClick == null` is a disabled placeholder. */
@Composable
private fun SheetAction(label: String, tag: String, onClick: (() -> Unit)?) {
    val enabled = onClick != null
    ListItem(
        headlineContent = { Text(label) },
        supportingContent = if (enabled) null else ({ Text("Not in the spike yet") }),
        modifier =
            Modifier.fillMaxWidth()
                .clickable(enabled = enabled) { onClick?.invoke() }
                .alpha(if (enabled) 1f else 0.38f)
                .testTag(tag),
    )
}
