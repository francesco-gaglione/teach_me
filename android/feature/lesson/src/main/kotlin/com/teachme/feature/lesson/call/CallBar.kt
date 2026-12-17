package com.teachme.feature.lesson.call

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.WindowWidthClass
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.currentWindowWidthClass
import com.teachme.core.designsystem.raisedShadow
import com.teachme.core.designsystem.screenMargin
import com.teachme.feature.lesson.R
import kotlinx.coroutines.flow.StateFlow

/** The content of the bar is capped here on expanded: the lesson group width, column + gap + pane (`lesson-call.md` section 2). */
internal val CALL_BAR_CONTENT_MAX_WIDTH = 912.dp

/** Height of the expanded row, and of the single compact row (`lesson-call.md` section 12). */
private val EXPANDED_HEIGHT = 72.dp
private val SINGLE_ROW_HEIGHT = 56.dp

/** Window height under which the compact bar is one row (landscape phone). */
private val SHORT_WINDOW_HEIGHT = 480.dp

/** How the bar is laid out (`lesson-call.md` sections 2.1 and 2.2). */
enum class CallBarLayout {
    /** Window >= 840 dp: one 72 dp row. */
    Expanded,

    /** Compact and medium: two rows, indicator and status above, time and buttons below. */
    Compact,

    /** Short window or soft keyboard open: one 56 dp row without the status text. */
    Single,
}

internal fun callBarLayoutFor(
    width: WindowWidthClass,
    windowHeight: Dp,
    imeOpen: Boolean,
): CallBarLayout =
    when {
        width == WindowWidthClass.Expanded -> CallBarLayout.Expanded
        windowHeight < SHORT_WINDOW_HEIGHT || imeOpen -> CallBarLayout.Single
        else -> CallBarLayout.Compact
    }

@Composable
internal fun rememberCallBarLayout(): CallBarLayout {
    val density = LocalDensity.current
    val windowHeight =
        with(density) {
            LocalWindowInfo.current.containerSize.height
                .toDp()
        }
    val imeOpen = WindowInsets.ime.getBottom(density) > 0
    return callBarLayoutFor(currentWindowWidthClass(), windowHeight, imeOpen)
}

/**
 * The call bar docked at the bottom of the lesson (`lesson-call.md` section 2): the live bar, the Error strip and the
 * Ended strip. Stateless: [ui] says what to draw, the levels feed the waveform without recomposing. The caller adds
 * the keyboard inset and the slide; the fill extends under the navigation bar and the content stays above it.
 */
@Composable
fun CallBar(
    ui: CallBarUi,
    onToggleMute: (muted: Boolean) -> Unit,
    onEnd: () -> Unit,
    onRetry: () -> Unit,
    onRecall: () -> Unit,
    onClose: () -> Unit,
    teacherLevel: StateFlow<Float>,
    learnerLevel: StateFlow<Float>,
    modifier: Modifier = Modifier,
    layout: CallBarLayout = rememberCallBarLayout(),
) {
    val colors = TeachTheme.colors
    val fill = if (ui.mode == CallBarMode.Error) colors.warningSoft else colors.surfaceRaised
    val line = colors.line
    val hairline = TeachTheme.stroke.hairline
    val margin = screenMargin()
    val description = stringResource(R.string.call_bar_a11y)
    Box(
        modifier
            .fillMaxWidth()
            .testTag(CallBarTags.BAR)
            .raisedShadow(RectangleShape)
            .background(fill)
            .drawBehind { drawLine(line, Offset.Zero, Offset(size.width, 0f), hairline.toPx()) }
            .navigationBarsPadding()
            .padding(horizontal = margin),
        contentAlignment = Alignment.TopCenter,
    ) {
        Box(
            Modifier
                .widthIn(max = CALL_BAR_CONTENT_MAX_WIDTH)
                .fillMaxWidth(),
        ) {
            when (ui.mode) {
                CallBarMode.Live ->
                    LiveBar(ui, layout, onToggleMute, onEnd, teacherLevel, learnerLevel)
                CallBarMode.Error -> ErrorStrip(ui, layout, onRetry, onClose)
                CallBarMode.Ended -> EndedStrip(ui, layout, onRecall, onClose)
            }
        }
    }
}

