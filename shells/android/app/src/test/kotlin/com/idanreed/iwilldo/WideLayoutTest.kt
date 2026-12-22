package com.idanreed.iwilldo

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.screenshots.TestApp
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.AppContent
import com.idanreed.iwilldo.ui.LocalInlineDialogs
import com.idanreed.iwilldo.ui.entriesColumn
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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

    /** A node tagged [tag] is on screen (a closed drawer's content is composed off its left edge). */
    private fun exists(tag: String) =
        compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().any { it.layoutInfo.isPlaced && it.boundsInRoot.right > 1f }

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

    /** With the detail open below 1200 dp the entries go behind the menu button: three panes, not four (T5 D8). */
    @Test
    fun theDetailFoldsTheEntriesIntoTheDrawer() {
        show("app__detail_task")
        assertFalse(exists("entries"))
        assertTrue(exists("open-sources"))
        for (pane in listOf("sources-list", "plan-list", "detail")) assertTrue("$pane: ${bounds(pane)}", bounds(pane).width >= 280f)
    }

    @Test
    fun withoutTheDetailTheEntriesKeepTheirColumn() {
        show("app__loaded")
        assertTrue(exists("entries"))
        assertFalse(exists("open-sources"))
    }

    @Test
    fun theEntriesColumnsWidths() {
        val loaded = FixtureJson.load<ViewModel>("app__loaded")
        val detail = FixtureJson.load<ViewModel>("app__detail_task")
        assertFalse(entriesColumn(loaded, 899.dp))
        assertTrue(entriesColumn(loaded, 900.dp))
        assertFalse(entriesColumn(detail, 1199.dp))
        assertTrue(entriesColumn(detail, 1200.dp))
    }

    /** Zen (the core's `sources_visible = false`) leaves the plan alone; the menu brings the sources back (T5 D18). */
    @Test
    fun zenHidesTheSources() {
        val vm = show("app__zen")
        assertFalse(vm.layout.sourcesVisible)
        assertFalse(exists("entries"))
        assertFalse(exists("sources-list"))
        assertFalse(exists("open-sources"))
        assertTrue(exists("plan-list"))
        compose.onNodeWithTag("menu").performClick()
        compose.onNodeWithTag("menu:sources").assertTextEquals("Show the sources").performClick()
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.TOGGLESOURCES)), sent)
    }

    @Test
    fun theMenuHidesTheSources() {
        show("app__loaded")
        assertTrue(exists("sources-list"))
        compose.onNodeWithTag("menu").performClick()
        compose.onNodeWithTag("menu:sources").assertTextEquals("Hide the sources").performClick()
        compose.waitForIdle()
        assertEquals(listOf(Event.Command(CommandId.TOGGLESOURCES)), sent)
    }
}
