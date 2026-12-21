package com.idanreed.iwilldo.effects

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Base64
import com.idanreed.iwilldo.BuildConfig
import com.idanreed.iwilldo.core.UiRequest
import com.idanreed.iwilldo.core.UiRequests
import com.idanreed.iwilldo.shared.AuthOperation
import com.idanreed.iwilldo.shared.AuthResult
import com.idanreed.iwilldo.shared.AuthSession
import net.openid.appauth.AppAuthConfiguration
import net.openid.appauth.AuthorizationException
import net.openid.appauth.AuthorizationRequest
import net.openid.appauth.AuthorizationResponse
import net.openid.appauth.AuthorizationService
import net.openid.appauth.AuthorizationServiceConfiguration
import net.openid.appauth.ResponseTypeValues
import org.json.JSONObject

/**
 * The browser leg of `Auth::SignIn` with AppAuth (Idid's flow): discovery
 * from the core's issuer, Authorization Code + PKCE in a browser (Custom
 * Tabs when available) with the core's custom-scheme redirect, then the
 * token exchange. The authorization intent needs an activity, so it goes
 * out as [UiRequest.SignIn]; the activity hands the result back with
 * [onAuthorizationResult].
 */
class AppAuthSignIn(private val context: Context, private val ui: UiRequests) : AuthEffects.BrowserSignIn {
    /**
     * Debug builds only: e2e tests pick the dev-oidc user with a
     * `login_hint` and may name the browser package to use (the test APK's
     * stand-in browser instead of a first-run Chrome).
     */
    data class TestBrowser(val loginHint: String?, val browserPackage: String? = null)

    @Volatile
    var testBrowser: TestBrowser? = null
        set(value) {
            check(BuildConfig.DEBUG) { "the test browser is debug-only" }
            field = value
        }

    private val defaultService by lazy { AuthorizationService(context, AuthConnections.configuration) }
    private var service: AuthorizationService? = null

    private class Pending(
        val op: AuthOperation.SignIn,
        val config: AuthorizationServiceConfiguration,
        val done: (AuthResult) -> Unit,
    )

    private var pending: Pending? = null

    override fun signIn(op: AuthOperation.SignIn, done: (AuthResult) -> Unit) {
        // A newer sign-in supersedes one whose browser never came back.
        pending?.done?.invoke(AuthResult.Cancelled)
        pending = null
        val override = if (BuildConfig.DEBUG) testBrowser else null
        val chosen =
            override?.browserPackage?.let { pkg ->
                AuthorizationService(
                    context,
                    AppAuthConfiguration.Builder()
                        .setConnectionBuilder(AuthConnections.builder)
                        .setSkipIssuerHttpsCheck(AuthConnections.ALLOWS_PLAIN_HTTP)
                        .setBrowserMatcher { it.packageName == pkg }
                        .build(),
                )
            } ?: defaultService
        service = chosen
        AuthorizationServiceConfiguration.fetchFromIssuer(
            Uri.parse(op.issuer),
            { config, ex ->
                if (config == null) {
                    done(AuthResult.Error("Couldn't reach the sign-in server: ${ex?.errorDescription ?: ex?.message}"))
                    return@fetchFromIssuer
                }
                val request =
                    AuthorizationRequest.Builder(config, op.clientId, ResponseTypeValues.CODE, Uri.parse(op.redirectUri))
                        .setScopes(op.scopes)
                        .apply { override?.loginHint?.let { setLoginHint(it) } }
                        .build()
                val intent =
                    try {
                        chosen.getAuthorizationRequestIntent(request)
                    } catch (e: ActivityNotFoundException) {
                        done(AuthResult.Error(AuthEffects.NO_BROWSER))
                        return@fetchFromIssuer
                    }
                pending = Pending(op, config, done)
                ui.send(UiRequest.SignIn(intent))
            },
            AuthConnections.builder,
        )
    }

    /** The activity result of [UiRequest.SignIn]'s intent. */
    fun onAuthorizationResult(resultCode: Int, data: Intent?) {
        val current = pending ?: return
        pending = null
        val response = data?.let { AuthorizationResponse.fromIntent(it) }
        val error = data?.let { AuthorizationException.fromIntent(it) }
        when {
            response != null ->
                (service ?: defaultService).performTokenRequest(response.createTokenExchangeRequest()) { tokens, ex ->
                    current.done(
                        if (tokens?.accessToken != null) {
                            sessionOf(
                                current.op,
                                tokenEndpoint = current.config.tokenEndpoint.toString(),
                                accessToken = tokens.accessToken!!,
                                refreshToken = tokens.refreshToken,
                                expiresAt = tokens.accessTokenExpirationTime,
                                idToken = tokens.idToken,
                                now = System.currentTimeMillis(),
                            )
                        } else {
                            AuthResult.Error("Sign-in failed: ${ex?.errorDescription ?: ex?.error ?: ex?.message}")
                        }
                    )
                }
            error == null || resultCode == Activity.RESULT_CANCELED && error.isCancel() -> current.done(AuthResult.Cancelled)
            else -> current.done(AuthResult.Error(error.errorDescription ?: error.error ?: error.message ?: "Sign-in failed"))
        }
    }

    /** The activity couldn't launch the sign-in intent. */
    fun onAuthorizationUnavailable() {
        pending?.done?.invoke(AuthResult.Error(AuthEffects.NO_BROWSER))
        pending = null
    }

    private fun AuthorizationException.isCancel() =
        type == AuthorizationException.TYPE_GENERAL_ERROR &&
            code == AuthorizationException.GeneralErrors.USER_CANCELED_AUTH_FLOW.code

    companion object {
        /** Access tokens without an expiry are treated as Authentik's 5 minutes. */
        private const val DEFAULT_TTL_MS = 300_000L

        /**
         * The session the core keeps (docs/core.md, "Auth"): the tokens, and
         * `sub`, `preferred_username` and `email` from the ID token (AppAuth
         * has validated it). No refresh token (no `offline_access`) is an
         * error: the session would end in five minutes.
         */
        fun sessionOf(
            op: AuthOperation.SignIn,
            tokenEndpoint: String,
            accessToken: String,
            refreshToken: String?,
            expiresAt: Long?,
            idToken: String?,
            now: Long,
        ): AuthResult {
            if (refreshToken.isNullOrEmpty()) return AuthResult.Error("The sign-in server sent no refresh token")
            val claims = idToken?.let(::claims) ?: JSONObject()
            val subject = claims.optString("sub", "")
            return AuthResult.Session(
                AuthSession(
                    issuer = op.issuer,
                    clientId = op.clientId,
                    tokenEndpoint = tokenEndpoint,
                    accessToken = accessToken,
                    refreshToken = refreshToken,
                    expiresAt = expiresAt ?: (now + DEFAULT_TTL_MS),
                    subject = subject,
                    username = claims.optString("preferred_username", subject),
                    email = claims.optString("email", ""),
                )
            )
        }

        /** The JWT's payload. */
        fun claims(jwt: String): JSONObject? =
            runCatching {
                val payload = jwt.split('.')[1]
                JSONObject(String(Base64.decode(payload, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)))
            }.getOrNull()
    }
}
