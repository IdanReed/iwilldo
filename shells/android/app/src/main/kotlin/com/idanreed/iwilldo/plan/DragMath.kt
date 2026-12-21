package com.idanreed.iwilldo.plan

import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.RowRef
import com.idanreed.iwilldo.shared.PointerEvent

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
 * dragged row's slot at its current target). [emptySize] is the height of a
 * day's "No tasks" row. Returns its new target, or null while the layout
 * doesn't match [rows] yet (the caller retries on the next layout).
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
 * Without the slot, a day it is alone in shows its "No tasks" row instead:
 * that row counts as an anchor in the slot's place, and the rows below move
 * up by the difference only. Otherwise an empty day's row would vanish as the
 * slot enters it, the days below would jump up, and the target could flip to
 * the next day and back on every layout.
 *
 * Headers count like any row, so crossing a day's header moves the target
 * into that day: a cross-day move is a reorder in one list. A header pinned
 * at the top (sticky, away from its place) isn't counted.
 */
fun retarget(
    rows: List<PlanRow>,
    draggedKey: String,
    center: Float,
    size: Int,
    slots: List<Slot>,
    emptySize: Int,
): Pos? {
    val from = rows.indexOfFirst { it.key == draggedKey }
    if (from < 0 || slots.isEmpty()) return null
    if (slots.any { rows.getOrNull(it.index)?.key != it.key }) return null
    val byIndex = slots.associateBy { it.index }
    // Alone: no other task of its list around it (extras after it don't count).
    val alone = rows.getOrNull(from - 1) is PlanRow.Header && rows.getOrNull(from + 1) !is PlanRow.Task
    val shift = if (alone) size - emptySize else size
    val anchors =
        slots
            .filter { it.index != from && !pinned(it, rows, byIndex) }
            .map { if (it.index > from) it.copy(offset = it.offset - shift) else it }
            .toMutableList()
    // The day's "No tasks" row, where the slot is (only one anchor has index `from`).
    if (alone) byIndex[from]?.let { anchors += Slot(from, EMPTY_IN_PLACE, it.offset, emptySize) }
    anchors.sortBy { it.index }
    if (anchors.isEmpty()) return null
    var after: Slot? = null
    for (a in anchors) {
        if (center > a.offset + (a.size + size) / 2f) after = a else break
    }
    // In posAfterMove's terms: the dragged row leaves `from`, then goes in at
    // `to`. After the slot's own "No tasks" row is where it is.
    val to =
        when {
            after == null -> anchors.first().index.let { if (it > from) it - 1 else it }
            after.index >= from -> after.index
            else -> after.index + 1
        }
    return posAfterMove(rows, from, to.coerceAtLeast(FIRST_DROP_INDEX))
}

private const val EMPTY_IN_PLACE = "empty-in-place"

/** A sticky header drawn pinned at the top, rather than right above its next row. */
private fun pinned(s: Slot, rows: List<PlanRow>, byIndex: Map<Int, Slot>): Boolean {
    if (rows[s.index] !is PlanRow.Header || s.offset > 0) return false
    val next = byIndex[s.index + 1] ?: return s.index + 1 < rows.size
    return kotlin.math.abs(next.offset - (s.offset + s.size)) > 1
}

/** Nothing can go above the first day's header. */
private const val FIRST_DROP_INDEX = 1

/**
 * The target that moving row [from] to flat index [to] means: the day of the
 * nearest header above it, and how many of that day's tasks sit above it.
 */
fun posAfterMove(rows: List<PlanRow>, from: Int, to: Int): Pos? {
    val moved = rows.toMutableList()
    val row = moved.removeAt(from)
    moved.add(to.coerceIn(0, moved.size), row)
    val at = moved.indexOf(row)
    var day: String? = null
    var index = 0
    for (i in 0 until at) {
        when (val r = moved[i]) {
            is PlanRow.Header -> {
                day = r.day
                index = 0
            }
            is PlanRow.Task -> index++
            is PlanRow.Empty, is PlanRow.Extra -> {}
        }
    }
    return day?.let { Pos(it, index) }
}

/**
 * The one event a drop sends: task [taskId], dropped at [target] (its place
 * in the target day once moved), as `PointerEvent.Drop` with the dragged row
 * and where it landed, by id: before the task it now precedes, after the one
 * it follows, or into an empty day. The core checks the ids against its own
 * state and decides what the drop means (ADR 0003, "Pointer drops"). Null
 * for a drop where it started: a cancelled drag sends nothing.
 */
fun dropEvent(lists: List<PlanList>, taskId: String, target: Pos, selection: List<RowRef> = emptyList()): Event.Pointer? {
    val from = positionOf(lists, taskId) ?: return null
    val dragged = rowOf(lists, taskId) ?: return null
    val into = lists.find { it.date == target.day } ?: return null
    val others = into.tasks.filter { taskId(it) != taskId }
    val index = target.index.coerceIn(0, others.size)
    if (from.day == target.day && index == from.index) return null
    val at =
        when {
            others.isEmpty() -> DropAt.List(into.list, Edge.TOP)
            index == 0 -> DropAt.Row(others[0].row, Edge.TOP)
            else -> DropAt.Row(others[index - 1].row, Edge.BOTTOM)
        }
    // The dragged row, or the whole selection when it is part of it (the core
    // sorts them in display order and moves them as one batch).
    val rows = if (dragged.selected && dragged.row in selection) selection else listOf(dragged.row)
    return Event.Pointer(PointerEvent.Drop(rows, at))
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
