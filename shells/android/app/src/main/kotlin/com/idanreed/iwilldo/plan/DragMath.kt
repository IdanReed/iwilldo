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
 * Where the dragged row (key [draggedKey], its centre at [center]) belongs,
 * given the laid-out [slots] of [rows] (which already show the dragged row at
 * its current target). Returns its new target, or null while the layout
 * doesn't match [rows] yet (the caller retries on the next layout).
 *
 * The rule: the dragged row's slot steps past a neighbour once the dragged
 * centre crosses the neighbour's centre. After a step the neighbour has moved
 * by the dragged row's height, so stepping back needs the centre to travel
 * that far again: hysteresis, so rows of different heights never oscillate.
 * Headers are neighbours like any row, so crossing the `Today` header moves
 * the target into Today: a cross-list move is a reorder in one list.
 */
fun retarget(rows: List<PlanRow>, draggedKey: String, center: Float, slots: List<Slot>): Pos? {
    val from = rows.indexOfFirst { it.key == draggedKey }
    if (from < 0 || slots.isEmpty()) return null
    if (slots.any { rows.getOrNull(it.index)?.key != it.key }) return null
    val byIndex = slots.associateBy { it.index }
    var to = from
    if (from in byIndex) {
        while (true) {
            val next = byIndex[to + 1] ?: break
            if (center > next.center) to++ else break
        }
        if (to == from) {
            while (to - 1 >= FIRST_DROP_INDEX) {
                val prev = byIndex[to - 1] ?: break
                if (center < prev.center) to-- else break
            }
        }
    } else {
        // The dragged row's slot is off screen (a fast auto-scroll outran the
        // retargeting): place it by the visible rows alone. A pinned header
        // sits at the top whatever its index, so it can't anchor this.
        val anchors = slots.filterNot { rows[it.index] is PlanRow.Header && it.offset <= 0 }
        if (anchors.isEmpty()) return null
        to =
            if (anchors.first().index > from) {
                // Below us: go after the last row whose centre is above ours.
                anchors.lastOrNull { it.center < center }?.index ?: return null
            } else {
                // Above us: go before the first row whose centre is below ours.
                anchors.firstOrNull { it.center > center }?.index ?: return null
            }
    }
    return posAfterMove(rows, from, to.coerceAtLeast(FIRST_DROP_INDEX))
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
