package com.idanreed.iwilldo.screenshots

import android.app.Application
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.RoborazziTaskType
import com.github.takahirom.roborazzi.roborazziSystemPropertyTaskType

/** A plain application for Robolectric: the JVM tests load no Rust core. */
class TestApp : Application()

/**
 * Golden screenshots: `app/src/test/screenshots/<name>.png` (Idid's setup).
 *
 * A plain `testDebugUnitTest` (T2, `nix run .#verify`) **verifies** them: a
 * missing or different golden fails the test. Roborazzi's own tasks keep
 * their meaning (`nix run .#android-screenshots -- record` rewrites them,
 * `-- compare` writes diffs to `build/outputs/roborazzi`). Update goldens
 * only together with a viewed diff.
 */
@OptIn(ExperimentalRoborazziApi::class)
object Screenshots {
    val options: RoborazziOptions
        get() {
            val requested = roborazziSystemPropertyTaskType()
            return RoborazziOptions(
                taskType = if (requested.isEnabled()) requested else RoborazziTaskType.Verify,
                compareOptions = RoborazziOptions.CompareOptions(changeThreshold = 0f),
            )
        }

    fun path(name: String) = "src/test/screenshots/$name.png"
}
