package com.teachme.feature.lesson.call

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

private val SilentLevel: StateFlow<Float> = MutableStateFlow(0f).asStateFlow()

/** The microphone of a call: raw 16 kHz mono PCM16 (little-endian), delivered while it runs. */
interface CallMicrophone {
    /**
     * Starts capturing; [onAudio] gets chunks (the array is reused after it returns) on a capture thread, [onFailure]
     * is called if the capture dies. Throws if the microphone cannot be opened. `RECORD_AUDIO` must be granted.
     */
    fun start(
        onAudio: (pcm: ByteArray, length: Int) -> Unit,
        onFailure: () -> Unit,
    )

    fun stop()
}

/** Plays one sentence of teacher speech (an Ogg Opus clip) at a time. Used from the main thread only. */
interface TeacherPlayer {
    /** Level of the audio being played, 0..1, for the call bar; constant 0 when the player cannot measure it. */
    val level: StateFlow<Float> get() = SilentLevel

    /** Plays [clip]; [onEnded] is called once, on the main thread, with false if it could not be played. */
    fun play(
        clip: ByteArray,
        onEnded: (played: Boolean) -> Unit,
    )

    /** Stops the clip in progress without calling its callback. */
    fun stop()

    fun release()
}
