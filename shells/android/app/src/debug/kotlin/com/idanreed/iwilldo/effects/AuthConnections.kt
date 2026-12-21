package com.idanreed.iwilldo.effects

import android.net.Uri
import java.net.HttpURLConnection
import java.net.URL
import net.openid.appauth.AppAuthConfiguration
import net.openid.appauth.connectivity.ConnectionBuilder

/**
 * Debug builds talk to dev-oidc over plain HTTP (docs/server.md, dev-oidc):
 * AppAuth's default builder rejects non-https URLs and its ID token check
 * rejects a non-https issuer. Release builds keep both checks.
 */
object AuthConnections {
    const val ALLOWS_PLAIN_HTTP = true

    val builder: ConnectionBuilder =
        ConnectionBuilder { uri: Uri ->
            (URL(uri.toString()).openConnection() as HttpURLConnection).apply {
                connectTimeout = 15_000
                readTimeout = 10_000
                instanceFollowRedirects = false
            }
        }

    val configuration: AppAuthConfiguration =
        AppAuthConfiguration.Builder()
            .setConnectionBuilder(builder)
            .setSkipIssuerHttpsCheck(true)
            .build()
}
