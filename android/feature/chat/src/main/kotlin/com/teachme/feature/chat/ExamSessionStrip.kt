package com.teachme.feature.chat

import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.ChipVariant
import com.teachme.core.designsystem.components.DialogErrorPanel
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachConfirmDialog
import com.teachme.core.designsystem.components.TeachStatusChip
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.model.LlmKeyVariant
import com.teachme.core.ui.LlmKeyContext
import com.teachme.core.ui.LlmKeyNotice

/*
 * UI of the exam session in the chat (docs/design/screens/chat.md section 14): the strip above the list, the slot at the
 * end of the list, the abandon dialog and the polite announcements. Everything here is stateless; ChatPane owns the
 * dialog state and forwards the ViewModel's effects.
 */

internal val EXAM_BAR_MIN_HEIGHT = 48.dp
internal val EXAM_BAR_TOP_GAP = 12.dp

/** Gap above the slot when the list is empty (the slot is then the only item). */
internal val SESSION_NOTICE_TOP_GAP = 48.dp

/** Gap between the last message and the slot. */
internal val SESSION_NOTICE_GAP = 12.dp

internal const val EXAM_BAR_FADE_MS = 100

private const val LARGE_FONT = 1.3f

/** What the chat asks of its owner for the exam session. */
internal class ExamChatActions(
    /** Tap on "Abbandona": opens the confirmation dialog. */
    val onAbandon: () -> Unit = {},
    val onConfirmAbandon: () -> Unit = {},
    /** "Continua la diagnosi/verifica", scrim, Back. */
    val onDismissDialog: () -> Unit = {},
    /** "Riprova" of a failed preparation. */
    val onRetry: () -> Unit = {},
)

/** A polite announcement; [id] makes two equal texts distinct events. */
internal class ExamAnnouncement(
    val id: Int,
    val text: String,
)

/** Transient UI state of the exam owned by the screen: the dialog and the last announcement. */
internal data class ExamChatUi(
    val dialogOpen: Boolean = false,
    /** The abandon failed: the dialog stays open and shows its error panel. */
    val dialogError: Boolean = false,
    val announcement: ExamAnnouncement? = null,
)

/** True when the slot at the end of the list has something to draw (chat.md 14.3). */
internal val ExamSessionUi.hasNotice: Boolean
    get() = status != ExamStatus.Active || showFirstTurnHint

@StringRes
internal fun examChipRes(exam: ExamSessionUi): Int =
    when (exam.kind) {
        ExamKind.Diagnosis -> R.string.exam_chip_diagnosis
        ExamKind.BranchCheck ->
            if (exam.status == ExamStatus.Active) R.string.exam_chip_branch else R.string.exam_chip_branch_preparing
        ExamKind.FinalCheck ->
            if (exam.status == ExamStatus.Active) R.string.exam_chip_final else R.string.exam_chip_final_preparing
    }

/** The single polite announcement of an ended session (chat.md 14.6). */
@StringRes
internal fun examEndedRes(
    kind: ExamKind,
    reason: ExamEndReason,
): Int {
    val diagnosis = kind == ExamKind.Diagnosis
    return when (reason) {
        ExamEndReason.Finished ->
            if (diagnosis) R.string.exam_ended_finished_diagnosis else R.string.exam_ended_finished_assessment
        ExamEndReason.AbandonedByUser ->
            if (diagnosis) R.string.exam_ended_abandoned_diagnosis else R.string.exam_ended_abandoned_assessment
        ExamEndReason.Closed -> R.string.exam_ended_closed
    }
}

/** The strip above the list, with the fade of chat.md 14.2; it keeps drawing the last exam while it fades out. */
@Composable
internal fun ExamSessionStrip(
    exam: ExamSessionUi?,
    onAbandon: () -> Unit,
    abandonFocus: FocusRequester,
    modifier: Modifier = Modifier,
) {
    var last by remember { mutableStateOf(exam) }
    if (exam != null) last = exam
    val reduced = TeachTheme.reducedMotion
    AnimatedVisibility(
        visible = exam != null,
        modifier = modifier,
        enter =
            if (reduced) EnterTransition.None else fadeIn(tween(TeachTheme.motion.feedbackAppear.durationMs)),
        exit = if (reduced) ExitTransition.None else fadeOut(tween(EXAM_BAR_FADE_MS)),
    ) {
        last?.let { ExamSessionBar(it, onAbandon, abandonFocus, Modifier.padding(top = EXAM_BAR_TOP_GAP)) }
    }
}

