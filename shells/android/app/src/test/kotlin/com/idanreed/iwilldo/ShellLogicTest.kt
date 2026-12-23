package com.idanreed.iwilldo

import androidx.compose.ui.text.font.FontWeight
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.capture.ShareActivity
import com.idanreed.iwilldo.effects.AppAuthSignIn
import com.idanreed.iwilldo.screenshots.TestApp
import com.idanreed.iwilldo.shared.AuthOperation
import com.idanreed.iwilldo.shared.AuthResult
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.MdBlock
import com.idanreed.iwilldo.ui.inlineMarkdown
import com.idanreed.iwilldo.ui.markdownBlocks
import com.idanreed.iwilldo.ui.presetColor
import com.idanreed.iwilldo.widget.widgetRows
import java.util.Base64
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Every fixture decodes into the generated types and survives a bincode round trip. */
class FixtureDecodeTest {
    @Test
    fun everyFixtureDecodesAndRoundTrips() {
        val names = FixtureJson.names()
        assertTrue("fixtures found", names.size >= 56)
        for (name in names) {
            val vm = FixtureJson.load<ViewModel>(name)
            assertEquals(name, vm, ViewModel.bincodeDeserialize(vm.bincodeSerialize()))
        }
    }
}

/** The shell's own small pieces: Markdown display, colours, share text. */
class ShellPiecesTest {
    /** The date sheet's dates read as the core's do elsewhere ("Wed 16 Dec"), not ISO (T5 D12). */
    /** The Today widget fills its height with rows before "+N more" (T5 D16: a 3×2 widget wasted a row). */
    @Test
    fun theWidgetCountsItsRowsFromItsHeight() {
        // 3×2 (180 dp) with an overdue line: three rows and "+1 more", not two and "+2 more".
        assertEquals(3 to true, widgetRows(180f, overdue = true, rows = 4))
        assertEquals(3 to false, widgetRows(180f, overdue = true, rows = 3))
        assertEquals(3 to true, widgetRows(180f, overdue = false, rows = 10))
        // 4×3 (280 dp): all four.
        assertEquals(4 to false, widgetRows(280f, overdue = true, rows = 4))
        // 2×1 (100 dp): one row; no room for the "more" line as well.
        assertEquals(1 to false, widgetRows(100f, overdue = true, rows = 4))
        assertEquals(0 to false, widgetRows(100f, overdue = true, rows = 0))
    }

    @Test
    fun isoDatesReadAsShortDates() {
        // The core's words for each quick date: no shell formats one.
        val quick = (FixtureJson.load<ViewModel>("dialog__date").dialog as DialogVm.Date).quick
        assertEquals("Wed 16 Dec", quick.first { it.date == "2026-12-16" }.detail)
        assertEquals("Mon 21 Dec", quick.first { it.date == "2026-12-21" }.detail)
    }

    @Test
    fun inlineMarkdownStylesAndHidesTheMarkers() {
        val text = inlineMarkdown("Call **Noa** about *the* `sink` [ticket](https://x) ~~now~~")
        assertEquals("Call Noa about the sink ticket now", text.text)
        val bold = text.spanStyles.single { it.item.fontWeight == FontWeight.Bold }
        assertEquals("Noa", text.text.substring(bold.start, bold.end))
        // No emphasis around spaces, and unclosed markers stay as typed.
        assertEquals("2 * 3 * 4", inlineMarkdown("2 * 3 * 4").text)
        assertEquals("a **b", inlineMarkdown("a **b").text)
    }

    @Test
    fun descriptionsSplitIntoBlocks() {
        val blocks = markdownBlocks("# Plan\nfirst line\nsecond line\n\n- milk\n* eggs\n1. one\n> quoted")
        assertEquals(
            listOf(
                MdBlock.Heading(1, "Plan"),
                MdBlock.Paragraph("first line second line"),
                MdBlock.Item("•", "milk"),
                MdBlock.Item("•", "eggs"),
                MdBlock.Item("1.", "one"),
                MdBlock.Quote("quoted"),
            ),
            blocks,
        )
    }

    @Test
    fun theCoresColoursArePresetsOrHex() {
        assertNotNull(presetColor("blue", dark = false))
        assertNotNull(presetColor("#3366ff", dark = true))
        assertNull(presetColor("", dark = false))
        assertNull(presetColor("mauve", dark = false))
    }

    @Test
    fun sharedTextBecomesOneCaptureLine() {
        assertEquals("Read this https://example.com/a", ShareActivity.joinShared("Read this", "https://example.com/a"))
        assertEquals("milk eggs", ShareActivity.joinShared("", "milk\n\n eggs "))
        assertEquals("same", ShareActivity.joinShared("same", "same"))
        assertNull(ShareActivity.joinShared("", ""))
    }
}

/** The session the AppAuth sign-in hands the core (org.json needs Robolectric). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = TestApp::class)
class SignInSessionTest {
    private val op = AuthOperation.SignIn("http://127.0.0.1:10313/application/o/iwilldo/", "iwilldo", "com.idanreed.iwilldo:/oauth2redirect", listOf("openid"))

    private fun jwt(payload: String): String {
        val enc = Base64.getUrlEncoder().withoutPadding()
        return "${enc.encodeToString("{}".toByteArray())}.${enc.encodeToString(payload.toByteArray())}.sig"
    }

    @Test
    fun theSessionCarriesTheTokensAndTheIdTokensClaims() {
        val result =
            AppAuthSignIn.sessionOf(
                op,
                tokenEndpoint = "http://127.0.0.1:10313/application/o/token/",
                accessToken = "access",
                refreshToken = "refresh",
                expiresAt = 1_000L,
                idToken = jwt("""{"sub":"s-1","preferred_username":"alice","email":"alice@example.com"}"""),
                now = 0L,
            ) as AuthResult.Session
        val s = result.session
        assertEquals(op.issuer, s.issuer)
        assertEquals("iwilldo", s.clientId)
        assertEquals("http://127.0.0.1:10313/application/o/token/", s.tokenEndpoint)
        assertEquals("access" to "refresh", s.accessToken to s.refreshToken)
        assertEquals(1_000L, s.expiresAt)
        assertEquals(Triple("s-1", "alice", "alice@example.com"), Triple(s.subject, s.username, s.email))
    }

    @Test
    fun noRefreshTokenIsAnErrorAndNoExpiryMeansFiveMinutes() {
        assertTrue(AppAuthSignIn.sessionOf(op, "t", "a", null, null, null, 0L) is AuthResult.Error)
        val s = (AppAuthSignIn.sessionOf(op, "t", "a", "r", null, jwt("""{"sub":"x"}"""), 10L) as AuthResult.Session).session
        assertEquals(300_010L, s.expiresAt)
        assertEquals("x", s.username)
    }
}
