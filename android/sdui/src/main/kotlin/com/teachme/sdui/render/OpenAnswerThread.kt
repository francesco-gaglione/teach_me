package com.teachme.sdui.render

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.focusRing
import com.teachme.core.designsystem.components.rememberInteractionState
import com.teachme.core.designsystem.components.rememberTextFieldValue
import com.teachme.core.ui.dictationBusy
import com.teachme.sdui.R
import com.teachme.sdui.inline.InlineText
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.OpenTurn
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.model.OpenAnswer

private val TurnRowMinHeight = 48.dp
private val FollowUpDividerMargin = 16.dp
private val TurnGap = 12.dp

/**
 * An `open_answer` in the socratic follow-up loop, from the first follow-up on (open_answer.md section S2): the original
 * question stays on top, earlier turns are collapsed rows, the last turn is open, and under it comes the follow-up with a
 * fresh field, the explanation of the fourth error, or the closing state. The loop's number is never shown.
 */
@Composable
internal fun OpenAnswerThread(
    block: OpenAnswer,
    state: ExerciseState,
    update: ((ExerciseState) -> ExerciseState) -> Unit,
    question: String,
    onSubmit: () -> Unit,
) {
    QuestionAndInstruction(block.question, null, block.lang)
    state.turns.forEach { TurnRow(block, it) }
    OpenAnswerResult(block, state, question, thread = true)
    if (state.awaitingFollowUp) FollowUp(block, state, update, onSubmit)
}

/** An earlier, graded turn: one 48 dp row that opens to the answer and the feedback it got (S2.2). */
@Composable
private fun TurnRow(
    block: OpenAnswer,
    turn: OpenTurn,
) {
    var expanded by remember(block.id, turn.attemptNumber) { mutableStateOf(false) }
    val interaction = rememberInteractionState()
    val word = verdictWord(turn.outcome)
    val description =
        stringResource(if (expanded) R.string.sdui_open_turn_a11y_open else R.string.sdui_open_turn_a11y_closed, word)
    val clickLabel = stringResource(if (expanded) R.string.sdui_open_turn_hide else R.string.sdui_open_turn_show)
    Column(verticalArrangement = Arrangement.spacedBy(TurnGap)) {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = TurnRowMinHeight)
                // Reachable with Tab and visibly focused (open_answer.md S2.8): the same ring as every tappable card.
                .focusRing(interaction.focused, TeachTheme.shapes.sm)
                .clickable(
                    interactionSource = interaction.source,
                    indication = null,
                    role = Role.Button,
                    onClickLabel = clickLabel,
                ) { expanded = !expanded }
                .semantics(mergeDescendants = true) { contentDescription = description }
                .padding(horizontal = TeachTheme.spacing.md, vertical = TeachTheme.spacing.xs),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        ) {
            // The icon is not in the verdict colour on purpose: its shape and the word carry the meaning.
            TeachIcon(
                verdictIcon(turn.outcome),
                contentDescription = null,
                tint = TeachTheme.colors.inkSoft,
                size = TeachTheme.layout.iconSizeSmall,
            )
            TeachText(
                stringResource(R.string.sdui_open_turn_label, word),
                Modifier.weight(1f),
                style = TeachTheme.typography.ui.label,
                color = TeachTheme.colors.ink,
            )
            TeachIcon(
                if (expanded) TeachIcons.ChevronUp else TeachIcons.ChevronDown,
                contentDescription = null,
                tint = TeachTheme.colors.inkSoft,
                size = TeachTheme.layout.iconSizeSmall,
            )
        }
        if (expanded) {
            YourAnswer(turn.answer)
            TeachStatusPanel(statusVariant(turn.outcome), word, announce = false) {
                InlineText(turn.feedback, TeachTheme.typography.ui.bodyL, interactive = false, lang = block.lang)
            }
        }
    }
}

/**
 * The narrower question under a hairline, with a new empty field (S2.1). It is drawn unlocked even in a section the learner
 * already passed (a late follow-up, S2.4); only a closed lesson turns it into plain text (S2.3, state L9).
 */
