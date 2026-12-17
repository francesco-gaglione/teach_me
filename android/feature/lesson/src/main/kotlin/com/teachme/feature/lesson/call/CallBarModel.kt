package com.teachme.feature.lesson.call

import androidx.compose.runtime.Immutable

/** Stable test tags of the call bar (Compose tests of the next stage, and the lesson screen). */
object CallBarTags {
    const val BAR = "call_bar"
    const val STATUS = "call_bar_status"
    const val TIME = "call_bar_time"
    const val MUTE = "call_bar_mute"
    const val END = "call_bar_end"
    const val RETRY = "call_bar_retry"
    const val RECALL = "call_bar_recall"
    const val CLOSE = "call_bar_close"
    const val ENDED_TITLE = "call_bar_ended_title"
}

/** The limit shown until the start answer carries the real one (`calls.md` section 2). */
internal const val DEFAULT_CALL_LIMIT_SECONDS = 30 * 60

/** What the bar is: the live bar, the Error strip or the Ended strip (`lesson-call.md` sections 2, 4 and 4.1). */
enum class CallBarMode { Live, Error, Ended }

/**
 * What the bar draws, derived from [CallSessionState] and a clock. Plain data, so the composables stay stateless and
 * previews and tests build it directly.
 */
@Immutable
data class CallBarUi(
    val mode: CallBarMode,
    /** The live status (text and indicator); null on the strips. */
    val status: CallBarStatus?,
    val speaker: CallSpeaker,
    val micMuted: Boolean,
    val micMutedByApp: Boolean,
    /** Time since the conversation connected; 0 before that. On the Ended strip: the length of the call. */
    val elapsedMillis: Long,
    val maxDurationSeconds: Int,
    val limit: CallLimitState,
    /** True once the conversation connected (the call has a length to show). */
    val connected: Boolean,
    val error: CallError?,
    val endReason: CallEndReason?,
)

/** The bar for [state] at [nowMillis]; null when there is no call (Idle): the bar is hidden. */
fun callBarUi(
    state: CallSessionState,
    nowMillis: Long,
): CallBarUi? {
    val mode =
        when (state.phase) {
            CallPhase.Idle -> return null
            CallPhase.Ended -> CallBarMode.Ended
            CallPhase.Error -> CallBarMode.Error
            CallPhase.Connecting, CallPhase.Active, CallPhase.Paused -> CallBarMode.Live
        }
    val max = state.maxDurationSeconds ?: DEFAULT_CALL_LIMIT_SECONDS
    val elapsed = callElapsedMillis(state.connectedAtMillis, nowMillis)
    return CallBarUi(
        mode = mode,
        status = if (mode == CallBarMode.Live) callBarStatus(state) else null,
        speaker = state.speaker,
        micMuted = state.micMuted,
        micMutedByApp = state.micMutedByApp,
        elapsedMillis = elapsed,
        maxDurationSeconds = max,
        limit = if (mode == CallBarMode.Live) callLimitState(elapsed, max) else CallLimitState.Normal,
        connected = state.connectedAtMillis != null,
        error = state.error,
        endReason = state.endReason,
    )
}

/** The lifecycle announcements of `lesson-call.md` section 13 (plus the error line, so a failure is not silent). */
enum class CallAnnouncement { Started, Paused, Resumed, Ended, NearLimit, LastMinute, Error }

/**
 * The polite announcement for a change from [previous] to [current] phase and limit state, or null when nothing
 * is worth saying. The speaking indicator and the time are never announced.
 */
fun callAnnouncementFor(
    previous: CallPhase,
    current: CallPhase,
    previousLimit: CallLimitState,
    limit: CallLimitState,
): CallAnnouncement? =
    when {
        previous != current ->
            when {
                current == CallPhase.Active && previous == CallPhase.Connecting -> CallAnnouncement.Started
                current == CallPhase.Active && previous == CallPhase.Paused -> CallAnnouncement.Resumed
                current == CallPhase.Paused -> CallAnnouncement.Paused
                current == CallPhase.Ended -> CallAnnouncement.Ended
                current == CallPhase.Error -> CallAnnouncement.Error
                else -> null
            }
        previousLimit != limit && (current == CallPhase.Active || current == CallPhase.Paused) ->
            when (limit) {
                CallLimitState.NearLimit -> CallAnnouncement.NearLimit
                CallLimitState.LastMinute -> CallAnnouncement.LastMinute
                CallLimitState.Normal -> null
            }
        else -> null
    }

/** Whole minutes of the call for the Ended strip, rounded down; null when the call never connected. */
fun callEndedMinutes(ui: CallBarUi): Int? = if (ui.connected) (ui.elapsedMillis / MILLIS_PER_MINUTE).toInt() else null

private const val MILLIS_PER_MINUTE = 60_000L
