package com.teachme.feature.lesson

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.imePadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.stringResource
import com.teachme.core.designsystem.TeachTheme
import com.teachme.feature.lesson.call.CallAnnouncement
import com.teachme.feature.lesson.call.CallBar
import com.teachme.feature.lesson.call.CallBarUi
import com.teachme.feature.lesson.call.CallError
import com.teachme.feature.lesson.call.CallLimitState
import com.teachme.feature.lesson.call.CallPhase
import com.teachme.feature.lesson.call.CallSessionState
import com.teachme.feature.lesson.call.callAnnouncementFor
import com.teachme.feature.lesson.call.callBarUi
import kotlinx.coroutines.delay

private const val MILLIS_PER_SECOND = 1000L

/**
 * The call bar of the lesson (`lesson-call.md` sections 2 and 13): reads the call state, runs the clock, slides the bar
 * in and out (instantly with reduced motion), reports its measured height to the lesson and says the lifecycle changes
 * through [announcer]. «Richiama» and «Riprova» run [onStart], the start flow of the lesson. Hidden while there is no call. The caller aligns it at the bottom of the screen.
 */
@Composable
internal fun CallBarHost(
    vm: LessonViewModel,
    announcer: PoliteAnnouncer,
    onHeightChanged: (heightPx: Int) -> Unit,
    onStart: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val state by vm.callState.collectAsState()
    val now = rememberCallClock(state)
    val ui = callBarUi(state, now)
    CallAnnouncements(state.phase, ui?.limit ?: CallLimitState.Normal, state.error, announcer)
    // The exit animation still draws the last bar after the call went back to Idle.
    val shown = remember { LastBar() }
    if (ui != null) shown.ui = ui
    val reduced = TeachTheme.reducedMotion
    val visibleState = remember { MutableTransitionState(false) }
    visibleState.targetState = ui != null
    // The lesson list gets its space back when the exit has finished, not when it starts: no jump while the bar slides.
    val currentOnHeight by rememberUpdatedState(onHeightChanged)
    LaunchedEffect(visibleState) {
        snapshotFlow { visibleState.isIdle && !visibleState.currentState }.collect { if (it) currentOnHeight(0) }
    }
    // Without motion there is no exit to wait for.
    LaunchedEffect(ui == null, reduced) { if (ui == null && reduced) currentOnHeight(0) }
    val duration = TeachTheme.motion.baseMs
    AnimatedVisibility(
        visibleState = visibleState,
        modifier = modifier,
        enter =
            if (reduced) {
                EnterTransition.None
            } else {
                slideInVertically(tween(duration, easing = TeachTheme.motion.easeOut)) { it }
            },
        exit =
            if (reduced) {
                ExitTransition.None
            } else {
                slideOutVertically(tween(duration, easing = TeachTheme.motion.easeIn)) { it }
            },
    ) {
        val bar = shown.ui
        if (bar != null) {
            CallBar(
                ui = bar,
                onToggleMute = vm::setCallMicMuted,
                onEnd = vm::endCall,
                onRetry = onStart,
                onRecall = onStart,
                onClose = vm::dismissCall,
                teacherLevel = vm.callTeacherLevel,
                learnerLevel = vm.callLearnerLevel,
                // The keyboard inset stays outside the measured height: the lesson list is not padded by the keyboard.
                modifier = Modifier.imePadding().onSizeChanged { onHeightChanged(it.height) },
            )
        }
    }
}

private class LastBar {
    var ui: CallBarUi? = null
}

/**
 * The clock of the bar: ticks on the call's own second boundaries, only while connected (no per-second recomposition
 * in Connecting or after the end). On the Ended strip it holds the instant the call ended.
 */
@Composable
private fun rememberCallClock(
    state: CallSessionState,
    clock: () -> Long = System::currentTimeMillis,
): Long {
    var now by remember { mutableLongStateOf(clock()) }
    val connectedAt = state.connectedAtMillis
    val ticking = connectedAt != null && (state.phase == CallPhase.Active || state.phase == CallPhase.Paused)
    LaunchedEffect(ticking, state.phase, connectedAt) {
        now = clock()
        if (ticking && connectedAt != null) {
            while (true) {
                delay(MILLIS_PER_SECOND - (now - connectedAt).mod(MILLIS_PER_SECOND))
                now = clock()
            }
        }
    }
    return now
}

/** The hidden polite announcements of `lesson-call.md` section 13; the status text and the time are not live. */
@Composable
private fun CallAnnouncements(
    phase: CallPhase,
    limit: CallLimitState,
    error: CallError?,
    announcer: PoliteAnnouncer,
) {
    val started = stringResource(R.string.call_announce_started)
    val paused = stringResource(R.string.call_status_paused)
    val resumed = stringResource(R.string.call_announce_resumed)
    val ended = stringResource(R.string.call_ended_plain)
    val nearLimit = stringResource(R.string.call_announce_near_limit)
    val lastMinute = stringResource(R.string.call_limit_last)
    val errorText =
        stringResource(
            if (error == CallError.ConnectionLost ||
                error == null
            ) {
                R.string.call_error_lost
            } else {
                R.string.call_error_start
            },
        )
    val previous = remember { Previous() }
    LaunchedEffect(phase, limit) {
        val announcement = callAnnouncementFor(previous.phase, phase, previous.limit, limit)
        previous.phase = phase
        previous.limit = limit
        when (announcement) {
            CallAnnouncement.Started -> announcer.say(started)
            CallAnnouncement.Paused -> announcer.say(paused)
            CallAnnouncement.Resumed -> announcer.say(resumed)
            CallAnnouncement.Ended -> announcer.say(ended)
            CallAnnouncement.NearLimit -> announcer.say(nearLimit)
            CallAnnouncement.LastMinute -> announcer.say(lastMinute)
            CallAnnouncement.Error -> announcer.say(errorText)
            null -> Unit
        }
    }
}

private class Previous {
    var phase = CallPhase.Idle
    var limit = CallLimitState.Normal
}
