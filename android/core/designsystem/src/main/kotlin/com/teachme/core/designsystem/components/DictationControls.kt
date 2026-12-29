package com.teachme.core.designsystem.components

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.R
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme

/** What the microphone of a field looks like (dictation.md section 2). */
enum class DictationButtonState {
    /** Quiet `mic`: tap to start. */
    Idle,

    /** `square` in an accent circle: tap to stop and insert. */
    Recording,

    /** Disabled and busy: the server is working. */
    Transcribing,

    /** Disabled: another field records or transcribes. */
    BusyElsewhere,

    /** Disabled: a voice call is running. */
    CallActive,
}

private val CIRCLE = 40.dp
private val METER_BAR_WIDTH = 4.dp
private val METER_BAR_MIN = 4.dp
private val METER_BAR_MAX = 20.dp
private val METER_WEIGHTS = floatArrayOf(0.5f, 0.8f, 1f, 0.8f, 0.5f)
private val DOT = 8.dp

/**
 * Microphone of a free-text field (dictation.md section 1): 48 dp target, 40 dp circle, the change to recording is of
 * shape (`square`), not only of colour. Stateless: the host maps the controller state to [state]. The haptic cues
 * follow the dictation state, not the tap (see `rememberDictationField`); nothing is spoken while recording (the
 * microphone would hear it).
 */
@Composable
fun DictationButton(
    state: DictationButtonState,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val interaction = rememberInteractionState()
    val enabled = state == DictationButtonState.Idle || state == DictationButtonState.Recording
    val recording = state == DictationButtonState.Recording
    // Disabled by a call it stays tappable, so that the host can say why.
    val tappable = enabled || state == DictationButtonState.CallActive
    val name = stringResource(if (recording) R.string.teach_dictation_stop else R.string.teach_dictation_idle)
    val stateText =
        when (state) {
            DictationButtonState.Idle -> null
            DictationButtonState.Recording -> stringResource(R.string.teach_dictation_state_recording)
            DictationButtonState.Transcribing -> stringResource(R.string.teach_dictation_state_transcribing)
            DictationButtonState.BusyElsewhere -> stringResource(R.string.teach_dictation_state_busy_elsewhere)
            DictationButtonState.CallActive -> stringResource(R.string.teach_dictation_state_call)
        }
    val target = TeachTheme.layout.minTouchTarget
    Box(
        modifier =
            modifier
                .sizeIn(minWidth = target, minHeight = target)
                .semantics {
                    contentDescription = name
                    if (stateText != null) stateDescription = stateText
                    if (!enabled) disabled()
                }.clickable(
                    interactionSource = interaction.source,
                    indication = null,
                    enabled = tappable,
                    role = Role.Button,
                    onClick = onClick,
                ),
        contentAlignment = Alignment.Center,
    ) {
        val circle =
            Modifier
                .size(CIRCLE)
                .focusRing(interaction.focused, TeachTheme.shapes.full)
                .let {
                    when {
                        recording ->
                            it
                                .background(colors.accentSoft, TeachTheme.shapes.full)
                                .border(TeachTheme.stroke.selected, colors.accent, TeachTheme.shapes.full)
                        interaction.pressed && enabled -> it.background(colors.surfacePressed, TeachTheme.shapes.full)
                        else -> it
                    }
                }
        Box(circle, contentAlignment = Alignment.Center) {
            if (recording) {
                TeachIcon(
                    TeachIcons.Square,
                    contentDescription = null,
                    tint = colors.accent,
                    size = TeachTheme.layout.iconSizeSmall,
                )
            } else {
                TeachIcon(
                    TeachIcons.Mic,
                    contentDescription = null,
                    tint = if (enabled) colors.inkSoft else colors.disabledInk,
                )
            }
        }
    }
}

/** "m:ss" for the timer: 83 -> "1:23". */
fun formatDictationClock(totalSeconds: Int): String {
    val s = totalSeconds.coerceAtLeast(0)
    return "${s / 60}:${(s % 60).toString().padStart(2, '0')}"
}

/**
 * Strip under the field while recording (dictation.md section 3): level meter (a still dot with reduced motion), the
 * words "Sto registrando" with the timer, "Restano N s" from [remainingSeconds] on, the silence hint, and "Annulla".
 * No live region: nothing may be spoken while the microphone is open. At large font sizes "Annulla" goes below the text.
 */
@Composable
fun DictationRecordingStrip(
    elapsedMs: Long,
    level: Float,
    silent: Boolean,
    remainingSeconds: Int?,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
    maxSeconds: Int = DEFAULT_MAX_SECONDS,
) {
    val colors = TeachTheme.colors
    val elapsedSeconds = (elapsedMs / MILLIS_PER_SECOND).toInt()
    val clock = formatDictationClock(elapsedSeconds)
    val description = stringResource(R.string.teach_dictation_strip_description, clock, maxSeconds / SECONDS_PER_MINUTE)
    val stacked = LocalDensity.current.fontScale > LARGE_FONT_SCALE
    val status: @Composable (Modifier) -> Unit = { m ->
        Row(
            m.semantics(mergeDescendants = true) { contentDescription = description },
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            when {
                silent -> TeachIcon(TeachIcons.Info, null, tint = colors.info, size = SMALL_ICON)
                remainingSeconds != null -> TeachIcon(TeachIcons.Clock, null, tint = colors.ink, size = SMALL_ICON)
                else -> LevelMeter(level)
            }
            val text =
                when {
                    silent -> stringResource(R.string.teach_dictation_silence)
                    remainingSeconds != null -> stringResource(R.string.teach_dictation_remaining, remainingSeconds)
                    else ->
                        stringResource(R.string.teach_dictation_recording) + " · " +
                            stringResource(R.string.teach_dictation_time, clock, formatDictationClock(maxSeconds))
                }
            TeachText(
                text,
                style =
                    TeachTheme.typography.ui.label
                        .copy(fontFeatureSettings = "tnum"),
                color = colors.ink,
                modifier = Modifier.weight(1f, fill = false),
                overflow = TextOverflow.Visible,
            )
        }
    }
    StripLayout(stacked, modifier, status) {
        TeachButton(
            stringResource(R.string.teach_dictation_cancel),
            onCancel,
            variant = ButtonVariant.Text,
        )
    }
}