/** Indicator chip and "Abbandona" (chat.md 14.2): no counters, no progress, nothing about the questions. */
@Composable
internal fun ExamSessionBar(
    exam: ExamSessionUi,
    onAbandon: () -> Unit,
    abandonFocus: FocusRequester,
    modifier: Modifier = Modifier,
) {
    val stacked = LocalDensity.current.fontScale > LARGE_FONT
    val chip: @Composable () -> Unit = {
        TeachStatusChip(
            stringResource(examChipRes(exam)),
            TeachIcons.Info,
            variant = ChipVariant.Info,
            // The chip is its own node: it is read as "Diagnosi in corso" before the button.
            mergeIntoParent = false,
        )
    }
    val label = stringResource(if (exam.abandoning) R.string.exam_abandon_loading else R.string.exam_abandon)
    val description =
        stringResource(
            if (exam.kind ==
                ExamKind.Diagnosis
            ) {
                R.string.exam_abandon_description_diagnosis
            } else {
                R.string.exam_abandon_description_assessment
            },
        )
    val button: @Composable (Modifier) -> Unit = { m ->
        TeachButton(
            label,
            onAbandon,
            m.focusRequester(abandonFocus),
            variant = ButtonVariant.QuietText,
            loading = exam.abandoning,
            contentDescription = description,
        )
    }
    if (stacked) {
        Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
            chip()
            button(Modifier.fillMaxWidth())
        }
    } else {
        Row(
            modifier.fillMaxWidth().heightIn(min = EXAM_BAR_MIN_HEIGHT),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            chip()
            button(Modifier)
        }
    }
}

/** The slot at the end of the list: first-turn hint, preparing panel, failure panel or key notice (chat.md 14.3-14.4). */
@Composable
internal fun SessionNotice(
    exam: ExamSessionUi,
    onRetry: () -> Unit,
    modifier: Modifier = Modifier,
) {
    when (exam.status) {
        ExamStatus.Active -> if (exam.showFirstTurnHint) FirstTurnHint(exam.kind, modifier)
        ExamStatus.Preparing ->
            TeachStatusPanel(
                StatusVariant.Progress,
                stringResource(
                    if (exam.kind ==
                        ExamKind.FinalCheck
                    ) {
                        R.string.exam_preparing_title_final
                    } else {
                        R.string.exam_preparing_title_branch
                    },
                ),
                modifier.fillMaxWidth(),
                body = stringResource(R.string.exam_preparing_body),
            )
        ExamStatus.PreparingFailed ->
            if (exam.keyVariant != null) {
                LlmKeyNotice(
                    exam.keyVariant,
                    LlmKeyContext.AssessmentPreparationJob,
                    exam.sessionId,
                    modifier.fillMaxWidth(),
                    // As the lesson job: "Riprova" is offered once a key has been saved (or the credit topped up).
                    onRetry = onRetry,
                    retrying = exam.retrying,
                )
            } else {
                TeachStatusPanel(
                    StatusVariant.Danger,
                    stringResource(R.string.exam_failed_title),
                    modifier.fillMaxWidth(),
                    body = stringResource(R.string.exam_failed_body),
                ) {
                    TeachButton(
                        stringResource(if (exam.retrying) R.string.exam_retry_loading else R.string.exam_retry),
                        onRetry,
                        variant = ButtonVariant.Secondary,
                        loading = exam.retrying,
                        leadingIcon = TeachIcons.RotateCcw,
                    )
                }
            }
    }
}

/** "Quando vuoi, cominciamo": plain text, no panel, no suggestion chips (chat.md 14.4). */
@Composable
private fun FirstTurnHint(
    kind: ExamKind,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        TeachText(stringResource(R.string.exam_hint_title), style = TeachTheme.typography.ui.title3)
        TeachText(
            stringResource(
                if (kind ==
                    ExamKind.Diagnosis
                ) {
                    R.string.exam_hint_body_diagnosis
                } else {
                    R.string.exam_hint_body_assessment
                },
            ),
            style = TeachTheme.typography.ui.bodyL,
        )
    }
}

