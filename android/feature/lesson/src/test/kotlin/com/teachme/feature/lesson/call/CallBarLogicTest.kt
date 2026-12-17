package com.teachme.feature.lesson.call

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CallBarLogicTest {
    private fun active(
        speaker: CallSpeaker = CallSpeaker.None,
        muted: Boolean = false,
    ) = CallSessionState(phase = CallPhase.Active, speaker = speaker, micMuted = muted)

    @Test
    fun noStatusWithoutALiveCall() {
        assertNull(callBarStatus(CallSessionState(phase = CallPhase.Idle)))
        assertNull(callBarStatus(CallSessionState(phase = CallPhase.Ended)))
    }

    @Test
    fun connectingAndErrorComeFirst() {
        assertEquals(
            CallBarStatus.Connecting,
            callBarStatus(CallSessionState(phase = CallPhase.Connecting, micMuted = true)),
        )
        assertEquals(CallBarStatus.Error, callBarStatus(CallSessionState(phase = CallPhase.Error, micMuted = true)))
    }

    @Test
    fun pausedBeatsSpeakingAndMuted() {
        val paused =
            CallSessionState(
                phase = CallPhase.Paused,
                speaker = CallSpeaker.Teacher,
                micMuted = true,
                micMutedByApp = true,
            )
        assertEquals(CallBarStatus.Paused, callBarStatus(paused))
    }

    @Test
    fun commentingIsBelowPausedAndAboveEverythingInAnActiveCall() {
        val commenting = active(CallSpeaker.None, muted = true).copy(teacherCommenting = true)
        assertEquals(CallBarStatus.Commenting, callBarStatus(commenting))
        assertEquals(CallBarStatus.Commenting, callBarStatus(commenting.copy(speaker = CallSpeaker.Learner)))
        assertEquals(CallBarStatus.Paused, callBarStatus(commenting.copy(phase = CallPhase.Paused)))
        assertEquals(CallBarStatus.Muted, callBarStatus(commenting.copy(teacherCommenting = false)))
    }

    @Test
    fun priorityInActiveCall() {
        assertEquals(CallBarStatus.TeacherSpeaking, callBarStatus(active(CallSpeaker.Teacher, muted = true)))
        assertEquals(CallBarStatus.Muted, callBarStatus(active(CallSpeaker.Learner, muted = true)))
        assertEquals(CallBarStatus.LearnerSpeaking, callBarStatus(active(CallSpeaker.Learner)))
        assertEquals(CallBarStatus.Listening, callBarStatus(active()))
    }

    @Test
    fun speakerFromModeAndVoice() {
        assertEquals(CallSpeaker.Teacher, callSpeakerOf(VoiceMode.Speaking, 1f, micMuted = false))
        assertEquals(
            CallSpeaker.Learner,
            callSpeakerOf(VoiceMode.Listening, LEARNER_SPEAKING_THRESHOLD, micMuted = false),
        )
        assertEquals(CallSpeaker.None, callSpeakerOf(VoiceMode.Listening, 0.49f, micMuted = false))
        assertEquals(CallSpeaker.None, callSpeakerOf(VoiceMode.Listening, 1f, micMuted = true))
    }

    @Test
    fun elapsedIsFormattedAsMinutesAndSeconds() {
        assertEquals("00:00", formatCallElapsed(0))
        assertEquals("00:59", formatCallElapsed(59_999))
        assertEquals("12:34", formatCallElapsed((12 * 60 + 34) * 1000L))
        assertEquals("30:00", formatCallElapsed(1_800_000))
        assertEquals("00:00", formatCallElapsed(-5))
    }

    @Test
    fun elapsedCountsFromConnection() {
        assertEquals(0L, callElapsedMillis(null, 5_000))
        assertEquals(4_000L, callElapsedMillis(1_000, 5_000))
        assertEquals(0L, callElapsedMillis(6_000, 5_000))
    }

    @Test
    fun limitStateThresholds() {
        fun at(
            minutes: Int,
            seconds: Int,
            max: Int = 1800,
        ) = callLimitState((minutes * 60 + seconds) * 1000L, max)
        assertEquals(CallLimitState.Normal, at(0, 0))
        assertEquals(CallLimitState.Normal, at(24, 59))
        assertEquals(CallLimitState.NearLimit, at(25, 0))
        assertEquals(CallLimitState.NearLimit, at(28, 59))
        assertEquals(CallLimitState.LastMinute, at(29, 0))
        assertEquals(CallLimitState.LastMinute, at(30, 0))
        assertEquals(CallLimitState.LastMinute, at(31, 0))
        // A shorter limit moves the thresholds with it.
        assertEquals(CallLimitState.Normal, at(0, 59, max = 600))
        assertEquals(CallLimitState.NearLimit, at(5, 0, max = 600))
        assertEquals(CallLimitState.LastMinute, at(9, 0, max = 600))
    }

    @Test
    fun speechIsRefreshedPerWholeMinute() {
        assertEquals(CallTimeSpeech(0, 0, 30), callTimeSpeech(59_000, 1800))
        assertEquals(CallTimeSpeech(12, 0, 30), callTimeSpeech((12 * 60 + 34) * 1000L, 1800))
        assertEquals(CallTimeSpeech(30, 0, 30), callTimeSpeech(1_800_000, 1800))
    }
}
