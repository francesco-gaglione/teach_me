package com.teachme.feature.lesson.call

import androidx.annotation.DrawableRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachSpinner
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.sample
import kotlin.math.abs

/** Bars of the waveform (`lesson-call.md` section 3.1). */
private const val WAVE_BARS = 5

/** The waveform is redrawn from a new level at most this often: about 15 fps, not a 60 fps animation. */
private const val LEVEL_SAMPLE_MS = 66L

/** How far a sampled level pulls the drawn level: smooths the jumps between two samples. */
private const val LEVEL_SMOOTHING = 0.6f

/** Distance to the target under which the smoothed level snaps to it. */
private const val LEVEL_SNAP = 0.01f

/** Relative height of each bar, symmetric around the middle one so the shape reads as a voice. */
private val BAR_PROFILE = floatArrayOf(0.55f, 0.8f, 1f, 0.8f, 0.55f)

private val BAR_WIDTH = 4.dp
private val BAR_GAP = 3.dp
private val BAR_MIN_HEIGHT = 4.dp
private val WAVE_MAX_EXPANDED = 32.dp
private val WAVE_MAX_COMPACT = 26.dp
private val RING_STROKE = 2.dp

/** Size of the indicator box: 48 dp on the expanded bar, 40 dp otherwise (`lesson-call.md` section 2.3). */
internal val INDICATOR_EXPANDED = 48.dp
internal val INDICATOR_COMPACT = 40.dp

/**
 * The speaking indicator (`lesson-call.md` section 3): decorative to TalkBack, the state is in the status text. A
 * waveform for the teacher (on an `accentSoft` disc) and the learner (in a `knowledgeSoft` ring), a spinner while
 * connecting, static glyphs for the other states. With reduced motion nothing moves: a glyph replaces the waveform.
 */
@Composable
internal fun CallIndicator(
    status: CallBarStatus,
    teacherLevel: StateFlow<Float>,
    learnerLevel: StateFlow<Float>,
    modifier: Modifier = Modifier,
    size: Dp = INDICATOR_EXPANDED,
) {
    val colors = TeachTheme.colors
    val reduced = TeachTheme.reducedMotion
    val waveMax = if (size >= INDICATOR_EXPANDED) WAVE_MAX_EXPANDED else WAVE_MAX_COMPACT
    Box(modifier.size(size).clearAndSetSemantics { }, contentAlignment = Alignment.Center) {
        when (status) {
            CallBarStatus.Connecting ->
                if (reduced) {
                    Glyph(TeachIcons.Loader, colors.accent)
                } else {
                    TeachSpinner(color = colors.accent)
                }
            CallBarStatus.Error -> Glyph(TeachIcons.CloudOff, colors.warning)
            CallBarStatus.Paused -> Glyph(TeachIcons.Pause, colors.inkSoft)
            CallBarStatus.Muted -> Disc(colors.surfaceSunken) { Glyph(TeachIcons.MicOff, colors.inkSoft) }
            CallBarStatus.TeacherSpeaking, CallBarStatus.PauseCheck ->
                Disc(colors.accentSoft) {
                    if (reduced) {
                        Glyph(TeachIcons.Volume2, colors.accent)
                    } else {
                        Waveform(teacherLevel, colors.accent, waveMax, active = true)
                    }
                }
            CallBarStatus.LearnerSpeaking ->
                Ring(colors.knowledgeSoft) {
                    if (reduced) {
                        Glyph(TeachIcons.Mic, colors.knowledge)
                    } else {
                        Waveform(learnerLevel, colors.knowledge, waveMax, active = true)
                    }
                }
            // The teacher is about to speak: the teacher's disc with frozen bars, no spinner (section 5.7).
            CallBarStatus.Commenting ->
                Disc(colors.accentSoft) { Waveform(teacherLevel, colors.accent, waveMax, active = false) }
            CallBarStatus.Listening -> Waveform(teacherLevel, colors.inkMuted, waveMax, active = false)
        }
    }
}

@Composable
private fun Glyph(
    @DrawableRes icon: Int,
    tint: Color,
) {
    TeachIcon(icon, contentDescription = null, tint = tint)
}

@Composable
private fun Disc(
    fill: Color,
    content: @Composable () -> Unit,
) {
    Box(Modifier.fillMaxSize().background(fill, TeachTheme.shapes.full), contentAlignment = Alignment.Center) {
        content()
    }
}

@Composable
private fun Ring(
    color: Color,
    content: @Composable () -> Unit,
) {
    Box(
        Modifier.fillMaxSize().border(RING_STROKE, color, TeachTheme.shapes.full),
        contentAlignment = Alignment.Center,
    ) { content() }
}

/**
 * Five bars around the center line. The level is read in the draw phase only ([State] read inside the Canvas), so a new
 * sample redraws and does not recompose. An [active] waveform follows the level; a frozen one rests at the minimum.
 */
@Composable
private fun Waveform(
    source: StateFlow<Float>,
    color: Color,
    maxHeight: Dp,
    active: Boolean,
) {
    val level = rememberSampledLevel(source, active)
    Canvas(Modifier.size(width = BAR_WIDTH * WAVE_BARS + BAR_GAP * (WAVE_BARS - 1), height = maxHeight)) {
        drawBars(color, BAR_MIN_HEIGHT.toPx(), maxHeight.toPx(), level.value)
    }
}

private fun DrawScope.drawBars(
    color: Color,
    minHeight: Float,
    maxHeight: Float,
    level: Float,
) {
    val barWidth = BAR_WIDTH.toPx()
    val gap = BAR_GAP.toPx()
    val radius = CornerRadius(barWidth / 2)
    for (i in 0 until WAVE_BARS) {
        val height = minHeight + (maxHeight - minHeight) * (level * BAR_PROFILE[i]).coerceIn(0f, 1f)
        drawRoundRect(
            color = color,
            topLeft = Offset(i * (barWidth + gap), (size.height - height) / 2),
            size = Size(barWidth, height),
            cornerRadius = radius,
        )
    }
}

/** The smoothed level of [source], updated at most every [LEVEL_SAMPLE_MS]; 0 while not [active]. */
@OptIn(FlowPreview::class)
@Composable
private fun rememberSampledLevel(
    source: StateFlow<Float>,
    active: Boolean,
): State<Float> {
    val level = remember(source) { mutableFloatStateOf(0f) }
    LaunchedEffect(source, active) {
        level.floatValue = 0f
        if (!active) return@LaunchedEffect
        var smoothed = 0f
        // The sampled flow only emits when the value changes: a frame loop (only while away from the target) finishes
        // the approach to a constant level, so the bars come back to the minimum on silence.
        source.sample(LEVEL_SAMPLE_MS).collectLatest { sample ->
            val target = sample.coerceIn(0f, 1f)
            while (smoothed != target) {
                smoothed += (target - smoothed) * LEVEL_SMOOTHING
                if (abs(target - smoothed) < LEVEL_SNAP) smoothed = target
                level.floatValue = smoothed
                if (smoothed != target) withFrameMillis { }
            }
        }
    }
    return level
}
