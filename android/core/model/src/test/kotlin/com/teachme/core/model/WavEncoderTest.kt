package com.teachme.core.model

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

class WavEncoderTest {
    @Test
    fun `the header describes 16 kHz mono PCM16`() {
        val pcm = ByteArray(32_000) { 1 }
        val wav = WavEncoder.wrap(pcm)
        assertEquals(44 + 32_000, wav.size)
        val b = ByteBuffer.wrap(wav).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals("RIFF", String(wav, 0, 4))
        assertEquals(36 + 32_000, b.getInt(4))
        assertEquals("WAVEfmt ", String(wav, 8, 8))
        assertEquals(16, b.getInt(16))
        assertEquals(1, b.getShort(20).toInt()) // PCM
        assertEquals(1, b.getShort(22).toInt()) // mono
        assertEquals(16_000, b.getInt(24))
        assertEquals(32_000, b.getInt(28)) // byte rate
        assertEquals(2, b.getShort(32).toInt())
        assertEquals(16, b.getShort(34).toInt())
        assertEquals("data", String(wav, 36, 4))
        assertEquals(32_000, b.getInt(40))
        assertArrayEquals(pcm, wav.copyOfRange(44, wav.size))
    }

    @Test
    fun `two minutes fit the 5 MiB body limit`() {
        val bytes = WavEncoder.HEADER_BYTES + 120 * WavEncoder.BYTES_PER_SECOND
        assertEquals(true, bytes < 5 * 1024 * 1024)
    }

    @Test
    fun `an unknown language code is automatic`() {
        assertEquals(DictationLanguage.Automatic, DictationLanguage.fromCode(null))
        assertEquals(DictationLanguage.Automatic, DictationLanguage.fromCode("xx"))
        assertEquals(DictationLanguage.French, DictationLanguage.fromCode("fr"))
        assertEquals(null, DictationLanguage.Automatic.code)
    }
}