/** Confirmation of "Abbandona" (chat.md 14.5). Confirm is a primary button, not destructive: nothing is deleted. */
@Composable
internal fun AbandonExamDialog(
    exam: ExamSessionUi,
    showError: Boolean,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    val diagnosis = exam.kind == ExamKind.Diagnosis
    val body =
        when {
            diagnosis -> R.string.exam_dialog_body_diagnosis
            exam.status == ExamStatus.Active -> R.string.exam_dialog_body_assessment
            else -> R.string.exam_dialog_body_assessment_preparing
        }
    TeachConfirmDialog(
        title =
            stringResource(
                if (diagnosis) R.string.exam_dialog_title_diagnosis else R.string.exam_dialog_title_assessment,
            ),
        body = stringResource(body),
        confirmLabel =
            stringResource(
                if (diagnosis) R.string.exam_dialog_confirm_diagnosis else R.string.exam_dialog_confirm_assessment,
            ),
        dismissLabel =
            stringResource(
                if (diagnosis) R.string.exam_dialog_keep_diagnosis else R.string.exam_dialog_keep_assessment,
            ),
        onConfirm = onConfirm,
        onDismiss = onDismiss,
        loading = exam.abandoning,
        loadingLabel = stringResource(R.string.exam_abandon_loading),
        error =
            if (showError) {
                DialogErrorPanel(
                    stringResource(R.string.exam_dialog_error_title),
                    stringResource(R.string.exam_dialog_error_body),
                )
            } else {
                null
            },
    )
}

/** Invisible, persistent polite live region (chat.md 14.7); the id makes two equal announcements distinct. */
@Composable
internal fun ExamAnnouncer(announcement: ExamAnnouncement) {
    key(announcement.id) {
        Box(
            Modifier.size(1.dp).semantics {
                liveRegion = LiveRegionMode.Polite
                contentDescription = announcement.text
            },
        )
    }
}

private fun previewExam(
    kind: ExamKind = ExamKind.Diagnosis,
    status: ExamStatus = ExamStatus.Active,
    hint: Boolean = false,
    abandoning: Boolean = false,
    keyVariant: LlmKeyVariant? = null,
) = ExamSessionUi("s", kind, status, abandoning, false, status == ExamStatus.Preparing, hint, keyVariant)

@Composable
private fun StripSamples() {
    Column(
        Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md),
    ) {
        val focus = remember { FocusRequester() }
        ExamSessionBar(previewExam(), {}, focus)
        ExamSessionBar(previewExam(ExamKind.FinalCheck, abandoning = true), {}, focus)
        ExamSessionBar(previewExam(ExamKind.BranchCheck, ExamStatus.Preparing), {}, focus)
        SessionNotice(previewExam(hint = true), {})
        SessionNotice(previewExam(ExamKind.FinalCheck, hint = true), {})
        SessionNotice(previewExam(ExamKind.FinalCheck, ExamStatus.Preparing), {})
        SessionNotice(previewExam(ExamKind.FinalCheck, ExamStatus.PreparingFailed), {})
        SessionNotice(
            previewExam(ExamKind.FinalCheck, ExamStatus.PreparingFailed, keyVariant = LlmKeyVariant.Missing),
            {},
        )
    }
}

@Preview(name = "Exam strip light", showBackground = true, widthDp = 600)
@Composable
private fun StripLightPreview() = TeachTheme(darkTheme = false) { StripSamples() }

@Preview(name = "Exam strip dark", showBackground = true, widthDp = 600)
@Composable
private fun StripDarkPreview() = TeachTheme(darkTheme = true) { StripSamples() }

@Preview(name = "Exam strip compact font 2.0", showBackground = true, widthDp = 360, fontScale = 2f)
@Composable
private fun StripLargePreview() = TeachTheme(darkTheme = false) { StripSamples() }

@Preview(name = "Abandon dialog diagnosis", showBackground = true, widthDp = 600, heightDp = 400)
@Composable
private fun DialogDiagnosisPreview() = TeachTheme(darkTheme = false) { AbandonExamDialog(previewExam(), false, {}, {}) }

@Preview(name = "Abandon dialog assessment error dark", showBackground = true, widthDp = 600, heightDp = 400)
@Composable
private fun DialogAssessmentErrorPreview() =
    TeachTheme(darkTheme = true) { AbandonExamDialog(previewExam(ExamKind.FinalCheck), true, {}, {}) }
