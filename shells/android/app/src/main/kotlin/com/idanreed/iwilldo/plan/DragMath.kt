package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ListId
import com.idanreed.iwilldo.shared.ListVm

/*
 * The plan's drag math, kept free of Compose so the JVM tests cover it. All
 * positions are pixels along the list's main axis, relative to the top of the
 * LazyColumn (no content padding), as `LazyListLayoutInfo` reports them.
 */

/** A laid-out row: its index into the rows, its key, top and height. */
data class Slot(val index: Int, val key: Any, val offset: Int, val size: Int) {
    val center: Float
        get() = offset + size / 2f

    operator fun contains(y: Float): Boolean = y >= offset && y < offset + size
}

/**
 * The row under [y] when a long press starts. A sticky header is drawn over
 * the rows it's pinned above, so headers win.
 */
fun slotAt(y: Float, slots: List<Slot>, rows: List<PlanRow>): Slot? =
    slots.firstOrNull { y in it && rows.getOrNull(it.index) is PlanRow.Header }
        ?: slots.firstOrNull { y in it }

/**
 * Where the dragged row (key [draggedKey], [size] px tall, its centre at
 * [center]) belongs, given the laid-out [slots] of [rows] (which show the
 * dragged row's slot at its current target). Returns its new target, or
 * null while the layout doesn't match [rows] yet (the caller retries on the
 * next layout).
 *
 * The rule: the slot goes where its centre would be nearest the dragged
 * row's centre. That is computed against the rows as they'd lie without the
 * slot (rows below it move up by [size]), so it depends on where the finger
 * is and not on where the slot is now: no history, so rows of different
 * heights can't oscillate, and a row brought back to where it started is
 * back in its own place, half a row of slack either way. Going after row R
 * means the centre is past R's top (without the slot) plus half of R and
 * half of the dragged row.
 *
 * Headers count like any row, so crossing the `Today` header moves the
 * target into Today: a cross-list move is a reorder in one list. A header
 * pinned at the top (sticky, away from its place) isn't counted.
 */
fun retarget(rows: List<PlanRow>, draggedKey: String, center: Float, size: Int, slots: List<Slot>): Pos? {
    val from = rows.indexOfFirst { it.key == draggedKey }
    if (from < 0 || slots.isEmpty()) return null
    if (slots.any { rows.getOrNull(it.index)?.key != it.key }) return null
    val byIndex = slots.associateBy { it.index }
    val anchors = slots.filter { it.index != from && !pinned(it, rows, byIndex) }.sortedBy { it.index }
    if (anchors.isEmpty()) return null
    var after: Slot? = null
    for (a in anchors) {
        val top = if (a.index > from) a.offset - size else a.offset
        if (center > top + (a.size + size) / 2f) after = a else break
    }
    // In posAfterMove's terms: the dragged row leaves `from`, then goes in at `to`.
    val to =
        when {
            after == null -> anchors.first().index.let { if (it > from) it - 1 else it }
            after.index > from -> after.index
            else -> after.index + 1
        }
    return posAfterMove(rows, from, to.coerceAtLeast(FIRST_DROP_INDEX))
}

/** A sticky header drawn pinned at the top, rather than right above its next row. */
private fun pinned(s: Slot, rows: List<PlanRow>, byIndex: Map<Int, Slot>): Boolean {
    if (rows[s.index] !is PlanRow.Header || s.offset > 0) return false
    val next = byIndex[s.index + 1] ?: return s.index + 1 < rows.size
    return kotlin.math.abs(next.offset - (s.offset + s.size)) > 1
}

/** Nothing can go above the first list's header. */
private const val FIRST_DROP_INDEX = 1

/**
 * The target that moving row [from] to flat index [to] means: the list of the
 * nearest header above it, and how many of that list's tasks sit above it.
 */
fun posAfterMove(rows: List<PlanRow>, from: Int, to: Int): Pos? {
    val moved = rows.toMutableList()
    val row = moved.removeAt(from)
    moved.add(to.coerceIn(0, moved.size), row)
    val at = moved.indexOf(row)
    var list: ListId? = null
    var index = 0
    for (i in 0 until at) {
        when (val r = moved[i]) {
            is PlanRow.Header -> {
                list = r.list
                index = 0
            }
            is PlanRow.Task -> index++
            is PlanRow.Empty -> {}
        }
    }
    return list?.let { Pos(it, index) }
}

/**
 * The one event a drop sends: task [taskId], dropped at [target] (its place
 * in the target list once moved), as an `Event.Drag` in the core's terms
 * (indices into the lists as displayed before the drag). Null for a drop
 * where it started: a cancelled drag sends nothing.
 */
fun dropEvent(lists: List<ListVm>, taskId: String, target: Pos): Event.Drag? {
    val from = positionOf(lists, taskId) ?: return null
    val size = lists.find { it.id == target.list }?.tasks?.size ?: return null
    if (from.list == target.list) {
        val pos = target.index.coerceIn(0, size - 1)
        if (pos == from.index) return null
        // In its own list the dragged row sits above any target below it.
        val toIndex = if (pos > from.index) pos + 1 else pos
        return Event.Drag(from.list, from.index.toUInt(), target.list, toIndex.toUInt())
    }
    return Event.Drag(from.list, from.index.toUInt(), target.list, target.index.coerceIn(0, size).toUInt())
}

/** The schedule sheet's move: task [taskId] to the end of [list], or null if it is already there. */
fun moveToEndEvent(lists: List<ListVm>, taskId: String, list: ListId): Event.Drag? {
    val from = positionOf(lists, taskId) ?: return null
    val size = lists.find { it.id == list }?.tasks?.size ?: return null
    if (from.list == list && from.index == size - 1) return null
    return Event.Drag(from.list, from.index.toUInt(), list, size.toUInt())
}

/**
 * Auto-scroll velocity (px/s; negative = towards the top) for a finger at [y]
 * in a viewport [height] px tall: zero outside the edge zones, rising
 * linearly to [maxSpeed] at the edge (and beyond it, if the finger leaves the
 * list). A zone is [zone] px, or a third of a short viewport.
 */
fun autoScrollVelocity(y: Float, height: Float, zone: Float, maxSpeed: Float): Float {
    if (height <= 0f || zone <= 0f) return 0f
    val z = minOf(zone, height / 3f)
    val depth =
        when {
            y < z -> -(z - y) / z
            y > height - z -> (y - (height - z)) / z
            else -> return 0f
        }
    val magnitude = (MIN_SPEED_FRACTION + (1f - MIN_SPEED_FRACTION) * kotlin.math.abs(depth)).coerceAtMost(1f)
    return if (depth < 0f) -magnitude * maxSpeed else magnitude * maxSpeed
}

/** Just inside a zone the list already moves, slowly. */
private const val MIN_SPEED_FRACTION = 0.15f
