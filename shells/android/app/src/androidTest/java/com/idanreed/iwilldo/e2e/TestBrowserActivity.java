package com.idanreed.iwilldo.e2e;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.util.Log;
import java.net.HttpURLConnection;
import java.net.URL;

/**
 * A minimal browser for the sign-in e2e (docs/android.md, "The sign-in e2e"): it loads the
 * authorize URL without following redirects and hands
 * the {@code Location} ({@code com.idanreed.iwilldo:/oauth2redirect?code=…})
 * to whoever handles it, which is AppAuth's redirect receiver in the app.
 * dev-oidc answers a {@code login_hint} request with that redirect at once,
 * so no page is shown.
 *
 * <p>Java on purpose: it runs in the test package's own process, where the
 * Kotlin standard library (deduplicated against the app APK) is missing.
 */
public final class TestBrowserActivity extends Activity {
    private static final String TAG = "TestBrowser";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        final Uri data = getIntent().getData();
        if (data == null) {
            finish();
            return;
        }
        final String url = data.toString();
        new Thread(() -> {
            String location = null;
            HttpURLConnection connection = null;
            try {
                connection = (HttpURLConnection) new URL(url).openConnection();
                connection.setInstanceFollowRedirects(false);
                connection.getResponseCode();
                location = connection.getHeaderField("Location");
            } catch (Exception e) {
                Log.e(TAG, "GET " + url + " failed", e);
            } finally {
                if (connection != null) connection.disconnect();
            }
            final String redirect = location;
            runOnUiThread(() -> {
                if (redirect != null) {
                    startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(redirect))
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                } else {
                    Log.e(TAG, "no redirect from " + url);
                }
                finish();
            });
        }).start();
    }
}
