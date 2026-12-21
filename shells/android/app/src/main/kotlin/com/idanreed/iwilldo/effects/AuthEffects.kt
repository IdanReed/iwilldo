package com.idanreed.iwilldo.effects

import com.idanreed.iwilldo.shared.AuthOperation
import com.idanreed.iwilldo.shared.AuthResult

/**
 * The core's `Auth` effect: the session in Keystore-backed storage. Token
 * refresh is the core's (it POSTs to the token endpoint itself and sends
 * `Store`). The browser sign-in (AppAuth, Authorization Code + PKCE with the
 * `com.idanreed.iwilldo:/oauth2redirect` redirect) arrives with the full
 * Android shell (M3 C3); until then `SignIn` answers an error the core shows.
 */
class AuthEffects(private val store: SessionLike) {
    /** What the handler needs of [SessionStore] (a fake in JVM tests). */
    interface SessionLike {
        fun load(): com.idanreed.iwilldo.shared.AuthSession?

        fun save(session: com.idanreed.iwilldo.shared.AuthSession)

        fun clear()
    }

    fun handle(op: AuthOperation, resolve: (ByteArray) -> Unit) {
        val result =
            when (op) {
                is AuthOperation.Load -> store.load()?.let { AuthResult.Session(it) } ?: AuthResult.None
                is AuthOperation.Store -> {
                    store.save(op.session)
                    AuthResult.Done
                }
                is AuthOperation.SignOut -> {
                    store.clear()
                    AuthResult.Done
                }
                is AuthOperation.SignIn -> AuthResult.Error(SIGN_IN_NOT_YET)
            }
        resolve(result.bincodeSerialize())
    }

    companion object {
        const val SIGN_IN_NOT_YET = "this build can't sign in yet (the browser sign-in comes with M3)"

        fun of(store: SessionStore) =
            AuthEffects(
                object : SessionLike {
                    override fun load() = store.load()

                    override fun save(session: com.idanreed.iwilldo.shared.AuthSession) = store.save(session)

                    override fun clear() = store.clear()
                }
            )
    }
}
