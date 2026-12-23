package com.idanreed.iwilldo.plan

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.RowRef
import com.idanreed.iwilldo.shared.RowVm
import com.idanreed.iwilldo.ui.CardShape
import com.idanreed.iwilldo.ui.RowActions
import com.idanreed.iwilldo.ui.TaskRow
import kotlin.math.roundToInt

/**
 * Drag between panes (PLAN §5: tablets and landscape get the desktop's
 * panes with drag between them). Each pane that takes drops registers a
 * [PaneTarget]; a drag whose finger leaves its own list for another pane
 * becomes [foreign]: the lifted row follows the finger over the panes
 * ([PaneDragOverlay]), a line shows where it would land, and the release
 * is one `PointerEvent.Drop` at that place. The core decides what it means
 * (a day schedules, a section moves, a source entry moves it to that
 * source).
 */
@Stable
class PaneDrag {
    private val targets = LinkedHashMap<String, PaneTarget>()

    /** A drag over another pane than its own, or null. */
    var foreign by mutableStateOf<Foreign?>(null)
        internal set

    fun register(key: String, target: PaneTarget) {
        targets[key] = target
    }

    fun unregister(key: String, target: PaneTarget) {
        if (targets[key] === target) targets.remove(key)
    }

    /** The pane under [root] (root px), other than [except]. */
    internal fun paneAt(root: Offset, except: String): PaneTarget? =
        targets.entries.firstOrNull { (key, t) -> key != except && root in t.bounds }?.value
}

/** A pane that takes drops: its bounds in the root, and the drop under a point. */
interface PaneTarget {
    val bounds: Rect

    /** Where a drop at [root] lands, and the y (root px) of the line that shows it. */
    fun target(root: Offset): Target?
}

/**
 * Where a drop lands: a line at [lineY] across [bounds], or, for a target
 * that takes the drop as a whole and is smaller than the lifted row (a day
 * of the month), its [bounds] outlined and its [label] above the row.
 */
data class Target(val at: DropAt, val lineY: Float, val bounds: Rect, val label: String? = null)

/** The dragged row, where the finger is (root px), and where it would land. */
data class Foreign(val row: RowVm, val root: Offset, val target: Target?)

val LocalPaneDrag = staticCompositionLocalOf<PaneDrag?> { null }

/**
 * A [DragList] as a target: the row under the finger takes the drop before
 * or after it (by which half the finger is in), a header prepends to its
 * list, an empty list's row drops into it, done rows and the space below
 * append.
 */
internal class ListTarget(
    private val state: LazyListState,
    private val rows: () -> List<PlanRow>,
    private val lists: () -> List<PlanList>,
    private val box: () -> Rect,
) : PaneTarget {
    override val bounds: Rect
        get() = box()

    override fun target(root: Offset): Target? {
        val b = box()
        val y = root.y - b.top
        val rows = rows()
        val items = state.layoutInfo.visibleItemsInfo
        val item = items.firstOrNull { y >= it.offset && y < it.offset + it.size && rows.getOrNull(it.index) is PlanRow.Header }
            ?: items.firstOrNull { y >= it.offset && y < it.offset + it.size }
        fun listOf(day: String) = lists().firstOrNull { it.date == day }?.list
        if (item == null) {
            val last = lists().lastOrNull() ?: return null
            val bottom = items.maxOfOrNull { it.offset + it.size } ?: 0
            return Target(DropAt.List(last.list, Edge.BOTTOM), b.top + bottom, b)
        }
        val top = b.top + item.offset
        val bottom = top + item.size
        return when (val row = rows.getOrNull(item.index)) {
            is PlanRow.Header -> listOf(row.day)?.let { Target(DropAt.List(it, Edge.TOP), bottom, b) }
            is PlanRow.Empty -> listOf(row.day)?.let { Target(DropAt.List(it, Edge.TOP), top + item.size / 2f, b) }
            is PlanRow.Extra -> listOf(row.day)?.let { Target(DropAt.List(it, Edge.BOTTOM), top, b) }
            is PlanRow.Task ->
                if (y < item.offset + item.size / 2f) Target(DropAt.Row(row.row.row, Edge.TOP), top, b)
                else Target(DropAt.Row(row.row.row, Edge.BOTTOM), bottom, b)
            null -> null
        }
    }
}

/** The sources' entries as a target: a drop on an entry moves the task to that source. */
class EntriesTarget(
    private val state: LazyListState,
    private val entries: () -> List<RowRef>,
    private val box: () -> Rect,
) : PaneTarget {
    override val bounds: Rect
        get() = box()

    override fun target(root: Offset): Target? {
        val b = box()
        val y = root.y - b.top
        val item = state.layoutInfo.visibleItemsInfo.firstOrNull { y >= it.offset && y < it.offset + it.size } ?: return null
        val row = entries().getOrNull(item.index) ?: return null
        return Target(DropAt.Row(row, Edge.TOP), b.top + item.offset + item.size / 2f, b)
    }
}

/** Tracks a composable's bounds in the root (for [PaneTarget.bounds]). */
@Stable
class BoundsHolder {
    var rect: Rect = Rect.Zero

    val modifier: Modifier = Modifier.onGloballyPositioned { rect = it.boundsInRoot() }
}

@Composable
fun rememberBounds(): BoundsHolder = remember { BoundsHolder() }

/**
 * The lifted row of a drag between panes, under the finger, and the line
 * where it would land. Over a labelled target the row is above the finger,
 * so the target stays in sight. Place it over the panes, filling the same area.
 */
@Composable
fun PaneDragOverlay(drag: PaneDrag, modifier: Modifier = Modifier) {
    val foreign = drag.foreign ?: return
    val origin = rememberBounds()
    val density = LocalDensity.current
    val width = 320.dp
    Box(modifier.fillMaxSize().then(origin.modifier).zIndex(2f)) {
        val o = origin.rect.topLeft
        val target = foreign.target
        val label = target?.label
        if (target != null && label != null) {
            Box(
                Modifier.offset { IntOffset((target.bounds.left - o.x).roundToInt(), (target.bounds.top - o.y).roundToInt()) }
                    .size(with(density) { target.bounds.size.toDpSize() })
                    .border(2.dp, MaterialTheme.colorScheme.primary)
                    .testTag("drop-cell")
            )
        } else if (target != null) {
            Box(
                Modifier.offset { IntOffset((target.bounds.left - o.x).roundToInt(), (target.lineY - o.y).roundToInt() - 1) }
                    .width(with(density) { target.bounds.width.toDp() })
                    .height(3.dp)
                    .background(MaterialTheme.colorScheme.primary)
                    .testTag("drop-line")
            )
        }
        Column(
            Modifier.offset {
                val left = foreign.root.x - o.x - width.toPx() / 2
                val top = foreign.root.y - o.y - (if (label != null) LABELLED_LIFT else PLAIN_LIFT).toPx()
                IntOffset(left.roundToInt(), top.roundToInt())
            }
                .width(width)
                .then(if (label != null) Modifier.shadow(8.dp, CardShape).background(MaterialTheme.colorScheme.surfaceContainerHighest, CardShape) else Modifier)
                .testTag("drag-overlay")
        ) {
            if (label != null) {
                Text(
                    label,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.padding(start = 16.dp, top = 6.dp).testTag("drop-label"),
                )
            }
            TaskRow(foreign.row, RowActions(), tag = null, lifted = 8.dp)
        }
    }
}

/** How far above the finger the lifted row's top is: around the finger, or, over a labelled target, clear of it. */
private val PLAIN_LIFT = 24.dp
private val LABELLED_LIFT = 116.dp