@Composable
private fun FollowUp(
    block: OpenAnswer,
    state: ExerciseState,
    update: ((ExerciseState) -> ExerciseState) -> Unit,
    onSubmit: () -> Unit,
) {
    val env = LocalSdui.current
    val followUp = state.followUp.orEmpty()
    val draft =
        rememberTextFieldValue(
            state.texts[ExerciseReducers.FOLLOW_UP_KEY].orEmpty(),
            "${block.id}#${state.openAttempt + 1}",
        )
    val entry = env.anchors.entry(block.id)
    val questionLine =
        with(LocalDensity.current) {
            TeachTheme.typography.reading.question.lineHeight
                .toPx()
        }
    Column(
        Modifier.onGloballyPositioned {
            entry.turn = it
            entry.lineHeight = questionLine
        },
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
    ) {
        Box(
            Modifier
                .fillMaxWidth()
                .padding(vertical = FollowUpDividerMargin)
                .height(TeachTheme.stroke.hairline)
                .background(TeachTheme.colors.line),
        )
        Row(
            Modifier.semantics(mergeDescendants = true) { heading() },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        ) {
            TeachIcon(
                TeachIcons.CornerDownRight,
                contentDescription = null,
                tint = TeachTheme.colors.inkSoft,
                size = TeachTheme.layout.iconSizeSmall,
            )
            TeachText(
                stringResource(R.string.sdui_open_followup_eyebrow),
                style = TeachTheme.typography.ui.label,
                color = TeachTheme.colors.inkSoft,
            )
        }
        // Inline markdown with no tappable term: a definition would be a cue (S2.1).
        InlineText(followUp, TeachTheme.typography.reading.question, interactive = false, lang = block.lang)
        if (env.readOnly) {
            TeachText(
                stringResource(R.string.sdui_exercise_closed),
                style = TeachTheme.typography.ui.body,
                color = TeachTheme.colors.inkSoft,
            )
        } else {
            TeachText(
                stringResource(R.string.sdui_open_instruction),
                style = TeachTheme.typography.ui.body,
                color = TeachTheme.colors.inkSoft,
            )
            AnswerInput(
                field = draft,
                dictationId = openAnswerDictationId(block.id),
                maxChars = block.maxChars,
                locked = false,
                subject = plain(followUp),
                descriptionRes = R.plurals.sdui_open_followup_a11y,
                showCounter = true,
                onText = { text -> update { ExerciseReducers.setFollowUpDraft(it, text, block.maxChars) } },
                // Tapping into the field with the keyboard open: the list brings the follow-up into the free part (S2.6).
                onFocused = { env.anchors.onFieldFocused(block.id, 0, true) },
                onPlaced = { entry.fieldBox = it },
            )
            PrimaryAction(
                label = stringResource(R.string.sdui_send),
                enabled = ExerciseReducers.canSubmitFollowUp(state) && !dictationBusy(openAnswerDictationId(block.id)),
                disabledReason = stringResource(R.string.sdui_open_reason),
                onClick = onSubmit,
            )
        }
    }
}

@Composable
private fun verdictWord(outcome: Outcome): String =
    stringResource(
        when (outcome) {
            Outcome.Correct -> R.string.sdui_open_correct
            Outcome.Partial -> R.string.sdui_open_partial
            Outcome.Incorrect -> R.string.sdui_open_incorrect
        },
    )

private fun verdictIcon(outcome: Outcome): Int =
    when (outcome) {
        Outcome.Correct -> TeachIcons.CheckCircle
        Outcome.Partial -> TeachIcons.MinusCircle
        Outcome.Incorrect -> TeachIcons.XCircle
    }

private fun statusVariant(outcome: Outcome): StatusVariant =
    when (outcome) {
        Outcome.Correct -> StatusVariant.Correct
        Outcome.Partial -> StatusVariant.Partial
        Outcome.Incorrect -> StatusVariant.Incorrect
    }
