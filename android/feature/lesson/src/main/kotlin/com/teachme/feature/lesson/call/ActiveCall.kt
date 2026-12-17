package com.teachme.feature.lesson.call

/**
 * The call that is running in this process, as the foreground service and its notification see it
 * (`lesson-call.md` section 14). The service lives outside the lesson screen and the activity, so the way to end the call
 * is registered here by whoever owns the session ([com.teachme.feature.lesson.LessonCallController]).
 */
object ActiveCall {
    /** A registration: only the latest one can unregister, so a late cleanup cannot drop a newer call. */
    class Registration internal constructor(
        internal val onEnd: () -> Unit,
    )

    private val lock = Any()
    private var current: Registration? = null

    /** Makes [onEnd] the way to end the call; replaces any earlier registration. */
    fun register(onEnd: () -> Unit): Registration =
        Registration(onEnd).also { registration -> synchronized(lock) { current = registration } }

    /** Drops [registration] when it is still the current one. */
    fun unregister(registration: Registration) {
        synchronized(lock) { if (current === registration) current = null }
    }

    /** True while a call is registered. */
    val isActive: Boolean get() = synchronized(lock) { current != null }

    /**
     * «Termina chiamata» of the notification: ends the call exactly like the bar's «Termina».
     * Returns false when there is no call (the process was restarted, or the call is already over).
     */
    fun requestEnd(): Boolean {
        val registration = synchronized(lock) { current } ?: return false
        registration.onEnd()
        return true
    }
}

/** What the foreground service has to do when the call goes to a phase. */
internal enum class ForegroundAction { Start, Stop, None }

/** The service runs from the first moment of the call until it ends (`lesson-call.md` section 14). */
internal fun callNeedsForeground(phase: CallPhase): Boolean =
    phase == CallPhase.Connecting || phase == CallPhase.Active || phase == CallPhase.Paused

/** Start when the call needs the service and it is not up; stop when it is up and the call no longer needs it. */
internal fun foregroundAction(
    running: Boolean,
    phase: CallPhase,
): ForegroundAction =
    when {
        callNeedsForeground(phase) && !running -> ForegroundAction.Start
        !callNeedsForeground(phase) && running -> ForegroundAction.Stop
        else -> ForegroundAction.None
    }

/**
 * What the lesson tells the system about the call being on: the foreground service and its notification.
 * The controller reports the phase; the implementation decides what to start or stop.
 */
interface CallPresence {
    /**
     * The call of [owner] (the lesson's controller) went to [phase]. Only the owner of the current registration can
     * update or stop it; a newer call takes over from an older one. [title] is the lesson title for the notification, when known; [onEnd] ends the call. */
    fun onPhase(
        owner: Any,
        phase: CallPhase,
        title: String?,
        onEnd: () -> Unit,
    )

    /** The lesson of [owner] is gone: its service and registration must not outlive it (another call's are left). */
    fun release(owner: Any)
}

/** No notification: tests and previews. */
object NoCallPresence : CallPresence {
    override fun onPhase(
        owner: Any,
        phase: CallPhase,
        title: String?,
        onEnd: () -> Unit,
    ) = Unit

    override fun release(owner: Any) = Unit
}
