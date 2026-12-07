package com.teachme.core.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DictationHapticTest {
    private fun rec(
        id: String = "a",
        remaining: Int? = null,
    ) = DictationState.Recording(id, 1_000, 0.5f, false, remaining)

    @Test fun `start of this field ticks once`() {
        assertEquals(DictationHaptic.Tick, dictationHapticFor(DictationState.Idle, rec(), "a"))
        assertEquals(
            DictationHaptic.Tick,
            dictationHapticFor(DictationState.RequestingPermission("a"), rec(), "a"),
        )
    }

    @Test fun `another field starting or the same recording going on is silent`() {
        assertNull(dictationHapticFor(DictationState.Idle, rec("b"), "a"))
        assertNull(dictationHapticFor(rec(), rec(), "a"))
    }

    @Test fun `the 1-45 warning is a double tick, once`() {
        assertEquals(DictationHaptic.DoubleTick, dictationHapticFor(rec(), rec(remaining = 15), "a"))
        assertNull(dictationHapticFor(rec(remaining = 15), rec(remaining = 14), "a"))
    }

    @Test fun `a manual stop ticks and the limit stop double ticks`() {
        val manual = DictationState.Transcribing("a", slow = false)
        val limit = DictationState.Transcribing("a", slow = false, reachedLimit = true)
        assertEquals(DictationHaptic.Tick, dictationHapticFor(rec(), manual, "a"))
        assertEquals(DictationHaptic.DoubleTick, dictationHapticFor(rec(remaining = 1), limit, "a"))
    }

    @Test fun `a recording that ends too short or is cancelled still ticks the stop`() {
        val tooShort = DictationState.Error("a", DictationErrorKind.NothingRecognised, canRetry = false)
        assertEquals(DictationHaptic.Tick, dictationHapticFor(rec(), tooShort, "a"))
        assertEquals(DictationHaptic.Tick, dictationHapticFor(rec(), DictationState.Idle, "a"))
        assertNull(dictationHapticFor(rec("b"), DictationState.Idle, "a"))
    }

    @Test fun `a retry and other fields are silent`() {
        val transcribing = DictationState.Transcribing("a", slow = false)
        assertNull(dictationHapticFor(DictationState.Error("a", DictationErrorKind.Network, true), transcribing, "a"))
        assertNull(dictationHapticFor(rec("b"), DictationState.Transcribing("b", false), "a"))
    }
}
