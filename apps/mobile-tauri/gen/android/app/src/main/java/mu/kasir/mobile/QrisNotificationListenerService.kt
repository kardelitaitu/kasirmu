package mu.kasir.mobile

import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log

/**
 * Android NotificationListenerService that intercepts push notifications
 * from Indonesian banks and merchant apps to auto-settle QRIS transactions
 * without third-party MDR processing fees.
 */
class QrisNotificationListenerService : NotificationListenerService() {
    companion object {
        private const val TAG = "QrisNotifListener"
        var isConnected: Boolean = false
            private set
    }

    override fun onListenerConnected() {
        super.onListenerConnected()
        isConnected = true
        Log.i(TAG, "QrisNotificationListenerService connected")
    }

    override fun onListenerDisconnected() {
        super.onListenerDisconnected()
        isConnected = false
        Log.i(TAG, "QrisNotificationListenerService disconnected")
    }

    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        super.onNotificationPosted(sbn)
        if (sbn == null) return

        try {
            val packageName = sbn.packageName ?: return
            val notification = sbn.notification ?: return

            // A group summary aggregates several payments into one
            // notification; its amount is a total (or a repeat of a
            // child), never evidence that one specific sale was paid.
            // The child notifications still arrive individually.
            if (QrisNotificationContent.isGroupSummary(notification.flags)) return

            val extras = notification.extras ?: return
            val title = extras.getCharSequence("android.title")?.toString()
            val text = extras.getCharSequence("android.text")?.toString()
            val bigText = extras.getCharSequence("android.bigText")?.toString()
            val content = QrisNotificationContent.assemble(title, text, bigText)

            val event = QrisNotificationParser.parse(
                packageName = packageName,
                title = title,
                content = content,
                postTime = sbn.postTime
            ) ?: return

            Log.i(TAG, "Parsed QRIS payment: provider=${event.provider}, amount=${event.amountMinor}")
            QrisNotificationBus.post(event)
        } catch (e: Exception) {
            // Notification extras can carry app-specific Parcelables
            // that throw on access in this process, and one bank's
            // malformed text must not kill the listener for every
            // later settlement. Drop this notification only; manual
            // cashier confirmation stays available.
            Log.w(TAG, "Dropping unreadable notification: ${e.message}")
        }
    }
}

/**
 * Pure notification-content decisions, split out so the refusal paths
 * are unit-testable without the Android runtime.
 */
internal object QrisNotificationContent {
    // android.app.Notification.FLAG_GROUP_SUMMARY, duplicated as a
    // literal (stable platform ABI since API 20) so the decision can
    // be tested on the JVM without android.jar stubs.
    const val FLAG_GROUP_SUMMARY = 0x00000200

    fun isGroupSummary(flags: Int): Boolean = flags and FLAG_GROUP_SUMMARY != 0

    /**
     * Whether [packageName]'s notification listener is enabled, from
     * the `enabled_notification_listeners` secure setting: a
     * colon-separated list of flattened components
     * (`package/class`, class relative or fully qualified).
     *
     * Exact package and class match only. A substring check over
     * the raw setting reports the listener enabled when only a
     * lookalike package (`mu.kasir.mobile.evil`) or another app
     * whose class name carries our package string is enabled, and
     * the UI then arms QRIS auto-confirm that can never fire. The
     * class must be this listener too (relative or fully
     * qualified): an entry under our package naming any other
     * class -- a stale component left in the setting by a class
     * rename across an update, say -- is not this service being
     * enabled, and reading it as enabled arms the same dead
     * auto-confirm. Malformed entries (no class part) never count.
     */
    fun isListenerEnabled(enabledListeners: String?, packageName: String): Boolean {
        if (enabledListeners.isNullOrBlank() || packageName.isBlank()) return false
        return enabledListeners.split(':').any { entry ->
            val slash = entry.indexOf('/')
            if (slash <= 0 || slash >= entry.length - 1) return@any false
            if (entry.substring(0, slash) != packageName) return@any false
            val className = entry.substring(slash + 1)
            className == ".QrisNotificationListenerService" ||
                className == packageName + ".QrisNotificationListenerService"
        }
    }

    fun assemble(title: String?, text: String?, bigText: String?): String {
        val body = when {
            !bigText.isNullOrBlank() -> bigText
            !text.isNullOrBlank() -> text
            else -> null
        }
        // Never interpolate a nullable title: building the content as
        // title + " " + body with no title prepends the literal
        // "null" to the payment text, polluting the rawText identity
        // that dedupe and auto-confirm fingerprints are built from.
        return listOfNotNull(title?.takeIf { it.isNotBlank() }, body)
            .joinToString(" ")
    }
}
