package com.idanreed.iwilldo

import androidx.activity.ComponentActivity
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import com.idanreed.iwilldo.capture.CaptureContent
import com.idanreed.iwilldo.screenshots.TestApp
import com.idanreed.iwilldo.shared.CaptureSheetVm
import com.idanreed.iwilldo.shared.CaptureWhen
import com.idanreed.iwilldo.shared.DialogEvent
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.shared.EditEvent
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.AppContent
import com.idanreed.iwilldo.ui.canGoBack
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The capture sheet (docs/layout.md "The capture sheet"): what each tap and keystroke sends, and that it fits a small phone. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w360dp-h780dp-xhdpi", application = TestApp::class)
class CaptureSheetTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val sent = mutableListOf<Event>()

    /** Taps beside the capture window's sheet. */
    private var outside = 0

    private val shown = mutableStateOf<ViewModel?>(null)

    private val ViewModel.sheet: CaptureSheetVm
        get() = (dialog as DialogVm.Capture).sheet!!

    /** The sheet over the app, or in the capture window. */
    private fun show(name: String, window: Boolean = false): ViewModel {
        val vm = FixtureJson.load<ViewModel>(name)
        shown.value = vm
        compose.setContent { shown.value?.let { if (window) CaptureContent(it, { e -> sent += e }) { outside++ } else AppContent(it, { e -> sent += e }) } }
        compose.waitForIdle()
        return vm
    }

    private fun tap(tag: String) {
        compose.onNodeWithTag(tag).performClick()
        compose.waitForIdle()
    }

    private fun tapIn(tag: String) {
        compose.onNodeWithTag(tag).performScrollTo()
        tap(tag)
    }

    private fun exists(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

    private fun takeSent(): List<Event> = sent.toList().also { sent.clear() }

    @Test
    fun theNameGoesWithEveryKeystrokeAndAddOrDoneSubmitsIt() {
        show("mobile__capture")
        compose.onNodeWithTag("editor-field").performTextInput("Buy paint")
        assertEquals(listOf(Event.Dialog(DialogEvent.Filter("Buy paint"))), takeSent())
        tap("editor-save")
        assertEquals(listOf(Event.Edit(EditEvent.Submit("Buy paint"))), takeSent())
        compose.onNodeWithTag("editor-field").performImeAction()
        assertEquals(listOf(Event.Edit(EditEvent.Submit("Buy paint"))), takeSent())
        // From the "where" field too.
        compose.onNodeWithTag("capture-filter").performScrollTo().performImeAction()
        assertEquals(listOf(Event.Edit(EditEvent.Submit("Buy paint"))), takeSent())
    }

    @Test
    fun aTapOnWhenOrWhereSendsTheChoiceBack() {
        val vm = show("mobile__capture")
        for (choice in vm.sheet.`when`) {
            tapIn("when:${choice.label}")
            assertEquals(listOf(Event.Dialog(DialogEvent.CaptureWhen(choice.`when`))), takeSent())
        }
        for (place in vm.sheet.places) {
            tapIn("place:${place.label}")
            assertEquals(listOf(Event.Dialog(DialogEvent.CaptureWhere(place.section))), takeSent())
        }
        compose.onNodeWithTag("when:Tomorrow").assertIsSelected()
        compose.onNodeWithTag("place:Home › Week").assertIsSelected()
        compose.onNodeWithTag("capture-place").assertTextEquals("Home › Week")
        compose.onNodeWithText("Must do").assertExists()
    }

    @Test
    fun typingInWhereFiltersThePlaces() {
        show("capture__empty")
        compose.onNodeWithTag("capture-filter").performScrollTo().performTextInput("wo")
        assertEquals(listOf(Event.Dialog(DialogEvent.CaptureFilter("wo"))), takeSent())
    }

    @Test
    fun anotherDayOpensThePickerWhoseDaysAreSentAsWhen() {
        val vm = show("capture__another_day")
        val quick = vm.sheet.picker!!.quick.last()
        tapIn("date:${quick.label}")
        assertEquals(listOf(Event.Dialog(DialogEvent.CaptureWhen(CaptureWhen.Day(quick.date)))), takeSent())
    }

    /** Without a name Add is dimmed but still asks the core, whose error shows at the name. */
    @Test
    fun addingWithoutANameShowsTheCoresError() {
        val vm = show("capture__empty")
        tap("editor-save")
        assertEquals(listOf(Event.Edit(EditEvent.Submit(""))), takeSent())
        shown.value = vm.copy(editing = vm.editing!!.copy(error = "Type a name."))
        compose.waitForIdle()
        compose.onNodeWithTag("editor-error", useUnmergedTree = true).assertTextEquals("Type a name.")
    }

    @Test
    fun cancelAndATapOutsideCloseTheSheetAndBackIsTheCores() {
        val vm = show("mobile__capture")
        assertTrue(canGoBack(vm))
        tap("editor-cancel")
        assertEquals(listOf(Event.Edit(EditEvent.Cancel)), takeSent())
        compose.onNodeWithTag("capture-scrim").performTouchInput { click(Offset(width / 2f, 10f)) }
        assertEquals(listOf(Event.Edit(EditEvent.Cancel)), takeSent())
        // The sheet itself isn't outside.
        tap("editor-title")
        assertEquals(emptyList<Event>(), takeSent())
    }

    @Test
    fun aTapInsideTheCaptureWindowsSheetIsNotOutside() {
        show("mobile__capture", window = true)
        tap("editor-title")
        assertEquals(0, outside)
        compose.onNodeWithTag("capture-scrim").performTouchInput { click(Offset(width / 2f, 10f)) }
        assertEquals(1, outside)
        assertEquals(emptyList<Event>(), takeSent())
    }

    /** Before the replica is loaded there is no sheet: the plain editor, which still takes the name. */
    @Test
    fun withoutASheetTheEditorTakesTheName() {
        show("dialog__capture")
        assertTrue(!exists("capture-choices") && exists("editor-field"))
    }

    /** What an open keyboard leaves of a small phone (360 × 640 dp): the name and the buttons are whole, the choices scroll. */
    @Test
    @Config(qualifiers = "w360dp-h320dp-xhdpi")
    fun theNameAndAddStayInSightAboveTheKeyboard() {
        val vm = show("capture__another_day", window = true)
        val root = compose.onRoot().fetchSemanticsNode().boundsInRoot
        for (tag in listOf("editor-title", "editor-field", "editor-save", "editor-cancel")) {
            val node = compose.onNodeWithTag(tag).fetchSemanticsNode()
            assertTrue("$tag is whole on the screen", node.boundsInRoot.height >= node.size.height && node.boundsInRoot.top >= 0 && node.boundsInRoot.bottom <= root.bottom)
        }
        tapIn("place:${vm.sheet.places.last().label}")
        assertEquals(listOf(Event.Dialog(DialogEvent.CaptureWhere(vm.sheet.places.last().section))), takeSent())
    }
}
