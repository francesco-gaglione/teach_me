package com.teachme.feature.lesson.call

import java.util.Locale

/** The learner counts as speaking from this voice activity score (0..1) up. */
internal const val LEARNER_SPEAKING_THRESHOLD = 0.5f

/**
 * Who is heard (`lesson-call.md` section 3.2). The teacher wins: barge-in switches to the learner as soon as the
 * conversation leaves the speaking mode. A muted mic never counts as the learner speaking.
 */
internal fun callSpeakerOf(
    mode: VoiceMode,
    learnerLevel: Float,
    micMuted: Boolean,
): CallSpeaker =
    when {
        mode == VoiceMode.Speaking -> CallSpeaker.Teacher
        !micMuted && learnerLevel >= LEARNER_SPEAKING_THRESHOLD -> CallSpeaker.Learner
        else -> CallSpeaker.None
    }

/** What the bar's status text and indicator say (`lesson-call.md` sections 2.3 and 3.2). */
enum class CallBarStatus {
    Connecting,
    Error,
    Paused,

    /** Paused and the teacher asks whether the learner wants to go on (`lesson-call.md` section 5 item 8). */
    PauseCheck,

    /** After the exercise result, until the teacher speaks (`lesson-call.md` section 5.7). */
    Commenting,
    TeacherSpeaking,
    Muted,
    LearnerSpeaking,
    Listening,
}

/**
 * The status of the bar, by the priority of `lesson-call.md` section 2.3: connecting/error, paused, commenting, teacher speaking,
 * muted, learner speaking, listening. Null when there is no bar status to show (Idle, or the Ended strip).
 */
fun callBarStatus(state: CallSessionState): CallBarStatus? =
    when (state.phase) {
        CallPhase.Idle, CallPhase.Ended -> null
        CallPhase.Connecting -> CallBarStatus.Connecting
        CallPhase.Error -> CallBarStatus.Error
        CallPhase.Paused -> if (state.pauseCheckAsked) CallBarStatus.PauseCheck else CallBarStatus.Paused
        CallPhase.Active ->
            when {
                state.teacherCommenting -> CallBarStatus.Commenting
                state.speaker == CallSpeaker.Teacher -> CallBarStatus.TeacherSpeaking
                state.micMuted -> CallBarStatus.Muted
                state.speaker == CallSpeaker.Learner -> CallBarStatus.LearnerSpeaking
                else -> CallBarStatus.Listening
            }
    }

/** Where the call is against its limit (`lesson-call.md` section 6). */
enum class CallLimitState { Normal, NearLimit, LastMinute }

/** Seconds before the limit at which the pill «Restano 5 min» replaces «/ 30:00» (25:00 of 30:00). */
internal const val NEAR_LIMIT_REMAINING_SECONDS = 5 * 60

/** Seconds before the limit at which the pill becomes «Ultimo minuto» (29:00 of 30:00). */
internal const val LAST_MINUTE_REMAINING_SECONDS = 60

/** Milliseconds since the conversation connected; 0 before that or if the clock went back. */
fun callElapsedMillis(
    connectedAtMillis: Long?,
    nowMillis: Long,
): Long = if (connectedAtMillis == null) 0L else (nowMillis - connectedAtMillis).coerceAtLeast(0L)

/** `mm:ss`, always two digits each, seconds rounded down (`lesson-call.md` section 6). Minutes may pass 99. */
fun formatCallElapsed(elapsedMillis: Long): String {
    val total = (elapsedMillis.coerceAtLeast(0L) / MILLIS_PER_SECOND)
    return String.format(Locale.ROOT, "%02d:%02d", total / SECONDS_PER_MINUTE, total % SECONDS_PER_MINUTE)
}

/** Normal until 25:00, [CallLimitState.NearLimit] from 25:00, [CallLimitState.LastMinute] from 29:00 (of the limit). */
fun callLimitState(
    elapsedMillis: Long,
    maxDurationSeconds: Int,
): CallLimitState {
    val remainingMillis = maxDurationSeconds * MILLIS_PER_SECOND - elapsedMillis
    return when {
        remainingMillis <= LAST_MINUTE_REMAINING_SECONDS * MILLIS_PER_SECOND -> CallLimitState.LastMinute
        remainingMillis <= NEAR_LIMIT_REMAINING_SECONDS * MILLIS_PER_SECOND -> CallLimitState.NearLimit
        else -> CallLimitState.Normal
    }
}

/**
 * What TalkBack reads for the time (`lesson-call.md` section 6): refreshed only at each full minute, so the
 * node does not change every second. [minutes] is the whole minutes elapsed; [seconds] is the part of the minute
 * announced, always 0 at a full minute (the spec's «12 minuti e 34 secondi» is the visual time, not the speech).
 */
data class CallTimeSpeech(
    val minutes: Int,
    val seconds: Int,
    val limitMinutes: Int,
)

fun callTimeSpeech(
    elapsedMillis: Long,
    maxDurationSeconds: Int,
): CallTimeSpeech =
    CallTimeSpeech(
        minutes = (elapsedMillis.coerceAtLeast(0L) / MILLIS_PER_SECOND / SECONDS_PER_MINUTE).toInt(),
        seconds = 0,
        limitMinutes = (maxDurationSeconds / SECONDS_PER_MINUTE).toInt(),
    )

private const val MILLIS_PER_SECOND = 1000L
private const val SECONDS_PER_MINUTE = 60L
