package com.idanreed.iwilldo.plan

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.geometry.Offset
import com.idanreed.iwilldo.shared.Event
import kotlin.math.sign

/** One drag, from the long press until the core has answered the drop. */
@Stable
internal class DragSession(
    val taskId: String,
    /** The finger's y minus the row's top when the drag started. */
    val grabY: Float,
    val rowHeight: Int,
    origin: Pos,
    fingerY: Float,
) {
    var fingerY by mutableFloatStateOf(fingerY)

    /** Where the dragged task would land: the preview shows it there. */
    var target by mutableStateOf(origin)

    /** Released (or cancelled): the overlay settles into the slot. */
    var dropped by mutableStateOf(false)
        internal set

    /** The overlay's top while it settles. */
    var settleTop by mutableFloatStateOf(0f)

    /** The overlay has settled and is gone; the slot shows the row again. */
    var settled by mutableStateOf(false)
        internal set

    /** The finger is over another pane ([PaneDrag]): this list shows the row at home. */
    var foreign by mutableStateOf(false)
        internal set

    /** The core has answered the drop (or there was nothing to send). */
    internal var answered = false
    internal var listsAtDrop: List<PlanList>? = null
}

/**
 * The plan list's drag state. It owns the in-flight preview only: the drop is
 * one `PointerEvent.Drop` to the core, and the preview ends as soon as the core's
 * next view model arrives (or after [ANSWER_TIMEOUT_MILLIS]), so the list
 * then shows whatever the core decided.
 *
 * [rows], [lists] and the pixel sizes are refreshed after every composition.
 */
@Stable
internal class PlanDragController(private val listState: LazyListState) {
    var session by mutableStateOf<DragSession?>(null)
        private set

    var rows: List<PlanRow> = emptyList()
    var lists: List<PlanList> = emptyList()

    /** The selected rows of these lists, in display order (dragged together). */
    var selection: List<com.idanreed.iwilldo.shared.RowRef> = emptyList()
    var zonePx = 0f
    var emptyPx = 0
    var maxSpeedPx = 0f

    /** Drags between panes (wide layouts), this list's key there, and its bounds in the root. */
    var panes: PaneDrag? = null
    var paneKey: String = ""
    var boundsInRoot: androidx.compose.ui.geometry.Rect = androidx.compose.ui.geometry.Rect.Zero

    val preview: Preview?
        get() = session?.let { Preview(it.taskId, it.target) }

    private val viewportHeight: Float
        get() = listState.layoutInfo.viewportSize.height.toFloat()

    private fun slots(): List<Slot> =
        listState.layoutInfo.visibleItemsInfo.map { Slot(it.index, it.key, it.offset, it.size) }

    /** The dragged row's top as drawn: under the finger, inside the viewport. */
    fun overlayTop(s: DragSession): Float =
        if (s.dropped) {
            s.settleTop
        } else {
            (s.fingerY - s.grabY).coerceIn(0f, maxOf(0f, viewportHeight - s.rowHeight))
        }

    /** A long press at [at]: starts a drag if a task is there. */
    fun start(at: Offset): Boolean {
        session?.let { if (it.dropped) finish(it) else return false }
        val slot = slotAt(at.y, slots(), rows) ?: return false
        val row = rows.getOrNull(slot.index) as? PlanRow.Task ?: return false
        if (!row.row.draggable) return false
        session = DragSession(row.id, at.y - slot.offset, slot.size, Pos(row.day, row.index), at.y)
        return true
    }

    fun move(at: Offset) {
        val s = session?.takeUnless { it.dropped } ?: return
        val panes = panes
        if (panes != null) {
            val root = at + boundsInRoot.topLeft
            val other = if (root in boundsInRoot) null else panes.paneAt(root, except = paneKey)
            if (other != null) {
                if (!s.foreign) {
                    s.foreign = true
                    positionOf(lists, s.taskId)?.let { s.target = it }
                }
                rowOf(lists, s.taskId)?.let { panes.foreign = Foreign(it, root, other.target(root)) }
                return
            }
            if (s.foreign) {
                s.foreign = false
                panes.foreign = null
            }
        }
        s.fingerY = at.y
        retarget()
    }

