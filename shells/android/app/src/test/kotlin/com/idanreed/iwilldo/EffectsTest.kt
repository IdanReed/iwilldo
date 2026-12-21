package com.idanreed.iwilldo

import com.idanreed.iwilldo.effects.AuthEffects
import com.idanreed.iwilldo.effects.ServerEvents
import com.idanreed.iwilldo.effects.TimeEffects
import com.idanreed.iwilldo.shared.AuthOperation
import com.idanreed.iwilldo.shared.AuthResult
import com.idanreed.iwilldo.shared.AuthSession
import com.idanreed.iwilldo.shared.TimeOperation
import com.idanreed.iwilldo.shared.TimeResult
import java.util.TimeZone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The shell's effect handlers that need no device: Time, Auth, the live-update parser. */
class EffectsTest {
    @Test
    fun nowAnswersTheClockAndTheZonesOffsetAtThatInstant() {
        // 2026-07-01 12:00 UTC: Berlin is on summer time (+2 h).
        val summer = 1_782_907_200_000L
        val berlin = TimeEffects(clock = { summer }, zone = { TimeZone.getTimeZone("Europe/Berlin") })
        assertEquals(TimeResult.Now(summer, 7_200_000L), berlin.now())
        // 2026-12-21 12:00 UTC: +1 h.
        val winter = 1_797_854_400_000L
        val again = TimeEffects(clock = { winter }, zone = { TimeZone.getTimeZone("Europe/Berlin") })
        assertEquals(TimeResult.Now(winter, 3_600_000L), again.now())

        var answer: TimeResult? = null
        berlin.handle(TimeOperation.Now) { answer = TimeResult.bincodeDeserialize(it) }
        assertEquals(TimeResult.Now(summer, 7_200_000L), answer)
    }

    private class FakeSessions : AuthEffects.SessionLike {
        var stored: AuthSession? = null

        override fun load() = stored

        override fun save(session: AuthSession) {
            stored = session
        }

        override fun clear() {
            stored = null
        }
    }

    private val session =
        AuthSession(
            issuer = "https://auth.example/application/o/iwilldo/",
            clientId = "iwilldo",
            tokenEndpoint = "https://auth.example/application/o/token/",
            accessToken = "access",
            refreshToken = "refresh",
            expiresAt = 1_800_000_000_000L,
            subject = "sub",
            username = "idan",
            email = "idan@example.com",
        )

    private fun AuthEffects.answer(op: AuthOperation): AuthResult {
        var result: AuthResult? = null
        handle(op) { result = AuthResult.bincodeDeserialize(it) }
        return result!!
    }

    @Test
    fun authKeepsTheSessionTheCoreHandsIt() {
        val sessions = FakeSessions()
        val auth = AuthEffects(sessions, browser = null)
        assertEquals(AuthResult.None, auth.answer(AuthOperation.Load))
        assertEquals(AuthResult.Done, auth.answer(AuthOperation.Store(session)))
        assertEquals(session, sessions.stored)
        assertEquals(AuthResult.Session(session), auth.answer(AuthOperation.Load))
        assertEquals(AuthResult.Done, auth.answer(AuthOperation.SignOut))
        assertNull(sessions.stored)
        assertEquals(AuthResult.None, auth.answer(AuthOperation.Load))
    }

    private val signIn = AuthOperation.SignIn("https://auth.example/", "iwilldo", "com.idanreed.iwilldo:/oauth2redirect", listOf("openid"))

    /** The browser leg answers the core; a session it brings is stored before the answer. */
    @Test
    fun signInRunsTheBrowserFlowAndStoresTheSession() {
        val sessions = FakeSessions()
        var asked: AuthOperation.SignIn? = null
        val auth =
            AuthEffects(sessions) { op, done ->
                asked = op
                done(AuthResult.Session(session))
            }
        assertEquals(AuthResult.Session(session), auth.answer(signIn))
        assertEquals(signIn, asked)
        assertEquals(session, sessions.stored)
    }

    @Test
    fun aCancelledOrFailedSignInStoresNothing() {
        val sessions = FakeSessions()
        assertEquals(AuthResult.Cancelled, AuthEffects(sessions) { _, done -> done(AuthResult.Cancelled) }.answer(signIn))
        assertEquals(AuthResult.Error("no"), AuthEffects(sessions) { _, done -> done(AuthResult.Error("no")) }.answer(signIn))
        assertNull(sessions.stored)
    }

    @Test
    fun withoutABrowserSignInIsAnErrorTheCoreShows() {
        assertEquals(AuthResult.Error(AuthEffects.NO_BROWSER), AuthEffects(FakeSessions(), browser = null).answer(signIn))
    }

    @Test
    fun liveUpdateLinesBecomeHints() {
        val space = "01900000-0000-7000-8000-000000070001"
        assertEquals(
            ServerEvents.Hint(space, 42uL),
            ServerEvents.parseHint("data: {\"space\":\"$space\",\"seq\":42}"),
        )
        assertEquals(
            ServerEvents.Hint(space, 7uL),
            ServerEvents.parseHint("data:{\"seq\": 7, \"space\": \"$space\"}"),
        )
        for (other in listOf("", ": keep-alive", "event: hint", "id: 3", "data: {}", "data: {\"space\":\"x\"}")) {
            assertNull(other, ServerEvents.parseHint(other))
        }
    }
}