@Composable
private fun LiveBar(
    ui: CallBarUi,
    layout: CallBarLayout,
    onToggleMute: (Boolean) -> Unit,
    onEnd: () -> Unit,
    teacherLevel: StateFlow<Float>,
    learnerLevel: StateFlow<Float>,
) {
    val spacing = TeachTheme.spacing
    val status = ui.status ?: CallBarStatus.Listening
    val indicatorSize = if (layout == CallBarLayout.Expanded) INDICATOR_EXPANDED else INDICATOR_COMPACT
    val indicator: @Composable () -> Unit = {
        CallIndicator(status, teacherLevel, learnerLevel, size = indicatorSize)
    }
    val controls: @Composable () -> Unit = {
        CallMuteButton(ui.micMuted, ui.micMutedByApp, onToggleMute)
    }
    when (layout) {
        CallBarLayout.Expanded ->
            Row(
                Modifier.fillMaxWidth().heightIn(min = EXPANDED_HEIGHT).padding(vertical = spacing.sm),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                indicator()
                Spacer(Modifier.width(spacing.xs))
                CallStatusText(status, TeachTheme.typography.ui.bodyL, Modifier.weight(1f))
                Spacer(Modifier.width(spacing.md))
                CallTime(ui)
                Spacer(Modifier.width(spacing.md))
                controls()
                Spacer(Modifier.width(spacing.md))
                CallEndButton(onEnd)
            }
        CallBarLayout.Compact ->
            Column(
                Modifier.fillMaxWidth().padding(vertical = spacing.xs),
                verticalArrangement = Arrangement.spacedBy(spacing.xxs),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    indicator()
                    Spacer(Modifier.width(spacing.xs))
                    CallStatusText(status, TeachTheme.typography.ui.body, Modifier.weight(1f))
                }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    CallTime(ui, Modifier.weight(1f))
                    controls()
                    Spacer(Modifier.width(spacing.xs))
                    CallEndButton(onEnd)
                }
            }
        CallBarLayout.Single ->
            Row(
                Modifier.fillMaxWidth().heightIn(min = SINGLE_ROW_HEIGHT).padding(vertical = spacing.xxs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                indicator()
                Spacer(Modifier.width(spacing.xs))
                CallTime(ui, Modifier.weight(1f))
                controls()
                Spacer(Modifier.width(spacing.xs))
                CallEndButton(onEnd)
            }
    }
}

/** The status text (`lesson-call.md` section 2.3): wraps, never truncated, not a live region. */
@Composable
private fun CallStatusText(
    status: CallBarStatus,
    style: androidx.compose.ui.text.TextStyle,
    modifier: Modifier = Modifier,
) {
    TeachText(
        text = callStatusText(status),
        modifier = modifier.testTag(CallBarTags.STATUS),
        style = style,
        color = TeachTheme.colors.ink,
    )
}

@Composable
internal fun callStatusText(status: CallBarStatus): String =
    stringResource(
        when (status) {
            CallBarStatus.Connecting -> R.string.call_status_connecting
            CallBarStatus.Error -> R.string.call_error_lost
            CallBarStatus.Paused -> R.string.call_status_paused
            CallBarStatus.PauseCheck -> R.string.call_status_pause_check
            CallBarStatus.Commenting -> R.string.call_status_commenting
            CallBarStatus.TeacherSpeaking -> R.string.call_status_teacher
            CallBarStatus.Muted -> R.string.call_status_muted
            CallBarStatus.LearnerSpeaking -> R.string.call_status_learner
            CallBarStatus.Listening -> R.string.call_status_listening
        },
    )

/**
 * Elapsed time and the limit (`lesson-call.md` section 6): «12:34 / 30:00», and from 25:00 the pill replaces the limit.
 * TalkBack reads a description that changes only at each full minute, so the node is not read every second.
 */
@Composable
private fun CallTime(
    ui: CallBarUi,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val style =
        TeachTheme.typography.ui.label
            .copy(fontFeatureSettings = "tnum")
    val elapsed = formatCallElapsed(ui.elapsedMillis)
    val speech = callTimeSpeech(ui.elapsedMillis, ui.maxDurationSeconds)
    val description =
        stringResource(
            R.string.call_time_a11y,
            pluralStringResource(R.plurals.call_time_minutes, speech.minutes, speech.minutes),
            pluralStringResource(R.plurals.call_time_minutes, speech.limitMinutes, speech.limitMinutes),
        )
    val pill =
        when (ui.limit) {
            CallLimitState.Normal -> null
            CallLimitState.NearLimit -> stringResource(R.string.call_limit_near)
            CallLimitState.LastMinute -> stringResource(R.string.call_limit_last)
        }
    Row(
        modifier.testTag(CallBarTags.TIME).clearAndSetSemantics { contentDescription = description },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        if (pill == null) {
            TeachText(
                stringResource(
                    R.string.call_time_with_limit,
                    elapsed,
                    formatCallElapsed(ui.maxDurationSeconds * 1000L),
                ),
                style = style,
                color = colors.ink,
            )
        } else {
            TeachText(elapsed, style = style, color = colors.ink)
            Box(
                Modifier
                    .background(colors.warningSoft, TeachTheme.shapes.full)
                    .padding(horizontal = TeachTheme.spacing.xs, vertical = TeachTheme.spacing.xxs),
            ) {
                TeachText(pill, style = TeachTheme.typography.ui.labelS, color = colors.warning)
            }
        }
    }
}
