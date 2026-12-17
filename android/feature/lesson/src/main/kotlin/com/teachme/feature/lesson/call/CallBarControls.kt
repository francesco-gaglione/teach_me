package com.teachme.feature.lesson.call

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import com.teachme.core.designsystem.LocalIsDark
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.focusRing
import com.teachme.core.designsystem.components.rememberInteractionState
import com.teachme.core.designsystem.components.teachTween
import com.teachme.feature.lesson.R

/** Text and icon of End call over `danger` (`lesson-call.md` section 9): contrast 6.65 light, 7.71 dark. Not a token. */
private val CALL_END_INK_LIGHT = Color(0xFFFFFFFF)
private val CALL_END_INK_DARK = Color(0xFF690005)

/** Pressed End call: the red steps back, as other filled buttons darken. */
private const val END_PRESSED_ALPHA = 0.85f

/**
 * The mic switch (`lesson-call.md` section 8): a 48 x 48 dp toggle named «Microfono». Muted, by the learner or by the
 * app for the pause, it reads `warningSoft` with a `warning` border and the `mic-off` icon; the words say who muted.
 * [onToggle] gets the muted state the learner asks for.
 */
@Composable
internal fun CallMuteButton(
    muted: Boolean,
    mutedByApp: Boolean,
    onToggle: (muted: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val state = rememberInteractionState()
    val shape = TeachTheme.shapes.md
    val label = stringResource(R.string.call_mute_label)
    val stateText =
        stringResource(
            when {
                !muted -> R.string.call_mute_on
                mutedByApp -> R.string.call_mute_off_paused
                else -> R.string.call_mute_off
            },
        )
    val fill by animateColorAsState(
        when {
            state.pressed -> colors.surfacePressed
            muted -> colors.warningSoft
            else -> colors.surface
        },
        teachTween(TeachTheme.motion.press),
        label = "call-mute-fill",
    )
    val borderWidth = if (muted) TeachTheme.stroke.selected else TeachTheme.stroke.control
    val borderColor = if (muted) colors.warning else colors.border
    Box(
        modifier
            .size(TeachTheme.layout.minTouchTarget)
            .testTag(CallBarTags.MUTE)
            // Outside the toggle, so these win over the generic On/Off the toggle reports.
            .semantics {
                contentDescription = label
                stateDescription = stateText
            }.focusRing(state.focused, shape)
            .background(fill, shape)
            .border(borderWidth, borderColor, shape)
            .toggleable(
                value = !muted,
                interactionSource = state.source,
                indication = null,
                role = Role.Switch,
                onValueChange = { micOn -> onToggle(!micOn) },
            ),
        contentAlignment = Alignment.Center,
    ) {
        TeachIcon(
            icon = if (muted) TeachIcons.MicOff else TeachIcons.Mic,
            contentDescription = null,
            tint = if (muted) colors.warning else colors.ink,
        )
    }
}

/**
 * End call (`lesson-call.md` section 9): the one sanctioned red action. Icon and «Termina», 48 dp high, no
 * confirmation. The accessible name starts with the visible label (WCAG 2.5.3).
 */
@Composable
internal fun CallEndButton(
    onEnd: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val state = rememberInteractionState()
    val shape = TeachTheme.shapes.md
    val ink = if (LocalIsDark.current) CALL_END_INK_DARK else CALL_END_INK_LIGHT
    val name = stringResource(R.string.call_end_a11y)
    val fill by animateColorAsState(
        if (state.pressed) colors.danger.copy(alpha = END_PRESSED_ALPHA) else colors.danger,
        teachTween(TeachTheme.motion.press),
        label = "call-end-fill",
    )
    Row(
        modifier
            .testTag(CallBarTags.END)
            .semantics(mergeDescendants = true) { contentDescription = name }
            .focusRing(state.focused, shape)
            .background(fill, shape)
            .heightIn(min = TeachTheme.layout.controlHeight)
            .widthIn(min = TeachTheme.layout.minTouchTarget)
            .clickable(
                interactionSource = state.source,
                indication = null,
                role = Role.Button,
                onClick = onEnd,
            ).padding(horizontal = TeachTheme.spacing.sm),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs, Alignment.CenterHorizontally),
    ) {
        TeachIcon(
            TeachIcons.PhoneOff,
            contentDescription = null,
            tint = ink,
            size = TeachTheme.layout.iconSizeSmall,
        )
        TeachText(stringResource(R.string.call_end), style = TeachTheme.typography.ui.labelL, color = ink)
    }
}
