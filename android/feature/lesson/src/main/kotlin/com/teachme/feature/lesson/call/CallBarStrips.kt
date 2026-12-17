package com.teachme.feature.lesson.call

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachText
import com.teachme.feature.lesson.R

/**
 * The Error strip (`lesson-call.md` section 4): `warningSoft` fill, the error line in `warning`, «Riprova» (a new
 * call) and «Chiudi». No End call: there is nothing to end. No technical detail, no blame.
 */
@Composable
internal fun ErrorStrip(
    ui: CallBarUi,
    layout: CallBarLayout,
    onRetry: () -> Unit,
    onClose: () -> Unit,
) {
    val spacing = TeachTheme.spacing
    val warning = TeachTheme.colors.warning
    val message =
        stringResource(
            when (ui.error) {
                CallError.Unavailable, CallError.StartFailed -> R.string.call_error_start
                CallError.ConnectionLost, null -> R.string.call_error_lost
            },
        )
    val text: @Composable (Modifier) -> Unit = { modifier ->
        Row(
            modifier,
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(spacing.xs),
        ) {
            TeachIcon(TeachIcons.CloudOff, contentDescription = null, tint = warning)
            TeachText(
                message,
                Modifier.testTag(CallBarTags.STATUS),
                style = TeachTheme.typography.ui.body,
                color = warning,
            )
        }
    }
    val buttons: @Composable () -> Unit = {
        TeachButton(
            stringResource(R.string.call_retry),
            onRetry,
            Modifier.testTag(CallBarTags.RETRY),
            variant = ButtonVariant.Secondary,
        )
        TeachButton(
            stringResource(R.string.call_close),
            onClose,
            Modifier.testTag(CallBarTags.CLOSE),
            variant = ButtonVariant.Text,
        )
    }
    StripLayout(layout, text, buttons)
}

/**
 * The Ended strip (`lesson-call.md` section 4.1): the length of the call, the reason when it was not the learner's choice,
 * the fixed line about where evidence lives, «Richiama» and «Chiudi». Quiet: no score, no praise, no auto-dismiss.
 */
@Composable
internal fun EndedStrip(
    ui: CallBarUi,
    layout: CallBarLayout,
    onRecall: () -> Unit,
    onClose: () -> Unit,
) {
    val colors = TeachTheme.colors
    val type = TeachTheme.typography.ui
    val minutes = callEndedMinutes(ui)
    val title =
        when {
            minutes == null -> stringResource(R.string.call_ended_plain)
            minutes < 1 -> stringResource(R.string.call_ended_short)
            else -> stringResource(R.string.call_ended_minutes, minutes)
        }
    val reason =
        when (ui.endReason) {
            CallEndReason.TimeLimit -> R.string.call_ended_limit
            CallEndReason.Silence -> R.string.call_ended_silence
            CallEndReason.PausedTimeout -> R.string.call_ended_paused
            CallEndReason.LessonFinished -> R.string.call_ended_lesson_done
            CallEndReason.LearnerRequest, null -> null
        }
    val text: @Composable (Modifier) -> Unit = { modifier ->
        Column(modifier, verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
            TeachText(
                title,
                Modifier.testTag(CallBarTags.ENDED_TITLE),
                style = type.labelL,
                color = colors.ink,
            )
            if (reason != null) TeachText(stringResource(reason), style = type.body, color = colors.inkSoft)
            TeachText(stringResource(R.string.call_ended_evidence), style = type.bodyS, color = colors.inkSoft)
        }
    }
    val buttons: @Composable () -> Unit = {
        TeachButton(
            stringResource(R.string.call_recall),
            onRecall,
            Modifier.testTag(CallBarTags.RECALL),
            variant = ButtonVariant.Secondary,
        )
        TeachButton(
            stringResource(R.string.call_close),
            onClose,
            Modifier.testTag(CallBarTags.CLOSE),
            variant = ButtonVariant.Text,
        )
    }
    StripLayout(layout, text, buttons)
}

/** One row on expanded (text, then the buttons); text above and buttons below, at the end, otherwise. */
@Composable
private fun StripLayout(
    layout: CallBarLayout,
    text: @Composable (Modifier) -> Unit,
    buttons: @Composable () -> Unit,
) {
    val spacing = TeachTheme.spacing
    if (layout == CallBarLayout.Expanded) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = spacing.xxl).padding(vertical = spacing.sm),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(spacing.xs),
        ) {
            text(Modifier.weight(1f))
            buttons()
        }
    } else {
        Column(
            Modifier.fillMaxWidth().padding(vertical = spacing.xs),
            verticalArrangement = Arrangement.spacedBy(spacing.xxs),
        ) {
            text(Modifier.fillMaxWidth())
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(spacing.xs, Alignment.End),
            ) { buttons() }
        }
    }
}
