package com.vault.vault

import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.IBinder
import android.util.Log

/**
 * FOSS flavor (F-Droid): без Google Play Services и Firebase.
 * Тот же контракт companion-методов, что у FCM-реализации, но пуши идут
 * через ntfy/UnifiedPush/классический IMAP; eco-FCM выключен.
 */
class VaultFirebaseMessagingService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        stopSelf()
        return START_NOT_STICKY
    }

    companion object {
        private const val TAG = "VaultPush"
        const val MSG_NOTIF_ID = 91180

        @JvmStatic
        fun fetchAndRegister(context: Context) {
            Log.i(TAG, "FOSS build: FCM disabled, using ntfy/mail delivery")
        }

        @JvmStatic
        fun saveRegToken(context: Context, token: String) { /* FOSS: no FCM */ }

        @JvmStatic
        fun regToken(context: Context): String? = null

        @JvmStatic
        fun setRelayCredentials(context: Context, relayUrl: String?, readToken: String?, fp: String?) {
            /* FOSS: FCM registration not used */
        }

        @JvmStatic
        @JvmOverloads
        fun registerDevice(context: Context, force: Boolean = false) { /* FOSS */ }

        @JvmStatic
        fun pushReady(context: Context): Boolean = false

        @JvmStatic
        fun pushNotReadyReason(context: Context): String = "FCM disabled in FOSS build"
    }
}
