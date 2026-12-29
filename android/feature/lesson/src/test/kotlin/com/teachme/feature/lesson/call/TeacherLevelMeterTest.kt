package com.teachme.feature.lesson.call

import androidx.media3.common.C
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

class TeacherLevelMeterTest {
    /** [ms] of 16 kHz mono PCM16 with every sample at [amplitude]. */
    private fun audio(
        ms: Int,
        amplitude: Short,
    ): ByteBuffer {
        val buffer = ByteBuffer.allocate(ms * 32).order(ByteOrder.nativeOrder())
        while (buffer.hasRemaining()) buffer.putShort(amplitude)
        buffer.flip()
        return buffer
    }

    @Test
    fun levelsAreReadByPlaybackPosition() {
        val meter = TeacherLevelMeter()
        meter.flush(16_000, 1, C.ENCODING_PCM_16BIT)
        meter.handleBuffer(audio(LEVEL_WINDOW_MS, 0))
        meter.handleBuffer(audio(LEVEL_WINDOW_MS, 8_000))
        assertEquals(0f, meter.levelAt(0), 0f)
        assertTrue(meter.levelAt(LEVEL_WINDOW_MS.toLong()) > 0.5f)
        assertEquals(0f, meter.levelAt(10_000), 0f)
        meter.flush(16_000, 1, C.ENCODING_PCM_16BIT)
        assertTrue(meter.levelAt(LEVEL_WINDOW_MS.toLong()) > 0.5f)
        meter.reset()
        assertEquals(0f, meter.levelAt(LEVEL_WINDOW_MS.toLong()), 0f)
    }
}
