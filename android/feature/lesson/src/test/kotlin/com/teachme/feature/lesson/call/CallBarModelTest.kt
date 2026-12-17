package com.teachme.feature.lesson.call

import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.WindowWidthClass
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CallBarModelTest {
    private val connectedAt = 1_000_000L

    private fun state(
        phase: CallPhase,
        connected: Boolean = true,
        reason: CallEndReason? = null,
    ) = CallSessionState(
        phase = phase,
        connectedAtMillis = if (connected) connectedAt else null,
        maxDurationSeconds = 1800,
        endReason = reason,
    )

    @Test
    fun idleHasNoBar() {
        assertNull(callBarUi(CallSessionState(), connectedAt))
    }

    @Test
    fun phasesMapToModes() {
        assertEquals(CallBarMode.Live, callBarUi(state(CallPhase.Connecting, connected = false), connectedAt)?.mode)
        assertEquals(CallBarMode.Live, callBarUi(state(CallPhase.Active), connectedAt)?.mode)
        assertEquals(CallBarMode.Live, callBarUi(state(CallPhase.Paused), connectedAt)?.mode)
        assertEquals(CallBarMode.Error, callBarUi(state(CallPhase.Error), connectedAt)?.mode)
        assertEquals(CallBarMode.Ended, callBarUi(state(CallPhase.Ended), connectedAt)?.mode)
        assertNull(callBarUi(state(CallPhase.Ended), connectedAt)?.status)
    }

    @Test
    fun timeCountsFromTheConnection() {
        val ui = callBarUi(state(CallPhase.Active), connectedAt + 754_000L)!!
        assertEquals(754_000L, ui.elapsedMillis)
        assertEquals(CallLimitState.Normal, ui.limit)
        assertEquals(CallLimitState.NearLimit, callBarUi(state(CallPhase.Active), connectedAt + 1_500_000L)!!.limit)
        assertEquals(CallLimitState.LastMinute, callBarUi(state(CallPhase.Paused), connectedAt + 1_740_000L)!!.limit)
    }

    @Test
    fun missingLimitDefaultsToThirtyMinutes() {
        val ui = callBarUi(CallSessionState(phase = CallPhase.Connecting), connectedAt)!!
        assertEquals(1800, ui.maxDurationSeconds)
        assertEquals(0L, ui.elapsedMillis)
    }

    @Test
    fun endedMinutesRoundDownAndNeedAConnection() {
        val ended = callBarUi(state(CallPhase.Ended), connectedAt + 12 * 60_000L + 34_000L)!!
        assertEquals(12, callEndedMinutes(ended))
        assertNull(callEndedMinutes(callBarUi(state(CallPhase.Ended, connected = false), connectedAt)!!))
    }

    @Test
    fun lifecycleAnnouncements() {
        val n = CallLimitState.Normal
        assertEquals(CallAnnouncement.Started, callAnnouncementFor(CallPhase.Connecting, CallPhase.Active, n, n))
        assertEquals(CallAnnouncement.Paused, callAnnouncementFor(CallPhase.Active, CallPhase.Paused, n, n))
        assertEquals(CallAnnouncement.Resumed, callAnnouncementFor(CallPhase.Paused, CallPhase.Active, n, n))
        assertEquals(CallAnnouncement.Ended, callAnnouncementFor(CallPhase.Paused, CallPhase.Ended, n, n))
        assertEquals(CallAnnouncement.Error, callAnnouncementFor(CallPhase.Connecting, CallPhase.Error, n, n))
        assertNull(callAnnouncementFor(CallPhase.Idle, CallPhase.Connecting, n, n))
        assertNull(callAnnouncementFor(CallPhase.Active, CallPhase.Active, n, n))
    }

    @Test
    fun limitAnnouncementsOnceEach() {
        val active = CallPhase.Active
        assertEquals(
            CallAnnouncement.NearLimit,
            callAnnouncementFor(active, active, CallLimitState.Normal, CallLimitState.NearLimit),
        )
        assertEquals(
            CallAnnouncement.LastMinute,
            callAnnouncementFor(active, active, CallLimitState.NearLimit, CallLimitState.LastMinute),
        )
        assertNull(callAnnouncementFor(active, active, CallLimitState.LastMinute, CallLimitState.LastMinute))
    }

    @Test
    fun layoutByWindow() {
        assertEquals(CallBarLayout.Expanded, callBarLayoutFor(WindowWidthClass.Expanded, 800.dp, false))
        assertEquals(CallBarLayout.Expanded, callBarLayoutFor(WindowWidthClass.Expanded, 800.dp, true))
        assertEquals(CallBarLayout.Compact, callBarLayoutFor(WindowWidthClass.Compact, 780.dp, false))
        assertEquals(CallBarLayout.Compact, callBarLayoutFor(WindowWidthClass.Medium, 900.dp, false))
        assertEquals(CallBarLayout.Single, callBarLayoutFor(WindowWidthClass.Compact, 780.dp, true))
        assertEquals(CallBarLayout.Single, callBarLayoutFor(WindowWidthClass.Medium, 400.dp, false))
    }
}
