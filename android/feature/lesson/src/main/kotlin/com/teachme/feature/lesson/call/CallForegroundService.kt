package com.teachme.feature.lesson.call

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.teachme.feature.lesson.R
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Foreground service of type microphone that keeps the voice call alive with the app in the background or the screen off
 * (`lesson-call.md` section 14). It owns only the ongoing notification: the call itself lives in the lesson, and the
 * «Termina chiamata» action goes through [ActiveCall].
 */
class CallForegroundService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int,
    ): Int {
        if (intent?.action == ACTION_END) {
            // Nothing registered (the process was restarted): there is no call to end and nothing to keep up.
            if (!ActiveCall.requestEnd()) stopSelf()
            return START_NOT_STICKY
        }
        val notification = buildNotification(this, intent?.getStringExtra(EXTRA_TITLE))
        try {
            // Always first: after startForegroundService the system requires this call within seconds, even when the
            // call is already over (Connecting -> Error fast), or the process can be killed.
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, foregroundType())
        } catch (_: IllegalStateException) {
            // ForegroundServiceStartNotAllowedException is one: the call goes on without the notification.
            stopSelf()
            return START_NOT_STICKY
        } catch (_: SecurityException) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (!ActiveCall.isActive) {
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
        return START_NOT_STICKY
    }

    // The microphone type exists from API 30; on 29 the type declared in the manifest is enough.
    private fun foregroundType(): Int =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0

    companion object {
        const val ACTION_END = "com.teachme.feature.lesson.action.END_CALL"
        const val EXTRA_TITLE = "title"
        const val CHANNEL_ID = "call"
        const val NOTIFICATION_ID = 7002

        private fun ensureChannel(context: Context) {
            val channel =
                NotificationChannel(
                    CHANNEL_ID,
                    context.getString(R.string.call_notification_channel_name),
                    NotificationManager.IMPORTANCE_LOW,
                ).apply {
                    description = context.getString(R.string.call_notification_channel_description)
                    setShowBadge(false)
                }
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }

        internal fun buildNotification(
            context: Context,
            title: String?,
        ): Notification {
            ensureChannel(context)
            val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
            val end =
                PendingIntent.getService(
                    context,
                    0,
                    Intent(context, CallForegroundService::class.java).setAction(ACTION_END),
                    flags,
                )
            // The launcher intent of the package: the app (single top) comes forward with the lesson as it is.
            val open =
                context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
                    it.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                    PendingIntent.getActivity(context, 0, it, flags)
                }
            return NotificationCompat
                .Builder(context, CHANNEL_ID)
                .setSmallIcon(R.drawable.ic_notification_call)
                .setContentTitle(context.getString(R.string.call_notification_title))
                .setContentText(title?.takeIf { it.isNotBlank() } ?: context.getString(R.string.call_notification_text))
                .setCategory(NotificationCompat.CATEGORY_CALL)
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setOngoing(true)
                .setSilent(true)
                .setOnlyAlertOnce(true)
                .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
                .setContentIntent(open)
                .addAction(0, context.getString(R.string.call_notification_end), end)
                .build()
        }
    }
}

/** What [CallPresenceCoordinator] needs from the system: start and stop the service. Never throws. */
internal interface CallServiceControl {
    fun start(title: String?)

    fun stop()
}

/**
 * The ownership rules of the presence, apart from Android so they can be tested. Each lesson controller passes itself as
 * the `owner`: only the owner of the current registration can update or drop it, and a newer call replaces an older one
 * (so a late cleanup of an old lesson never touches the newest call, and the notification's «Termina» ends the newest).
 */
internal class CallPresenceCoordinator(
    private val service: CallServiceControl,
) {
    private var owner: Any? = null
    private var registration: ActiveCall.Registration? = null
    private var running = false

    @Synchronized
    fun onPhase(
        owner: Any,
        phase: CallPhase,
        title: String?,
        onEnd: () -> Unit,
    ) {
        if (callNeedsForeground(phase)) {
            val takeOver = this.owner !== owner
            if (takeOver) {
                // The newest call wins; the service of the older one (if up) is reused and re-titled.
                registration = ActiveCall.register(onEnd)
                this.owner = owner
            }
            if (takeOver || !running) {
                running = true
                service.start(title)
            }
        } else if (this.owner === owner) {
            stop()
        }
    }

    @Synchronized
    fun release(owner: Any) {
        if (this.owner === owner) stop()
    }

    private fun stop() {
        registration?.let(ActiveCall::unregister)
        registration = null
        owner = null
        if (!running) return
        running = false
        service.stop()
    }
}

/**
 * Starts and stops [CallForegroundService] for the lesson's call. Always started from the foreground (the learner's tap),
 * and never throws: when Android refuses, the call goes on without the notification.
 */
@Singleton
class AndroidCallPresence
    @Inject
    constructor(
        @ApplicationContext private val context: Context,
    ) : CallPresence {
        private val coordinator =
            CallPresenceCoordinator(
                object : CallServiceControl {
                    override fun start(title: String?) {
                        try {
                            ContextCompat.startForegroundService(
                                context,
                                Intent(context, CallForegroundService::class.java)
                                    .putExtra(CallForegroundService.EXTRA_TITLE, title),
                            )
                        } catch (_: IllegalStateException) {
                            // Started from the background (ForegroundServiceStartNotAllowedException): no notification.
                        } catch (_: SecurityException) {
                            // Missing permission for the microphone type: no notification.
                        }
                    }

                    override fun stop() {
                        try {
                            context.stopService(Intent(context, CallForegroundService::class.java))
                        } catch (_: IllegalStateException) {
                            // The app cannot touch the service now: nothing to stop.
                        }
                    }
                },
            )

        override fun onPhase(
            owner: Any,
            phase: CallPhase,
            title: String?,
            onEnd: () -> Unit,
        ) = coordinator.onPhase(owner, phase, title, onEnd)

        override fun release(owner: Any) = coordinator.release(owner)
    }
