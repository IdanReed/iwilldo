package com.idanreed.iwilldo.widget

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.LocalSize
import androidx.glance.action.ActionParameters
import androidx.glance.action.actionParametersOf
import androidx.glance.action.actionStartActivity
import androidx.glance.action.clickable
import androidx.glance.appwidget.CheckBox
import androidx.glance.appwidget.CheckboxDefaults
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.ActionCallback
import androidx.glance.appwidget.action.actionRunCallback
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.background
import androidx.glance.color.ColorProvider
import androidx.glance.layout.Alignment
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.size
import androidx.glance.layout.width
import androidx.glance.semantics.contentDescription
import androidx.glance.semantics.semantics
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextDecoration
import androidx.glance.text.TextStyle
import com.idanreed.iwilldo.IWillDoApp
import com.idanreed.iwilldo.MainActivity
import com.idanreed.iwilldo.capture.CaptureActivity
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.NatureVm
import com.idanreed.iwilldo.shared.TodayWidgetVm
import com.idanreed.iwilldo.shared.WidgetEvent
import com.idanreed.iwilldo.shared.WidgetRowVm
import com.idanreed.iwilldo.sync.SyncWorker
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The interactive Today widget (PLAN §5): the core's `TodayWidgetVm` (the
 * title, today's tasks through Yours/All, "3 overdue"), a checkbox per task
 * that toggles it without opening the app (`WidgetEvent.ToggleDone`), and an
 * add button that opens the capture dialog. The title opens the app.
 */
class TodayWidget : GlanceAppWidget() {
    override val sizeMode: SizeMode = SizeMode.Exact

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        // The launcher asked for a redraw (placement, its update period): the
        // core re-sends the widget, which also rolls the title over midnight.
        (context.applicationContext as? IWillDoApp)?.core?.update(Event.Widget(WidgetEvent.Refresh))
        val flow = WidgetStore.flow(context)
        provideContent {
            val today by flow.collectAsState()
            TodayWidgetContent(today)
        }
    }
}

class TodayWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = TodayWidget()
}

/**
 * A task's checkbox: `WidgetEvent.ToggleDone` to the app's core (a cold
 * process starts it; the event waits for the replica). The broadcast stays
 * alive until the core has sent the widget's new state (so the write is
 * done), then a sync is queued for when the device is online.
 */
class ToggleDoneAction : ActionCallback {
    override suspend fun onAction(context: Context, glanceId: GlanceId, parameters: ActionParameters) {
        val task = parameters[TaskKey] ?: return
        val app = context.applicationContext as? IWillDoApp ?: return
        val before = WidgetStore.get(context)
        app.core.update(Event.Widget(WidgetEvent.ToggleDone(task)))
        withTimeoutOrNull(ANSWER_TIMEOUT_MS) { WidgetStore.flow(context).first { it != null && it != before } }
        SyncWorker.syncSoon(context)
    }

    companion object {
        val TaskKey = ActionParameters.Key<String>("task")
        private const val ANSWER_TIMEOUT_MS = 8_000L
    }
}

private object WidgetColors {
    val background = ColorProvider(day = Color(0xFFF8F8FA), night = Color(0xFF1D1D21))
    val text = ColorProvider(day = Color(0xFF1B1B1F), night = Color(0xFFE4E2E6))
    val muted = ColorProvider(day = Color(0xFF6B6B73), night = Color(0xFF9E9DA6))
    val overdue = ColorProvider(day = Color(0xFFC62828), night = Color(0xFFEF9A9A))
    val accent = ColorProvider(day = Color(0xFF3F51B5), night = Color(0xFF9FA8DA))
    val onAccent = ColorProvider(day = Color.White, night = Color(0xFF101030))
    val red = ColorProvider(day = Color(0xFFD32F2F), night = Color(0xFFEF5350))
    val green = ColorProvider(day = Color(0xFF2E7D32), night = Color(0xFF66BB6A))
}

private val ROW_HEIGHT = 30.dp

/**
 * How many of [rows] task rows a widget [height] dp tall shows, and whether
 * a "+N more" line follows: the rows that fit under the title (and the
 * overdue line), one fewer when the rest needs the "more" line. Counted from
 * the real height, so a 3×2 widget fills its rows (T5 D16). At least one
 * row shows; a widget too short for a row and the "more" line drops the line.
 */
