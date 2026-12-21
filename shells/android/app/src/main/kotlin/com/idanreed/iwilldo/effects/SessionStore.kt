package com.idanreed.iwilldo.effects

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import com.idanreed.iwilldo.shared.AuthSession
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The OIDC session (access and refresh tokens) at rest (Idid's store): the
 * bincode [AuthSession] encrypted with an AES-GCM key that never leaves the
 * Android Keystore, in private shared preferences. Writes are synchronous
 * (`commit`), so a rotated refresh token is durable before the core uses the
 * new access token.
 */
class SessionStore(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    @Synchronized
    fun load(): AuthSession? {
        val iv = prefs.getString(KEY_IV, null) ?: return null
        val data = prefs.getString(KEY_DATA, null) ?: return null
        return try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, decode(iv)))
            AuthSession.bincodeDeserialize(cipher.doFinal(decode(data)))
        } catch (e: Exception) {
            // A key lost with a restore, or a corrupt entry: signed out.
            clear()
            null
        }
    }

    @Synchronized
    fun save(session: AuthSession) {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val data = cipher.doFinal(session.bincodeSerialize())
        check(prefs.edit().putString(KEY_IV, encode(cipher.iv)).putString(KEY_DATA, encode(data)).commit()) {
            "could not store the session"
        }
    }

    @Synchronized
    fun clear() {
        prefs.edit().clear().commit()
    }

    private fun key(): SecretKey {
        val keyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keyStore.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun encode(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)

    private fun decode(text: String) = Base64.decode(text, Base64.NO_WRAP)

    private companion object {
        const val PREFS = "auth_session"
        const val KEY_IV = "iv"
        const val KEY_DATA = "data"
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "iwilldo-auth-session"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
    }
}
