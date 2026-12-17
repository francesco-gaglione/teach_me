package com.teachme.feature.lesson.call

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ActiveCallTest {
    private val registrations = mutableListOf<ActiveCall.Registration>()

    @After
    fun tearDown() = registrations.forEach(ActiveCall::unregister)

    private fun register(onEnd: () -> Unit) = ActiveCall.register(onEnd).also { registrations += it }

    @Test fun `the end action reaches the registered call`() {
        var ended = 0
        register { ended++ }
        assertTrue(ActiveCall.isActive)
        assertTrue(ActiveCall.requestEnd())
        assertEquals(1, ended)
    }

    @Test fun `with no call the end action does nothing`() {
        assertFalse(ActiveCall.isActive)
        assertFalse(ActiveCall.requestEnd())
    }

    @Test fun `an unregistered call cannot be ended`() {
        var ended = 0
        ActiveCall.unregister(register { ended++ })
        assertFalse(ActiveCall.isActive)
        assertFalse(ActiveCall.requestEnd())
        assertEquals(0, ended)
    }

    @Test fun `a late cleanup of an old call leaves the new one`() {
        var first = 0
        var second = 0
        val old = register { first++ }
        register { second++ }
        ActiveCall.unregister(old)
        assertTrue(ActiveCall.requestEnd())
        assertEquals(0, first)
        assertEquals(1, second)
    }

    private class FakeService : CallServiceControl {
        var starts = 0
        var stops = 0

        override fun start(title: String?) {
            starts++
        }

        override fun stop() {
            stops++
        }
    }

    @Test fun `a newer call replaces an older one and the end action reaches it`() {
        val service = FakeService()
        val presence = CallPresenceCoordinator(service)
        val a = Any()
        val b = Any()
        var endedA = 0
        var endedB = 0
        presence.onPhase(a, CallPhase.Active, "A") { endedA++ }
        presence.onPhase(b, CallPhase.Connecting, "B") { endedB++ }
        assertTrue(ActiveCall.requestEnd())
        assertEquals(0, endedA)
        assertEquals(1, endedB)
        presence.release(b)
    }

    @Test fun `a late release of the older call leaves the newer one registered`() {
        val service = FakeService()
        val presence = CallPresenceCoordinator(service)
        val a = Any()
        val b = Any()
        var endedB = 0
        presence.onPhase(a, CallPhase.Active, "A") {}
        presence.onPhase(b, CallPhase.Active, "B") { endedB++ }
        presence.release(a)
        presence.onPhase(a, CallPhase.Idle, null) {}
        presence.onPhase(a, CallPhase.Ended, null) {}
        assertEquals(0, service.stops)
        assertTrue(ActiveCall.isActive)
        assertTrue(ActiveCall.requestEnd())
        assertEquals(1, endedB)
        presence.release(b)
        assertEquals(1, service.stops)
        assertFalse(ActiveCall.isActive)
    }

    @Test fun `the owner ending its call stops the service`() {
        val service = FakeService()
        val presence = CallPresenceCoordinator(service)
        val a = Any()
        presence.onPhase(a, CallPhase.Connecting, null) {}
        presence.onPhase(a, CallPhase.Active, null) {}
        assertEquals(1, service.starts)
        presence.onPhase(a, CallPhase.Ended, null) {}
        assertEquals(1, service.stops)
        assertFalse(ActiveCall.isActive)
    }

    @Test fun `the service runs while the call connects, is active or paused`() {
        val needs = CallPhase.entries.filter(::callNeedsForeground)
        assertEquals(listOf(CallPhase.Connecting, CallPhase.Active, CallPhase.Paused), needs)
    }

    @Test fun `start and stop follow the phase`() {
        assertEquals(ForegroundAction.Start, foregroundAction(running = false, phase = CallPhase.Connecting))
        assertEquals(ForegroundAction.None, foregroundAction(running = true, phase = CallPhase.Active))
        assertEquals(ForegroundAction.None, foregroundAction(running = true, phase = CallPhase.Paused))
        assertEquals(ForegroundAction.Stop, foregroundAction(running = true, phase = CallPhase.Ended))
        assertEquals(ForegroundAction.Stop, foregroundAction(running = true, phase = CallPhase.Error))
        assertEquals(ForegroundAction.None, foregroundAction(running = false, phase = CallPhase.Idle))
        assertEquals(ForegroundAction.None, foregroundAction(running = false, phase = CallPhase.Ended))
    }
}
