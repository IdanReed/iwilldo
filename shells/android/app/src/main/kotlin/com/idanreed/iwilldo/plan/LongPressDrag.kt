package com.idanreed.iwilldo.plan

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed

/**
 * Long-press-then-drag for a whole list, installed on the `LazyColumn`
 * itself (not on its rows), so the gesture survives its row scrolling out of
 * view or moving to another index.
 *
 * Until the long press fires, nothing is consumed: a quick swipe still
 * scrolls the list (the list's scrollable consumes it, which cancels the long
 * press) and a tap still reaches the row. Once it fires, every event of that
 * pointer is consumed in the **Initial** pass, before the list's scrollable
 * (a descendant of this modifier) sees it. Foundation's
 * `detectDragGesturesAfterLongPress` consumes in the Main pass instead, after
 * the scrollable; a first move past touch slop then starts a scroll and
 * cancels the drag, which fast fingers hit.
 *
 * [onStart] gets the long-press position and returns false if nothing there
 * can be dragged (a header). [onEnd] runs on release, [onCancel] when the
 * gesture is cancelled (by the system, or the modifier leaving the
 * composition).
 */
internal suspend fun PointerInputScope.detectLongPressDrag(
    onStart: (Offset) -> Boolean,
    onMove: (Offset) -> Unit,
    onEnd: () -> Unit,
    onCancel: () -> Unit,
) = awaitEachGesture {
    val down = awaitFirstDown(requireUnconsumed = false)
    val longPress = awaitLongPressOrCancellation(down.id) ?: return@awaitEachGesture
    if (!onStart(longPress.position)) return@awaitEachGesture
    longPress.consume()
    var released = false
    try {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            val change = event.changes.firstOrNull { it.id == longPress.id } ?: break
            if (change.changedToUpIgnoreConsumed()) {
                // A cancelled gesture (ACTION_CANCEL) arrives as an up that is
                // already consumed; only a real release drops.
                released = !change.isConsumed
                change.consume()
                break
            }
            if (change.position != change.previousPosition) onMove(change.position)
            change.consume()
        }
    } finally {
        if (released) onEnd() else onCancel()
    }
}
