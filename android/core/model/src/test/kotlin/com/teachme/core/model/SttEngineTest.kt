package com.teachme.core.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SttEngineTest {
    private val local = SttEngine("local", external = false)
    private val eleven = SttEngine("elevenlabs", external = true)
    private val both = SttCapability(true, 120, listOf(local, eleven), "elevenlabs")

    @Test
    fun `without a choice the default engine is effective`() {
        assertEquals(eleven, both.effectiveEngine(null))
        assertNull(both.validChoice(null))
    }

    @Test
    fun `a valid choice wins over the default`() {
        assertEquals(local, both.effectiveEngine("local"))
        assertEquals("local", both.validChoice("local"))
    }

    @Test
    fun `a stale choice counts as no choice`() {
        assertNull(both.validChoice("gone"))
        assertEquals(eleven, both.effectiveEngine("gone"))
        assertEquals(local, SttCapability(true, 120, listOf(local), "local").effectiveEngine("elevenlabs"))
    }

    @Test
    fun `local fallback exists only when local is configured`() {
        assertTrue(both.hasLocalFallback)
        assertFalse(SttCapability(true, 120, listOf(eleven), "elevenlabs").hasLocalFallback)
    }

    @Test
    fun `a capability built the old way is the single local engine`() {
        val old = SttCapability(available = true)
        assertEquals(listOf(local), old.engines)
        assertEquals(local, old.effectiveEngine(null))
        assertNull(SttCapability(available = false).effectiveEngine(null))
    }
}
