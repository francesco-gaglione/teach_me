package com.teachme.feature.lesson.call

import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.audio.TeeAudioProcessor
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.log10
import kotlin.math.sqrt

internal const val LEVEL_WINDOW_MS = 50

private const val FLOOR_DBFS = -60f
private const val CEILING_DBFS = -6f

/**
 * Taps the decoded audio of the clip in progress and keeps one level (0..1) per [LEVEL_WINDOW_MS]. The audio passes
 * here some time before it is heard, so the player reads the level of its current position with [levelAt].
 */
@OptIn(UnstableApi::class)
internal class TeacherLevelMeter : TeeAudioProcessor.AudioBufferSink {
    private val levels = ArrayList<Float>()
    private var samplesPerWindow = 0
    private var sum = 0.0
    private var count = 0

    /** Forgets the levels of the previous clip. */
    @Synchronized
    fun reset() {
        levels.clear()
        sum = 0.0
        count = 0
    }

    @Synchronized
    override fun flush(
        sampleRateHz: Int,
        channelCount: Int,
        encoding: Int,
    ) {
        // The levels stay: the tap also flushes on a queued end of stream, while the end of the clip is still to be heard.
        sum = 0.0
        count = 0
        samplesPerWindow =
            if (encoding == C.ENCODING_PCM_16BIT) sampleRateHz * channelCount * LEVEL_WINDOW_MS / 1000 else 0
    }

    @Synchronized
    override fun handleBuffer(buffer: ByteBuffer) {
        if (samplesPerWindow <= 0) return
        val samples = buffer.asReadOnlyBuffer().order(ByteOrder.nativeOrder()).asShortBuffer()
        while (samples.hasRemaining()) {
            val value = samples.get().toDouble()
            sum += value * value
            if (++count == samplesPerWindow) {
                levels.add(levelOf(sqrt(sum / count) / Short.MAX_VALUE))
                sum = 0.0
                count = 0
            }
        }
    }

    @Synchronized
    fun levelAt(positionMs: Long): Float = levels.getOrNull((positionMs / LEVEL_WINDOW_MS).toInt()) ?: 0f

    private fun levelOf(rms: Double): Float {
        if (rms <= 0.0) return 0f
        val db = 20f * log10(rms.toFloat())
        return ((db - FLOOR_DBFS) / (CEILING_DBFS - FLOOR_DBFS)).coerceIn(0f, 1f)
    }
}
