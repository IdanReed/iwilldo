package com.idanreed.iwilldo.screenshots

import android.view.View
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.glance.appwidget.ExperimentalGlanceRemoteViewsApi
import androidx.glance.appwidget.GlanceRemoteViews
import com.github.takahirom.roborazzi.captureRoboImage
import com.idanreed.iwilldo.FixtureJson
import com.idanreed.iwilldo.Themes
import com.idanreed.iwilldo.shared.PaletteName
import com.idanreed.iwilldo.shared.TodayWidgetVm
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.widget.TodayWidgetContent
import com.idanreed.iwilldo.widget.WidgetTheme
import kotlin.math.roundToInt
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.ParameterizedRobolectricTestRunner
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The Today widget through the real Glance pipeline (Idid's technique): the
 * widget's composition → `RemoteViews` (`GlanceRemoteViews`) → inflated by
 * `RemoteViews.apply` as a launcher would, on a wallpaper-coloured host.
 * The widget view models come from the fixtures (`ViewModel.widget`), at
 * the default 3×2 size and a small one, in the day and night themes.
 */
@OptIn(ExperimentalGlanceRemoteViewsApi::class)
@RunWith(ParameterizedRobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = TestApp::class)
class WidgetScreenshotTest(private val case: String) {
    @Test
    fun render() {
        val (fixture, size, night) = parse(case)
        if (night) RuntimeEnvironment.setQualifiers("+night")
        val today: TodayWidgetVm? = fixture?.let { FixtureJson.load<ViewModel>(it).widget }
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        val result = runBlocking { GlanceRemoteViews().compose(activity, size) { TodayWidgetContent(today, if (fixture == null) null else theme) } }
        val density = activity.resources.displayMetrics.density
        val margin = (8 * density).roundToInt()
        val host = FrameLayout(activity).apply { setBackgroundColor(WALLPAPER) }
        val widget = result.remoteViews.apply(activity, host)
        host.addView(
            widget,
            FrameLayout.LayoutParams((size.width.value * density).roundToInt(), (size.height.value * density).roundToInt())
                .apply { setMargins(margin, margin, margin, margin) },
        )
        activity.setContentView(host, FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT))
        host.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED)
        host.layout(0, 0, host.measuredWidth, host.measuredHeight)
        host.captureRoboImage(Screenshots.path("widget__$case"), Screenshots.options)
    }

    /** The app's two sides, as the store keeps them with the system's choice. */
    private val theme = WidgetTheme.next(WidgetTheme.next(null, Themes.vm(PaletteName.CLAUDEDARK)), Themes.vm(PaletteName.CLAUDELIGHT))

    companion object {
        private const val WALLPAPER = 0xFF37474F.toInt()

        private val SIZES = mapOf("3x2" to DpSize(250.dp, 180.dp), "2x1" to DpSize(180.dp, 100.dp), "4x3" to DpSize(330.dp, 280.dp))

        /** `<fixture or none>__<size>[__night]`. */
        private fun parse(case: String): Triple<String?, DpSize, Boolean> {
            val parts = case.split("__")
            val fixture = parts[0].takeIf { it != "none" }?.let { "app__$it" }
            return Triple(fixture, SIZES.getValue(parts[1]), parts.getOrNull(2) == "night")
        }

        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        fun cases(): List<Array<Any>> =
            listOf(
                "loaded__3x2",
                "loaded__3x2__night",
                "loaded__4x3",
                "loaded__2x1",
                "shared_yours__3x2",
                "empty_space__3x2",
                "empty_space__3x2__night",
                "welcome__3x2",
                "none__3x2",
            ).map { arrayOf<Any>(it) }
    }
}
