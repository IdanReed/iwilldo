package com.idanreed.iwilldo.effects

import com.idanreed.iwilldo.shared.AuthOperation
import com.idanreed.iwilldo.shared.AuthResult
import com.idanreed.iwilldo.shared.AuthSession

/**
 * The core's `Auth` effect (docs/core.md, "Auth"): the session in
 * Keystore-backed storage, and the browser sign-in ([BrowserSignIn]: AppAuth,
 * Authorization Code + PKCE with the `com.idanreed.iwilldo:/oauth2redirect`
 * redirect). Token refresh is the core's (it POSTs to the token endpoint
 * itself and sends `Store`).
 */
class AuthEffects(private val store: SessionLike, private val browser: BrowserSignIn?) {
    /** What the handler needs of [SessionStore] (a fake in JVM tests). */
    interface SessionLike {
        fun load(): AuthSession?

        fun save(session: AuthSession)

        fun clear()
    }

    /** Runs the browser leg of a sign-in and answers with a session, `Cancelled` or `Error`. */
    fun interface BrowserSignIn {
        fun signIn(op: AuthOperation.SignIn, done: (AuthResult) -> Unit)
    }

    fun handle(op: AuthOperation, resolve: (ByteArray) -> Unit) {
        when (op) {
            is AuthOperation.Load ->
                resolve((store.load()?.let { AuthResult.Session(it) } ?: AuthResult.None).bincodeSerialize())
            is AuthOperation.Store -> {
                store.save(op.session)
                resolve(AuthResult.Done.bincodeSerialize())
            }
            is AuthOperation.SignOut -> {
                store.clear()
                resolve(AuthResult.Done.bincodeSerialize())
            }
            is AuthOperation.SignIn -> {
                val flow = browser
                if (flow == null) {
                    resolve(AuthResult.Error(NO_BROWSER).bincodeSerialize())
                    return
                }
                flow.signIn(op) { result ->
                    // The core expects the session stored once SignIn answers.
                    if (result is AuthResult.Session) store.save(result.session)
                    resolve(result.bincodeSerialize())
                }
            }
        }
    }

    companion object {
        const val NO_BROWSER = "this device can't open a browser to sign in"

        fun of(store: SessionStore, browser: BrowserSignIn?) =
            AuthEffects(
                object : SessionLike {
                    override fun load() = store.load()

                    override fun save(session: AuthSession) = store.save(session)

                    override fun clear() = store.clear()
                },
                browser,
            )
    }
}
