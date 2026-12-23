package com.idanreed.iwilldo.widget

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.GlanceTheme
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
import androidx.glance.unit.ColorProvider
import com.idanreed.iwilldo.IWillDoApp
import com.idanreed.iwilldo.MainActivity
import com.idanreed.iwilldo.capture.CaptureActivity
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.NatureVm
import com.idanreed.iwilldo.shared.TodayWidgetVm
import com.idanreed.iwilldo.shared.WidgetEvent
import com.idanreed.iwilldo.shared.WidgetRowVm
import com.idanreed.iwilldo.sync.SyncWorker
import com.idanreed.iwilldo.ui.Shades
import com.idanreed.iwilldo.ui.shadesOf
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
        val themes = WidgetStore.theme(context)
        provideContent {
            val today by flow.collectAsState()
            val theme by themes.collectAsState()
            TodayWidgetContent(today, theme)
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

/** The widget's colours by day and by night (docs/layout.md §Themes: the core's palette). */
private class WidgetColors(
    val background: ColorProvider,
    val card: ColorProvider,
    val text: ColorProvider,
    val muted: ColorProvider,
    val danger: ColorProvider,
    val accent: ColorProvider,
    val onAccent: ColorProvider,
    val must: ColorProvider,
    val nice: ColorProvider,
)

/** The app's theme, or the device's own colours before the app has loaded once. */
@Composable
private fun widgetColors(theme: WidgetTheme?): WidgetColors {
    if (theme == null) {
        val c = GlanceTheme.colors
        return WidgetColors(c.widgetBackground, c.surface, c.onSurface, c.onSurfaceVariant, c.error, c.primary, c.onPrimary, c.error, c.primary)
    }
    val day = shadesOf(theme.day.palette, theme.day.dark)
    val night = shadesOf(theme.night.palette, theme.night.dark)
    fun of(role: (Shades) -> Color) = ColorProvider(day = role(day), night = role(night))
    return WidgetColors(
        background = of { it.plan },
        card = of { it.card },
        text = of { it.text },
        muted = of { it.muted },
        danger = of { it.danger },
        accent = of { it.accent },
        onAccent = of { it.onAccent },
        must = of { it.must },
        nice = of { it.nice },
    )
}

private val LocalWidgetColors = staticCompositionLocalOf<WidgetColors> { error("no TodayWidgetContent") }

/** A row with its gap: the block is 2 dp less. */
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

/** The widget's body for [today] (null: the core hasn't sent one yet) in the app's [theme]. */
@Composable
fun TodayWidgetContent(today: TodayWidgetVm?, theme: WidgetTheme?) {
    GlanceTheme {
        CompositionLocalProvider(LocalWidgetColors provides widgetColors(theme)) { Body(today) }
    }
}

@Composable
private fun Body(today: TodayWidgetVm?) {
    val colors = LocalWidgetColors.current
    val size = LocalSize.current
    Column(
        modifier = GlanceModifier.fillMaxSize().background(colors.background).cornerRadius(16.dp).padding(12.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = GlanceModifier.fillMaxWidth()) {
            Column(GlanceModifier.defaultWeight().clickable(actionStartActivity<MainActivity>())) {
                Text(
                    today?.title?.takeIf { it.isNotEmpty() } ?: "Today",
                    style = TextStyle(color = colors.text, fontSize = 15.sp, fontWeight = FontWeight.Bold),
                    maxLines = 1,
                )
                if (!today?.overdue.isNullOrEmpty()) {
                    Text(today!!.overdue, style = TextStyle(color = colors.danger, fontSize = 12.sp), maxLines = 1)
                }
            }
            Box(
                contentAlignment = Alignment.Center,
                modifier =
                    GlanceModifier.size(32.dp)
                        .cornerRadius(16.dp)
                        .background(colors.accent)
                        .clickable(actionStartActivity<CaptureActivity>())
                        .semantics { contentDescription = "Add a task" },
            ) {
                Text("+", style = TextStyle(color = colors.onAccent, fontSize = 20.sp, fontWeight = FontWeight.Bold))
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
                        style = TextStyle(color = colors.muted, fontSize = 12.sp),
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
    val colors = LocalWidgetColors.current
    Text(text, style = TextStyle(color = colors.muted, fontSize = 13.sp), modifier = GlanceModifier.padding(vertical = 6.dp))
}

@Composable
private fun WidgetTaskRow(row: WidgetRowVm) {
    val colors = LocalWidgetColors.current
    Box(GlanceModifier.fillMaxWidth().height(ROW_HEIGHT).padding(vertical = 1.dp)) {
        TaskBlock(row, colors)
    }
}

/** A task's block, as in the app. */
@Composable
private fun TaskBlock(row: WidgetRowVm, colors: WidgetColors) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = GlanceModifier.fillMaxSize().background(colors.card).cornerRadius(6.dp).padding(horizontal = 4.dp),
    ) {
        val marker =
            when (row.nature) {
                NatureVm.RED -> colors.must
                NatureVm.GREEN -> colors.nice
                NatureVm.UNKNOWN -> null
            }
        Box(GlanceModifier.width(3.dp).height(18.dp).let { if (marker != null) it.background(marker) else it }) {}
        CheckBox(
            checked = row.done,
            onCheckedChange = actionRunCallback<ToggleDoneAction>(actionParametersOf(ToggleDoneAction.TaskKey to row.task)),
            text = row.title,
            style =
                TextStyle(
                    color = if (row.done) colors.muted else colors.text,
                    fontSize = 14.sp,
                    textDecoration = if (row.done) TextDecoration.LineThrough else TextDecoration.None,
                ),
            colors = CheckboxDefaults.colors(checkedColor = colors.accent, uncheckedColor = colors.muted),
            maxLines = 1,
            modifier = GlanceModifier.defaultWeight().semantics { contentDescription = "task:${row.title}" },
        )
    }
}