/** Strip under the field while the server works (dictation.md section 4). [slow] after 8 s. */
@Composable
fun DictationTranscribingStrip(
    slow: Boolean,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val stacked = LocalDensity.current.fontScale > LARGE_FONT_SCALE
    val label = stringResource(R.string.teach_dictation_state_transcribing)
    val status: @Composable (Modifier) -> Unit = { m ->
        Row(
            m.semantics(mergeDescendants = true) { contentDescription = label },
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TeachSpinner()
            TeachText(
                stringResource(
                    if (slow) R.string.teach_dictation_transcribing_slow else R.string.teach_dictation_transcribing,
                ),
                style = TeachTheme.typography.ui.label,
                color = TeachTheme.colors.ink,
            )
        }
    }
    StripLayout(stacked, modifier, status) {
        TeachButton(stringResource(R.string.teach_dictation_cancel), onCancel, variant = ButtonVariant.Text)
    }
}

@Composable
private fun StripLayout(
    stacked: Boolean,
    modifier: Modifier,
    status: @Composable (Modifier) -> Unit,
    action: @Composable () -> Unit,
) {
    val outer =
        modifier
            .fillMaxWidth()
            .heightIn(min = TeachTheme.layout.minTouchTarget)
            .padding(top = TeachTheme.spacing.xxs)
    if (stacked) {
        Column(outer, verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
            status(Modifier.heightIn(min = TeachTheme.layout.minTouchTarget))
            action()
        }
    } else {
        Row(outer, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            status(Modifier.weight(1f))
            action()
        }
    }
}

/** Five bars that follow the input level, or one still dot with reduced motion. */
@Composable
private fun LevelMeter(level: Float) {
    val color = TeachTheme.colors.accent
    if (TeachTheme.reducedMotion) {
        Box(Modifier.size(DOT).background(color, TeachTheme.shapes.full))
        return
    }
    val animated by animateFloatAsState(
        targetValue = level.coerceIn(0f, 1f),
        animationSpec = tween(TeachTheme.motion.fastMs),
        label = "dictation-level",
    )
    val gap = TeachTheme.spacing.xxs
    val width = METER_BAR_WIDTH * METER_WEIGHTS.size + gap * (METER_WEIGHTS.size - 1)
    Canvas(Modifier.size(width, METER_BAR_MAX)) {
        val barWidth = METER_BAR_WIDTH.toPx()
        val step = barWidth + gap.toPx()
        METER_WEIGHTS.forEachIndexed { i, weight ->
            val h = METER_BAR_MIN.toPx() + (METER_BAR_MAX - METER_BAR_MIN).toPx() * animated * weight
            drawRoundRect(
                color = color,
                topLeft = Offset(i * step, (size.height - h) / 2),
                size = Size(barWidth, h),
                cornerRadius = CornerRadius(barWidth / 2),
            )
        }
    }
}

private const val DEFAULT_MAX_SECONDS = 120
private const val MILLIS_PER_SECOND = 1000L
private const val SECONDS_PER_MINUTE = 60
private val SMALL_ICON = 16.dp

@Composable
private fun DictationSample() {
    Column(
        Modifier.background(TeachTheme.colors.surface).padding(TeachTheme.spacing.md),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md)) {
            DictationButton(DictationButtonState.Idle, {})
            DictationButton(DictationButtonState.Recording, {})
            DictationButton(DictationButtonState.Transcribing, {})
            DictationButton(DictationButtonState.BusyElsewhere, {})
        }
        DictationRecordingStrip(23_000, 0.6f, silent = false, remainingSeconds = null, onCancel = {})
        DictationRecordingStrip(110_000, 0.4f, silent = false, remainingSeconds = 10, onCancel = {})
        DictationRecordingStrip(8_000, 0f, silent = true, remainingSeconds = null, onCancel = {})
        DictationTranscribingStrip(slow = false, onCancel = {})
        DictationTranscribingStrip(slow = true, onCancel = {})
    }
}

@Preview(name = "Dictation light", showBackground = true, widthDp = 420)
@Composable
private fun DictationLightPreview() = TeachTheme(darkTheme = false) { DictationSample() }

@Preview(name = "Dictation dark", showBackground = true, widthDp = 420)
@Composable
private fun DictationDarkPreview() = TeachTheme(darkTheme = true) { DictationSample() }

@Preview(name = "Dictation narrow", showBackground = true, widthDp = 240, fontScale = 2f)
@Composable
private fun DictationLargeFontPreview() = TeachTheme(darkTheme = false) { DictationSample() }
