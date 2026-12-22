package com.idanreed.iwilldo

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import com.idanreed.iwilldo.screenshots.TestApp
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.AppContent
import com.idanreed.iwilldo.ui.LocalInlineDialogs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The wide layout (tablets and landscape, PLAN §5: the desktop's panes) on a
 * 1024 × 640 dp tablet: where the panes and the + button go for the core's
 * `LayoutVm` and the open detail.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w1024dp-h640dp-land-mdpi", application = TestApp::class)
class WideLayoutTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val sent = mutableListOf<Event>()

    private fun show(name: String, edit: (ViewModel) -> ViewModel = { it }): ViewModel {
        val vm = edit(FixtureJson.load<ViewModel>(name))
        compose.setContent { CompositionLocalProvider(LocalInlineDialogs provides true) { AppContent(vm, { sent += it }) } }
        compose.waitForIdle()
        return vm
    }

    private fun bounds(tag: String) = compose.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().boundsInRoot

    private fun exists(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    /** The + is in the top bar, above every pane: it covers neither the plan's rows nor the detail's buttons (T5 D7). */
    @Test
    fun theAddButtonIsInTheTopBar() {
        show("app__detail_task")
        val add = bounds("add")
        for (pane in listOf("plan-list", "sources-list", "detail")) {
            assertTrue("+ $add is above $pane", add.bottom <= bounds(pane).top)
        }
        compose.onNodeWithTag("add", useUnmergedTree = true).performClick()
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.QUICKADD)), sent)
    }
}
