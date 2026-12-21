package com.idanreed.iwilldo

import android.appwidget.AppWidgetHost
import android.appwidget.AppWidgetHostView
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.widget.CompoundButton
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.widget.TodayWidgetReceiver
import com.idanreed.iwilldo.widget.WidgetStore
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The interactive Today widget on a device (Idid's placement technique):
 * this test is the widget host, as a launcher would be. It binds the Today
 * widget, waits for the core's tasks to arrive in the host view through the
 * real Glance pipeline, taps a task's checkbox there, and expects the real
 * core to have toggled it (`WidgetEvent.ToggleDone`) and the widget to
 * redraw it done — with no activity of the app open.
 */
@RunWith(AndroidJUnit4::class)
class WidgetToggleTest {
    @get:Rule val failures = FailureShots()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val manager = AppWidgetManager.getInstance(context)
    private val host = AppWidgetHost(context, HOST_ID)
    private var widgetId = AppWidgetManager.INVALID_APPWIDGET_ID

    @Before
    fun setUp() {
        freshDevice(seed = true)
        // Lets this app bind widgets without the system's confirmation dialog.
        shell("appwidget grantbind --package ${context.packageName} --user 0")
        instrumentation.runOnMainSync { host.startListening() }
        widgetId = host.allocateAppWidgetId()
    }

    @After
    fun tearDown() {
        instrumentation.runOnMainSync {
            host.deleteAppWidgetId(widgetId)
            host.stopListening()
        }
        freshDevice()
    }

    private fun today(): String = vm().plan.days.first { it.isToday }.date

    private fun done(title: String): Boolean =
        vm().plan.days.first { it.isToday }.list.done.any { it.title == title && it.kind == RowKind.TASK }

    @Test
    fun aTapOnTheWidgetsCheckboxTogglesTheTask() {
        waitFor("the plan") { vm().plan.days.takeIf { it.size == 14 } }
        for (t in listOf("Water plants", "Call mum")) core().update(Event.Capture("$t @${today()}"))
        waitFor("the widget's view model") { WidgetStore.get(context)?.rows?.takeIf { it.size == 2 } }

        val provider = ComponentName(context, TodayWidgetReceiver::class.java)
        assertTrue("bind $provider", manager.bindAppWidgetIdIfAllowed(widgetId, provider))
        // A 3×2 placement's size, as a launcher reports it (the widget draws at its exact size).
        manager.updateAppWidgetOptions(
            widgetId,
            android.os.Bundle().apply {
                putInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 250)
                putInt(AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH, 250)
                putInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 200)
                putInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 200)
                putParcelableArrayList(AppWidgetManager.OPTION_APPWIDGET_SIZES, arrayListOf(android.util.SizeF(250f, 200f)))
            },
        )
        lateinit var hostView: AppWidgetHostView
        instrumentation.runOnMainSync {
            hostView = host.createView(context, widgetId, manager.getAppWidgetInfo(widgetId))
            hostView.measure(exactly(900), exactly(700))
            hostView.layout(0, 0, 900, 700)
        }
        drawn = hostView

        // The provider's composition reaches the host as RemoteViews.
        val box = waitFor("the task's checkbox in the widget") { checkbox(hostView, "Call mum") }
        assertTrue("unticked", !box.isChecked)
        instrumentation.runOnMainSync { box.performClick() }

        waitFor("the core toggled it") { true.takeIf { done("Call mum") } }
        waitFor("the widget's view model has it done") { WidgetStore.get(context)?.rows?.firstOrNull { it.title == "Call mum" && it.done } }
        waitFor("the widget redrew it ticked") { checkbox(hostView, "Call mum")?.takeIf { it.isChecked } }
        assertTrue("the other task is untouched", !done("Water plants"))
    }

    private fun shell(command: String) {
        instrumentation.uiAutomation.executeShellCommand(command).use { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).readBytes()
        }
    }

    /** The checkbox in the row Glance labels `task:<title>`. */
    private fun checkbox(root: View, title: String): CompoundButton? {
        val row = find(root) { it.contentDescription == "task:$title" } ?: return null
        return find(row) { it is CompoundButton } as? CompoundButton
    }

    private fun exactly(px: Int) = View.MeasureSpec.makeMeasureSpec(px, View.MeasureSpec.EXACTLY)

    private fun find(root: View, predicate: (View) -> Boolean): View? {
        var found: View? = null
        instrumentation.runOnMainSync { found = findIn(root, predicate) }
        return found
    }

    private fun findIn(view: View, predicate: (View) -> Boolean): View? {
        if (predicate(view)) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) findIn(view.getChildAt(i), predicate)?.let { return it }
        }
        return null
    }

    private var drawn: View? = null

    private fun <T : Any> waitFor(what: String, timeoutMs: Long = 20_000, probe: () -> T?): T {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (SystemClock.uptimeMillis() < deadline) {
            probe()?.let { return it }
            SystemClock.sleep(100)
        }
        drawn?.let { root -> instrumentation.runOnMainSync { dump(root, 0) } }
        throw AssertionError("timed out waiting for $what")
    }

    /** The host view's tree in the log, for a failed wait. */
    private fun dump(view: View, depth: Int) {
        val text = (view as? android.widget.TextView)?.text
        android.util.Log.e("WidgetToggleTest", "  ".repeat(depth) + "${view.javaClass.simpleName} desc=${view.contentDescription} text=$text clickable=${view.isClickable}")
        if (view is ViewGroup) for (i in 0 until view.childCount) dump(view.getChildAt(i), depth + 1)
    }

    private companion object {
        const val HOST_ID = 4712
    }
}
