package com.teachme.feature.lesson.call

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow

/** What the [EndOfUtteranceDetector] tells the connection client. */
sealed interface UtteranceEvent {
    /** The learner started speaking: the speech is long enough not to be a noise. */
    data object SpeechStarted : UtteranceEvent

    /**
     * The learner finished speaking. [pcm] is the whole utterance (16 kHz mono PCM16, little-endian, no header),
     * with the audio just before the first word and the closing silence.
     */
    class UtteranceEnded(
        val pcm: ByteArray,
    ) : UtteranceEvent

    /**
     * The utterance announced by [SpeechStarted] is dropped and no [UtteranceEnded] follows: the mic was muted or
     * the teacher's audio started. The learner no longer counts as speaking.
     */
    data object UtteranceDiscarded : UtteranceEvent

    /** The teacher's audio has finished playing: the client sends "playback finished" to the backend. */
    data object PlaybackFinished : UtteranceEvent
}

/**
 * The one place that decides where a learner utterance starts and ends. Silence detection implements it today
 * ([SilenceEndOfUtteranceDetector]); a voice activity detector can replace it. One instance per call. The methods
 * may be called from different threads.
 */
interface EndOfUtteranceDetector {
    /** In order, buffered until collected; for a single collector. */
    val events: Flow<UtteranceEvent>

    /**
     * Level of the learner's voice for the call bar, 0..1: from [LEARNER_SPEAKING_THRESHOLD] up it counts as speech.
     * 0 while muted and while the teacher's audio plays.
     */
    val learnerLevel: StateFlow<Float>

    /** Feeds the next [length] bytes of microphone audio (16 kHz mono PCM16, little-endian), of any chunk size. */
    fun onAudio(
        pcm: ByteArray,
        length: Int = pcm.size,
    )

    /** While muted nothing is detected, and an utterance in progress is dropped. */
    fun setMicMuted(muted: Boolean)

    /** The teacher's audio starts playing: learner audio is ignored and an utterance in progress is dropped. */
    fun onTeacherPlaybackStarted()

    /**
     * The teacher's turn is over: emits [UtteranceEvent.PlaybackFinished] and listens to the learner again. The client
     * calls it only when both the backend's "end of teacher turn" event has arrived and every sentence of that turn
     * has played. An empty playback queue alone is not enough: more sentences may still be coming.
     *
     * For a turn with no audio the client does not call it, and the backend does not wait for "playback finished"
     * when the turn had no sentences. No-op if playback had not started.
     */
    fun onTeacherPlaybackFinished()
}