fun widgetRows(height: Float, overdue: Boolean, rows: Int): Pair<Int, Boolean> {
    // The padding (12 + 12), the title (and overdue) line beside the 32 dp +, the gap.
    val header = maxOf(32f, TITLE_LINE + if (overdue) OVERDUE_LINE else 0f)
    val room = height - 24f - header - 6f
    val row = ROW_HEIGHT.value
    val fits = (room / row).toInt()
    if (rows <= fits) return rows to false
    val withMore = ((room - MORE_LINE) / row).toInt()
    return if (withMore >= 1) withMore to true else minOf(1, rows) to false
}

private const val TITLE_LINE = 20f
private const val OVERDUE_LINE = 17f
private const val MORE_LINE = 18f

/** The widget's body for [today] (null: the core hasn't sent one yet). */
@Composable
fun TodayWidgetContent(today: TodayWidgetVm?) {
    val size = LocalSize.current
    Column(
        modifier = GlanceModifier.fillMaxSize().background(WidgetColors.background).cornerRadius(16.dp).padding(12.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = GlanceModifier.fillMaxWidth()) {
            Column(GlanceModifier.defaultWeight().clickable(actionStartActivity<MainActivity>())) {
                Text(
                    today?.title?.takeIf { it.isNotEmpty() } ?: "Today",
                    style = TextStyle(color = WidgetColors.text, fontSize = 15.sp, fontWeight = FontWeight.Bold),
                    maxLines = 1,
                )
                if (!today?.overdue.isNullOrEmpty()) {
                    Text(today!!.overdue, style = TextStyle(color = WidgetColors.overdue, fontSize = 12.sp), maxLines = 1)
                }
            }
            Box(
                contentAlignment = Alignment.Center,
                modifier =
                    GlanceModifier.size(32.dp)
                        .cornerRadius(16.dp)
                        .background(WidgetColors.accent)
                        .clickable(actionStartActivity<CaptureActivity>())
                        .semantics { contentDescription = "Add a task" },
            ) {
                Text("+", style = TextStyle(color = WidgetColors.onAccent, fontSize = 20.sp, fontWeight = FontWeight.Bold))
            }
        }
        Spacer(GlanceModifier.height(6.dp))
        when {
            today == null -> Muted("Open IWillDo to load today's tasks")
            today.rows.isEmpty() -> Muted(today.empty)
            else -> {
                val (shown, more) = widgetRows(size.height.value, today.overdue.isNotEmpty(), today.rows.size)
                for (row in today.rows.take(shown)) WidgetTaskRow(row)
                if (more) {
                    Text(
                        "+${today.rows.size - shown} more",
                        style = TextStyle(color = WidgetColors.muted, fontSize = 12.sp),
                        maxLines = 1,
                        modifier = GlanceModifier.padding(start = 6.dp, top = 2.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun Muted(text: String) {
    Text(text, style = TextStyle(color = WidgetColors.muted, fontSize = 13.sp), modifier = GlanceModifier.padding(vertical = 6.dp))
}

@Composable
private fun WidgetTaskRow(row: WidgetRowVm) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = GlanceModifier.fillMaxWidth().height(ROW_HEIGHT)) {
        val marker =
            when (row.nature) {
                NatureVm.RED -> WidgetColors.red
                NatureVm.GREEN -> WidgetColors.green
                NatureVm.UNKNOWN -> null
            }
        Box(GlanceModifier.width(3.dp).height(18.dp).let { if (marker != null) it.background(marker) else it }) {}
        CheckBox(
            checked = row.done,
            onCheckedChange = actionRunCallback<ToggleDoneAction>(actionParametersOf(ToggleDoneAction.TaskKey to row.task)),
            text = row.title,
            style =
                TextStyle(
                    color = if (row.done) WidgetColors.muted else WidgetColors.text,
                    fontSize = 14.sp,
                    textDecoration = if (row.done) TextDecoration.LineThrough else TextDecoration.None,
                ),
            colors = CheckboxDefaults.colors(checkedColor = WidgetColors.accent, uncheckedColor = WidgetColors.muted),
            maxLines = 1,
            modifier = GlanceModifier.defaultWeight().semantics { contentDescription = "task:${row.title}" },
        )
    }
}
