package com.teachme.feature.lesson.call

import com.teachme.core.model.WavEncoder
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import java.io.ByteArrayOutputStream
import kotlin.math.log10
import kotlin.math.sqrt

/** A frame at least this loud (RMS, dB relative to full scale) is speech. */
internal const val SPEECH_LEVEL_DBFS = -40f

/** This much silence after speech ends the utterance. */
internal const val END_SILENCE_MS = 900

/** Less speech than this is a noise, not an utterance; short enough to keep a one-syllable answer. */
internal const val MIN_SPEECH_MS = 200

/** A silence longer than this before [MIN_SPEECH_MS] is reached discards what was heard so far. */
internal const val ONSET_MAX_GAP_MS = 200

/** Audio kept from before the first loud frame, so the first consonant is not cut off. */
internal const val PRE_ROLL_MS = 300

/** An utterance is closed at this length even without silence (constant noise must not grow it without end). */
internal const val MAX_UTTERANCE_MS = 120_000

private const val FRAME_MS = 20
private const val FRAME_BYTES = WavEncoder.BYTES_PER_SECOND * FRAME_MS / 1000
private const val PRE_ROLL_FRAMES = PRE_ROLL_MS / FRAME_MS

/** The quietest level the meter shows. */
private const val METER_FLOOR_DBFS = -60f

/** How much of the meter level is left after one quieter frame: it keeps the meter from flickering between words. */
private const val METER_RELEASE = 0.85f

/** [EndOfUtteranceDetector] by loudness: speech is what is above [SPEECH_LEVEL_DBFS], the end is a silence. */
class SilenceEndOfUtteranceDetector : EndOfUtteranceDetector {
    private val channel = Channel<UtteranceEvent>(Channel.UNLIMITED)
    override val events: Flow<UtteranceEvent> = channel.receiveAsFlow()

    private val level = MutableStateFlow(0f)
    override val learnerLevel: StateFlow<Float> = level.asStateFlow()

    private var muted = false
    private var teacherPlaying = false

    private val frame = ByteArray(FRAME_BYTES)
    private var frameBytes = 0

    private val preRoll = ArrayDeque<ByteArray>()

    /** The utterance being collected; null while waiting for the first loud frame. */
    private var utterance: ByteArrayOutputStream? = null
    private var confirmed = false
    private var speechMs = 0
    private var silenceMs = 0

    @Synchronized
    override fun onAudio(
        pcm: ByteArray,
        length: Int,
    ) {
        if (muted || teacherPlaying) return
        var offset = 0
        while (offset < length) {
            val count = minOf(FRAME_BYTES - frameBytes, length - offset)
            pcm.copyInto(frame, frameBytes, offset, offset + count)
            frameBytes += count
            offset += count
            if (frameBytes == FRAME_BYTES) {
                frameBytes = 0
                onFrame(frame.copyOf())
            }
        }
    }

    @Synchronized
    override fun setMicMuted(muted: Boolean) {
        this.muted = muted
        if (muted) clear()
    }

    @Synchronized
    override fun onTeacherPlaybackStarted() {
        teacherPlaying = true
        clear()
    }

    @Synchronized
    override fun onTeacherPlaybackFinished() {
        if (!teacherPlaying) return
        teacherPlaying = false
        channel.trySend(UtteranceEvent.PlaybackFinished)
    }

    private fun onFrame(samples: ByteArray) {
        val db = dbfsOf(samples)
        level.value = maxOf(meterLevelOf(db), level.value * METER_RELEASE)
        val loud = db >= SPEECH_LEVEL_DBFS

        val current = utterance
        if (current == null) {
            if (!loud) {
                preRoll.addLast(samples)
                if (preRoll.size > PRE_ROLL_FRAMES) preRoll.removeFirst()
                return
            }
        }
        val collected =
            current ?: ByteArrayOutputStream().also { started ->
                preRoll.forEach { started.write(it) }
                preRoll.clear()
                utterance = started
            }
        collected.write(samples)

        if (loud) {
            speechMs += FRAME_MS
            silenceMs = 0
        } else {
            silenceMs += FRAME_MS
        }

        if (!confirmed) {
            if (speechMs >= MIN_SPEECH_MS) {
                confirmed = true
                channel.trySend(UtteranceEvent.SpeechStarted)
            } else if (silenceMs > ONSET_MAX_GAP_MS) {
                dropNoise(collected.toByteArray())
            }
            return
        }
        val tooLong = collected.size() >= MAX_UTTERANCE_MS / FRAME_MS * FRAME_BYTES
        if (silenceMs >= END_SILENCE_MS || tooLong) {
            channel.trySend(UtteranceEvent.UtteranceEnded(collected.toByteArray()))
            dropUtterance()
        }
    }

    /** Forgets a noise, keeping its tail as pre-roll: a word may start right after it. */
    private fun dropNoise(heard: ByteArray) {
        dropUtterance()
        val from = maxOf(0, heard.size - PRE_ROLL_FRAMES * FRAME_BYTES)
        for (start in from until heard.size step FRAME_BYTES) {
            preRoll.addLast(heard.copyOfRange(start, start + FRAME_BYTES))
        }
    }

    private fun dropUtterance() {
        utterance = null
        confirmed = false
        speechMs = 0
        silenceMs = 0
    }

    private fun clear() {
        if (confirmed) channel.trySend(UtteranceEvent.UtteranceDiscarded)
        dropUtterance()
        preRoll.clear()
        frameBytes = 0
        level.value = 0f
    }
}

/** RMS of a frame of 16-bit little-endian samples, in dB relative to full scale; very low for digital silence. */
private fun dbfsOf(pcm: ByteArray): Float {
    var sum = 0.0
    for (i in 0 until pcm.size / 2) {
        val v = (pcm[2 * i].toInt() and 0xFF) or (pcm[2 * i + 1].toInt() shl 8)
        sum += v.toDouble() * v
    }
    val rms = sqrt(sum / (pcm.size / 2)) / Short.MAX_VALUE
    return if (rms > 0.0) 20f * log10(rms.toFloat()) else Float.NEGATIVE_INFINITY
}

/**
 * [METER_FLOOR_DBFS]..0 dB as 0..1, bent so that [SPEECH_LEVEL_DBFS] falls on [LEARNER_SPEAKING_THRESHOLD]: the call
 * bar then says the learner speaks exactly when the detector hears speech.
 */
private fun meterLevelOf(db: Float): Float {
    val meter =
        if (db < SPEECH_LEVEL_DBFS) {
            LEARNER_SPEAKING_THRESHOLD * (db - METER_FLOOR_DBFS) / (SPEECH_LEVEL_DBFS - METER_FLOOR_DBFS)
        } else {
            LEARNER_SPEAKING_THRESHOLD + (1 - LEARNER_SPEAKING_THRESHOLD) * (1 - db / SPEECH_LEVEL_DBFS)
        }
    return meter.coerceIn(0f, 1f)
}