    /** Re-derives the target from the finger and the current layout. */
    fun retarget() {
        val s = session?.takeUnless { it.dropped || it.foreign } ?: return
        val center = overlayTop(s) + s.rowHeight / 2f
        val pos = retarget(rows, taskKey(s.taskId), center, s.rowHeight, slots(), emptyPx) ?: return
        if (pos != s.target) {
            // Anchor the next layout by index, not by key: with key anchoring a
            // slot that is the first visible row would drag the list along.
            listState.requestScrollToItem(listState.firstVisibleItemIndex, listState.firstVisibleItemScrollOffset)
            s.target = pos
        }
    }

    /** The finger lifted: the event to send, or null if it was dropped where it started. */
    fun drop(): Event.Pointer? {
        val s = session?.takeUnless { it.dropped } ?: return null
        if (s.foreign) return dropOnOtherPane(s)
        retarget()
        val event = dropEvent(lists, s.taskId, s.target, selection)
        if (event == null) {
            positionOf(lists, s.taskId)?.let { s.target = it }
            s.answered = true
        }
        s.listsAtDrop = lists
        s.settleTop = overlayTop(s)
        s.dropped = true
        return event
    }

    /** Released over another pane: one drop there; this list's row stays home. */
    private fun dropOnOtherPane(s: DragSession): Event.Pointer? {
        val target = panes?.foreign?.target
        panes?.foreign = null
        s.foreign = false
        val dragged = rowOf(lists, s.taskId)
        s.answered = true
        s.settled = true
        s.dropped = true
        finish(s)
        val at = target?.at ?: return null
        dragged ?: return null
        val rows = if (dragged.selected && dragged.row in selection) selection else listOf(dragged.row)
        return Event.Pointer(com.idanreed.iwilldo.shared.PointerEvent.Drop(rows, at))
    }

    /** The gesture was cancelled: nothing is sent, the row settles back. */
    fun cancel() {
        val s = session?.takeUnless { it.dropped } ?: return
        if (s.foreign) {
            panes?.foreign = null
            s.foreign = false
        }
        val home = positionOf(lists, s.taskId)
        if (home == null) {
            finish(s)
            return
        }
        s.target = home
        s.answered = true
        s.settleTop = overlayTop(s)
        s.dropped = true
    }

    /** The core's lists changed. */
    fun onLists(lists: List<PlanList>) {
        val s = session ?: return
        if (positionOf(lists, s.taskId) == null) {
            finish(s) // the task is gone (deleted elsewhere): drop the drag
            return
        }
        if (s.dropped && !s.answered && lists != s.listsAtDrop) {
            s.answered = true
            finishIfDone(s)
        }
    }

    /** Animates the overlay into the dragged row's slot. */
    suspend fun settle(s: DragSession) {
        withFrameNanos {} // the list lays the final preview out first
        val slot = listState.layoutInfo.visibleItemsInfo.firstOrNull { it.key == taskKey(s.taskId) }
        if (slot != null) {
            animate(s.settleTop, slot.offset.toFloat(), animationSpec = tween(SETTLE_MILLIS)) { value, _ ->
                s.settleTop = value
            }
        }
        s.settled = true
        finishIfDone(s)
    }

    fun finish(s: DragSession) {
        if (session === s) session = null
    }

    private fun finishIfDone(s: DragSession) {
        if (s.settled && s.answered) finish(s)
    }

    /** Auto-scroll velocity in px/s (0 when the finger is outside the edge zones). */
    fun velocity(): Float {
        val s = session?.takeUnless { it.dropped || it.foreign } ?: return 0f
        return autoScrollVelocity(s.fingerY, viewportHeight, zonePx, maxSpeedPx)
    }

    fun autoScrollDirection(): Int = velocity().sign.toInt()

    /** Scrolls while the finger stays in an edge zone and the list can move. */
    suspend fun autoScroll() {
        var last = withFrameNanos { it }
        while (true) {
            val now = withFrameNanos { it }
            val v = velocity()
            if (v == 0f) break
            val delta = v * (now - last) / 1_000_000_000f
            last = now
            if (delta == 0f) continue
            val consumed = listState.scrollBy(delta)
            if (consumed == 0f) break // reached the end
            retarget()
        }
    }

    companion object {
        const val SETTLE_MILLIS = 150
        const val ANSWER_TIMEOUT_MILLIS = 1_000L
    }
}
