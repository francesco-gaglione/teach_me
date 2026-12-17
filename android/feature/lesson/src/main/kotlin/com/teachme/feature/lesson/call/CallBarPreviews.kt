package com.teachme.feature.lesson.call

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.core.designsystem.TeachTheme
import kotlinx.coroutines.flow.MutableStateFlow

private val Level = MutableStateFlow(0.7f)

private fun live(
    status: CallBarStatus,
    muted: Boolean = false,
    byApp: Boolean = false,
    elapsedSeconds: Int = 754,
    limit: CallLimitState = CallLimitState.Normal,
) = CallBarUi(
    mode = CallBarMode.Live,
    status = status,
    speaker = CallSpeaker.None,
    micMuted = muted,
    micMutedByApp = byApp,
    elapsedMillis = elapsedSeconds * 1000L,
    maxDurationSeconds = DEFAULT_CALL_LIMIT_SECONDS,
    limit = limit,
    connected = true,
    error = null,
    endReason = null,
)

private val Error =
    live(CallBarStatus.Error).copy(mode = CallBarMode.Error, status = null, error = CallError.ConnectionLost)
private val Ended =
    live(CallBarStatus.Listening).copy(mode = CallBarMode.Ended, status = null, endReason = CallEndReason.TimeLimit)

@Composable
private fun Bars(layout: CallBarLayout) {
    Column(
        Modifier.background(TeachTheme.colors.bg),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md),
    ) {
        val bars =
            listOf(
                live(CallBarStatus.Connecting, elapsedSeconds = 0),
                live(CallBarStatus.TeacherSpeaking),
                live(CallBarStatus.LearnerSpeaking),
                live(CallBarStatus.Listening),
                live(CallBarStatus.Muted, muted = true),
                live(CallBarStatus.Paused, muted = true, byApp = true),
                live(CallBarStatus.Commenting),
                live(CallBarStatus.TeacherSpeaking, elapsedSeconds = 1520, limit = CallLimitState.NearLimit),
                live(CallBarStatus.TeacherSpeaking, elapsedSeconds = 1750, limit = CallLimitState.LastMinute),
                Error,
                Ended,
                Ended.copy(endReason = CallEndReason.LearnerRequest),
            )
        bars.forEach { CallBar(it, {}, {}, {}, {}, {}, Level, Level, layout = layout) }
    }
}

@Preview(name = "Call bar expanded light", widthDp = 1280, showBackground = true)
@Composable
private fun ExpandedLightPreview() = TeachTheme(darkTheme = false) { Bars(CallBarLayout.Expanded) }

@Preview(name = "Call bar expanded dark", widthDp = 1280, showBackground = true)
@Composable
private fun ExpandedDarkPreview() = TeachTheme(darkTheme = true) { Bars(CallBarLayout.Expanded) }

@Preview(name = "Call bar compact light", widthDp = 360, showBackground = true)
@Composable
private fun CompactLightPreview() = TeachTheme(darkTheme = false) { Bars(CallBarLayout.Compact) }

@Preview(name = "Call bar compact dark", widthDp = 360, showBackground = true)
@Composable
private fun CompactDarkPreview() = TeachTheme(darkTheme = true) { Bars(CallBarLayout.Compact) }

@Preview(name = "Call bar compact font 2.0", widthDp = 360, showBackground = true, fontScale = 2f)
@Composable
private fun CompactLargePreview() = TeachTheme(darkTheme = false) { Bars(CallBarLayout.Compact) }

@Preview(name = "Call bar single row", widthDp = 640, showBackground = true)
@Composable
private fun SingleRowPreview() = TeachTheme(darkTheme = false) { Bars(CallBarLayout.Single) }
