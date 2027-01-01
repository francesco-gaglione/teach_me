package com.teachme.feature.lesson

import android.content.Context
import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.WindowWidthClass
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.CardVariant
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachCard
import com.teachme.core.designsystem.components.TeachErrorState
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachSpinner
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.focusRing
import com.teachme.core.designsystem.components.rememberInteractionState
import com.teachme.core.designsystem.currentWindowWidthClass
import com.teachme.core.model.LoadError
import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.StepVia
import com.teachme.core.ui.LlmBudgetPanel
import com.teachme.core.ui.LlmKeyContext
import com.teachme.core.ui.LlmKeyNotice
import com.teachme.core.ui.llmBudgetAvailability
import com.teachme.core.ui.rememberBudgetRenewed
import kotlinx.coroutines.delay
import java.time.Instant
import com.teachme.core.ui.R as UiR

/** Min height of a way of the choice, equal for both (next-step.md section 10). */
private val VIA_BUTTON_MIN_HEIGHT = 72.dp

/** The two ways are stacked below this inner width of the card. */
private val STACK_BELOW_WIDTH = 400.dp

private val NEXT_STEP_CARD_MIN_HEIGHT = 144.dp
private val VIA_BUTTON_PADDING_H = 16.dp
private val VIA_BUTTON_PADDING_V = 12.dp
private val VIA_ICON_SIZE = 20.dp
private val VIA_LAST_ICON_SIZE = 16.dp

/** Everything the next-step card can ask of its owner. */
@Immutable
class NextStepActions(
    /** A way of the step was chosen (the `POST start`, or opening the lesson of the step). */
    val onStart: (StepVia) -> Unit,
    val onRetryLoad: () -> Unit,
    /** "Guarda le abilità", "Vedi la mappa": the map of "Cosa sai". */
    val onOpenMap: () -> Unit,
    /** "Ripassa ora": the review of this Topic. */
    val onOpenReview: () -> Unit,
    /** "Impostazioni dell'argomento". */
    val onOpenSettings: () -> Unit,
    /** "Parla con il Tutor": the chat tab. */
    val onTalkToTutor: () -> Unit,
    /**
     * The learner just landed on this tab after confirming the skills and nothing is over it: the card takes TalkBack
     * focus on its title after [NEW_STEP_FOCUS_DELAY_MS] and announces "Nuovo passo: {titolo}." (socratic-flow.md 4.4).
     */
    val newStepFocus: Boolean = false,
    /** The focus move was done, or there was nothing to say for this step. */
    val onNewStepFocused: () -> Unit = {},
)

/** What [LessonsTab] needs to draw the guided flow instead of the card "Prossima lezione". */
@Immutable
class NextStepSlot(
    val state: NextStepUiState,
    val actions: NextStepActions,
)

/** The card of the single next step, its skeleton or its error (next-step.md sections 2-5). */
@Composable
fun NextStepCard(
    state: NextStepUiState,
    actions: NextStepActions,
    modifier: Modifier = Modifier,
) {
    val step = state.step
    when {
        state.noActiveSkills -> NoActiveSkillsCard(actions, modifier)
        step != null -> StepCard(step, state, actions, modifier)
        state.load is NextStepLoad.Failed -> NextStepError(state.load.error, actions.onRetryLoad, modifier)
        else -> NextStepSkeleton(modifier)
    }
}

@Composable
private fun NextStepSkeleton(modifier: Modifier) {
    val loading = stringResource(R.string.lessons_loading)
    Box(
        modifier
            .fillMaxWidth()
            .height(NEXT_STEP_CARD_MIN_HEIGHT)
            .background(TeachTheme.colors.surfaceSunken, TeachTheme.shapes.md)
            .semantics(mergeDescendants = true) { stateDescription = loading }
            .testTag("next-step-skeleton"),
    )
}

@Composable
private fun NextStepError(
    error: LoadError,
    onRetry: () -> Unit,
    modifier: Modifier,
) {
    TeachErrorState(
        title = stringResource(R.string.nextstep_error_title),
        body =
            stringResource(
                when (error) {
                    LoadError.Network, LoadError.Unauthorized -> UiR.string.ui_load_network_body
                    LoadError.Server -> UiR.string.ui_load_server_body
                },
            ),
        modifier = modifier.testTag("next-step-error"),
        primaryLabel = stringResource(R.string.lessons_retry),
        onPrimary = onRetry,
    )
}

@Composable
private fun NoActiveSkillsCard(
    actions: NextStepActions,
    modifier: Modifier,
) {
    TeachCard(modifier.fillMaxWidth().testTag("next-step-none"), CardVariant.Static) {
        Column(
            Modifier.fillMaxWidth().padding(stepCardPadding()),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        ) {
            TeachText(stringResource(R.string.nextstep_none_title), style = TeachTheme.typography.ui.title3)
            TeachText(
                stringResource(R.string.nextstep_none_body),
                style = TeachTheme.typography.ui.body,
                color = TeachTheme.colors.ink,
            )
            TeachButton(
                stringResource(R.string.nextstep_completed_map),
                actions.onOpenMap,
                variant = ButtonVariant.Text,
            )
        }
    }
}

@Composable
private fun stepCardPadding() =
    if (currentWindowWidthClass() == WindowWidthClass.Compact) TeachTheme.spacing.md else 20.dp

@Composable
private fun StepCard(
    step: NextStep,
    state: NextStepUiState,
    actions: NextStepActions,
    modifier: Modifier,
) {
    val row = rowOf(step)
    // Only the wait for the skill map has a job to follow.
    val generation = if (row == StepRow.SkillsGenerating) state.generation else GenerationJob.Active
    val titleFocus = remember { FocusRequester() }
    var titleFocusable by remember { mutableStateOf(false) }
    NewStepFocusEffect(row, step, state.branchName, generation, actions, titleFocus) { titleFocusable = true }
    val eyebrow = stringResource(R.string.nextstep_eyebrow)
    val colors = TeachTheme.colors
    TeachCard(
        modifier.fillMaxWidth().semantics { paneTitle = eyebrow }.testTag("next-step-card"),
        if (row.isStatic()) CardVariant.Static else CardVariant.Emphasis,
    ) {
        Column(
            Modifier.fillMaxWidth().padding(stepCardPadding()),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        ) {
            TeachText(eyebrow, style = TeachTheme.typography.ui.labelS, color = colors.ink)
            StepHeader(row, step, state, generation, titleFocus, titleFocusable)
            StepBody(row, step, state, generation, actions)
            GenerationAnnouncer(generation)
        }
    }
}

@Composable
private fun StepHeader(
    row: StepRow,
    step: NextStep,
    state: NextStepUiState,
    generation: GenerationJob,
    titleFocus: FocusRequester,
    titleFocusable: Boolean,
) {
    val colors = TeachTheme.colors
    val branch = state.branchName
    val title = stepTitle(row, step, branch, generation)
    val reason: String =
        if (!row.knowsReason(step)) {
            stringResource(R.string.nextstep_unknown_reason)
        } else {
            when (row) {
                StepRow.SkillsGenerating ->
                    stringResource(
                        when (generation) {
                            GenerationJob.Active -> R.string.nextstep_skills_generating_reason
                            GenerationJob.Stalled -> R.string.pathstep_stalled_body
                            GenerationJob.Failed -> R.string.pathstep_failed_body
                        },
                    )
                StepRow.ConfirmSkills -> stringResource(R.string.nextstep_confirm_reason)
                StepRow.Reviews -> {
                    val due = (step.dueCount ?: 0).coerceAtLeast(1)
                    pluralStringResource(R.plurals.nextstep_reviews_reason, due, due)
                }
                StepRow.Recheck -> stringResource(R.string.nextstep_recheck_reason)
                StepRow.LessonGenerating -> stringResource(R.string.lessons_preparing_footer)
                StepRow.Completed -> stringResource(R.string.nextstep_completed_reason)
                StepRow.Diagnostic -> stringResource(R.string.nextstep_diagnostic_reason)
                StepRow.Lesson ->
                    if (branch != null) {
                        stringResource(R.string.nextstep_lesson_reason_branch, branch)
                    } else {
                        stringResource(R.string.nextstep_lesson_reason)
                    }
                StepRow.BranchAssessment -> stringResource(R.string.nextstep_branch_assessment_reason)
                StepRow.Cooldown ->
                    step.availableAt?.let { stringResource(R.string.nextstep_cooldown_reason, formatAvailableAt(it)) }
                        ?: stringResource(R.string.nextstep_cooldown_reason_unknown)
                StepRow.FinalAssessment ->
                    stringResource(
                        if (state.flat) {
                            R.string.nextstep_final_reason_flat
                        } else {
                            R.string.nextstep_final_reason
                        },
                    )
                StepRow.FinalAssessmentRecheck -> stringResource(R.string.nextstep_final_recheck_reason)
                StepRow.Unknown -> stringResource(R.string.nextstep_unknown_reason)
            }
        }
    Row(
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val size = TeachTheme.layout.iconSizeSmall
        when (row) {
            StepRow.SkillsGenerating ->
                when (generation) {
                    GenerationJob.Active -> TeachSpinner(Modifier.testTag("next-step-spinner"), size = size)
                    GenerationJob.Stalled -> TeachIcon(TeachIcons.Info, null, tint = colors.inkSoft, size = size)
                    GenerationJob.Failed -> TeachIcon(TeachIcons.AlertCircle, null, tint = colors.danger, size = size)
                }
            StepRow.LessonGenerating -> TeachSpinner(size = size)
            StepRow.Cooldown -> TeachIcon(TeachIcons.Clock, null, tint = colors.inkSoft, size = size)
            StepRow.Completed -> TeachIcon(TeachIcons.CheckCircle, null, tint = colors.correct, size = size)
            else -> Unit
        }
        TeachText(
            title,
            Modifier
                .semantics { heading() }
                .focusRequester(titleFocus)
                .then(if (titleFocusable) Modifier.focusable() else Modifier)
                .testTag("next-step-title"),
            style = TeachTheme.typography.ui.title3,
            color = colors.ink,
        )
    }
    TeachText(
        reason,
        Modifier.testTag("next-step-reason"),
        style = TeachTheme.typography.ui.body,
        color = colors.ink,
    )
}

/**
 * One invisible polite node that says a change to a stalled or failed preparation, never the state the card opened with.
 */
@Composable
private fun GenerationAnnouncer(generation: GenerationJob) {
    var seen by remember { mutableStateOf(generation) }
    var announced by remember { mutableStateOf<GenerationJob?>(null) }
    var id by remember { mutableIntStateOf(0) }
    LaunchedEffect(generation) {
        if (generation != seen) {
            seen = generation
            announced = generation
            id++
        }
    }
    val text =
        when (announced) {
            GenerationJob.Stalled ->
                stringResource(R.string.pathstep_stalled_title) + ". " +
                    stringResource(R.string.pathstep_stalled_body)
            GenerationJob.Failed ->
                stringResource(R.string.pathstep_failed_title) + ". " +
                    stringResource(R.string.pathstep_failed_body)
            else -> return
        }
    key(id) {
        Box(
            Modifier.size(1.dp).testTag("next-step-announcer").semantics {
                liveRegion = LiveRegionMode.Polite
                contentDescription = text
            },
        )
    }
}

/** Wait before moving focus after the landing, so the card is drawn and read first (socratic-flow.md 8). */
internal const val NEW_STEP_FOCUS_DELAY_MS = 300L

/** Whether a screen reader is exploring by touch: the only case where the landing moves focus (nothing else moves). */
private fun screenReaderOn(context: Context): Boolean =
    (context.getSystemService(Context.ACCESSIBILITY_SERVICE) as? AccessibilityManager)?.isTouchExplorationEnabled ==
        true

/**
 * After the landing from "Conferma le abilità" (socratic-flow.md 4.4): once the card is drawn and no sheet is over it,
 * TalkBack focus goes to the title with the polite announcement "Nuovo passo: {titolo}." Not for a recheck. Without a
 * screen reader nothing moves. [onFocusable] makes the title focusable only now, so it is not an extra Tab stop before.
 */
@Composable
private fun NewStepFocusEffect(
    row: StepRow,
    step: NextStep,
    branch: String?,
    generation: GenerationJob,
    actions: NextStepActions,
    titleFocus: FocusRequester,
    onFocusable: () -> Unit,
) {
    if (!actions.newStepFocus) return
    val view = LocalView.current
    val said = stringResource(R.string.nextstep_announce_new, stepTitle(row, step, branch, generation))
    val saidNow = rememberUpdatedState(said)
    val handled = rememberUpdatedState(actions.onNewStepFocused)
    val makeFocusable = rememberUpdatedState(onFocusable)
    LaunchedEffect(row) {
        delay(NEW_STEP_FOCUS_DELAY_MS)
        if (row.announcesNewStep() && screenReaderOn(view.context)) {
            makeFocusable.value()
            withFrameNanos { }
            runCatching { titleFocus.requestFocus() }
            @Suppress("DEPRECATION")
            view.announceForAccessibility(saidNow.value)
        }
        handled.value()
    }
}

/** The title of the card for [row] (next-step.md section 3): also what "Nuovo passo: {titolo}." says. */
@Composable
private fun stepTitle(
    row: StepRow,
    step: NextStep,
    branch: String?,
    generation: GenerationJob,
): String =
    when (row) {
        StepRow.SkillsGenerating ->
            stringResource(
                when (generation) {
                    GenerationJob.Active -> R.string.nextstep_skills_generating_title
                    GenerationJob.Stalled -> R.string.pathstep_stalled_title
                    GenerationJob.Failed -> R.string.pathstep_failed_title
                },
            )
        StepRow.ConfirmSkills -> stringResource(R.string.nextstep_confirm_title)
        StepRow.Reviews -> stringResource(R.string.nextstep_reviews_title)
        StepRow.Recheck -> stringResource(R.string.nextstep_recheck_title)
        StepRow.LessonGenerating -> stringResource(R.string.nextstep_lesson_generating_title)
        StepRow.Completed -> stringResource(R.string.nextstep_completed_title)
        StepRow.Diagnostic ->
            if (branch != null) {
                stringResource(R.string.nextstep_diagnostic_title_branch, branch)
            } else {
                stringResource(R.string.nextstep_diagnostic_title)
            }
        StepRow.Lesson -> stringResource(R.string.nextstep_lesson_title)
        StepRow.BranchAssessment ->
            if (branch != null) {
                stringResource(R.string.nextstep_branch_assessment_title_branch, branch)
            } else {
                stringResource(R.string.nextstep_branch_assessment_title)
            }
        StepRow.Cooldown ->
            if (step.branchKey != null && branch != null) {
                stringResource(R.string.nextstep_branch_assessment_title_branch, branch)
            } else {
                stringResource(R.string.nextstep_cooldown_title)
            }
        StepRow.FinalAssessment, StepRow.FinalAssessmentRecheck -> stringResource(R.string.nextstep_final_title)
        StepRow.Unknown -> stringResource(R.string.nextstep_eyebrow)
    }

@Composable
private fun StepBody(
    row: StepRow,
    step: NextStep,
    state: NextStepUiState,
    generation: GenerationJob,
    actions: NextStepActions,
) {
    val colors = TeachTheme.colors
    val busy = state.starting != null
    val budgetWait = state.budgetResetAt != null && !rememberBudgetRenewed(state.budgetResetAt, announce = false)
    val budgetAvailability = state.budgetResetAt?.let { llmBudgetAvailability(it) }
    val canAct = !busy && !budgetWait
    val retryVia = state.lastVia
    state.keyNotice?.let {
        LlmKeyNotice(
            it.variant,
            LlmKeyContext.GenerateLesson,
            it.id,
            onRetry = retryVia?.let { via -> { actions.onStart(via) } },
            retrying = busy,
            again = it.again,
        )
    }
    state.budgetResetAt?.let { LlmBudgetPanel(it) }
    if (state.actionError != null) {
        TeachStatusPanel(
            StatusVariant.Danger,
            stringResource(R.string.lessons_start_network_error),
            Modifier.testTag("next-step-action-error"),
        )
        if (retryVia != null) {
            TeachButton(
                stringResource(R.string.lessons_retry),
                { actions.onStart(retryVia) },
                variant = ButtonVariant.Text,
                enabled = !busy,
            )
        }
    }
    when (row) {
        StepRow.ConfirmSkills ->
            TeachButton(
                stringResource(R.string.nextstep_confirm_action),
                actions.onOpenMap,
                Modifier.testTag("next-step-primary"),
            )
        StepRow.Reviews ->
            TeachButton(
                stringResource(R.string.nextstep_reviews_action),
                actions.onOpenReview,
                Modifier.testTag("next-step-primary"),
                leadingIcon = TeachIcons.Layers,
            )
        StepRow.Completed -> {
            TeachButton(
                stringResource(R.string.nextstep_completed_map),
                actions.onOpenMap,
                variant = ButtonVariant.Text,
            )
            TeachButton(
                stringResource(R.string.nextstep_completed_tutor),
                actions.onTalkToTutor,
                variant = ButtonVariant.Text,
            )
            TeachButton(
                stringResource(R.string.nextstep_settings),
                actions.onOpenSettings,
                variant = ButtonVariant.Text,
            )
        }
        // A preparation that never started is read again here; a failed one is retried from the map.
        StepRow.SkillsGenerating ->
            if (generation == GenerationJob.Stalled) {
                TeachButton(
                    stringResource(R.string.lessons_retry),
                    actions.onRetryLoad,
                    Modifier.testTag("next-step-primary"),
                    variant = ButtonVariant.Secondary,
                )
            }
        else -> StartActions(step, state, canAct, budgetAvailability, actions)
    }
    if (row.hasEscapeLine()) {
        TeachText(
            stringResource(R.string.nextstep_escape_line),
            style = TeachTheme.typography.ui.bodyS,
            color = colors.ink,
        )
        TeachButton(
            stringResource(R.string.nextstep_settings),
            actions.onOpenSettings,
            Modifier.testTag("next-step-escape"),
            variant = ButtonVariant.Text,
        )
    }
}

/** The buttons come from `via`, not from the `kind` (next-step.md section 3, rules). */
@Composable
private fun StartActions(
    step: NextStep,
    state: NextStepUiState,
    canAct: Boolean,
    disabledDescription: String?,
    actions: NextStepActions,
) {
    when (val shown = actionsOf(step)) {
        StepActions.None -> Unit
        is StepActions.Single -> {
            val tapped = state.starting == shown.via
            val label =
                when {
                    tapped -> stringResource(R.string.lessons_starting)
                    shown.via == StepVia.Chat -> stringResource(R.string.nextstep_go_to_chat)
                    shown.resumeLesson -> stringResource(R.string.lessons_resume)
                    else -> stringResource(R.string.lessons_generate)
                }
            TeachButton(
                label,
                { actions.onStart(shown.via) },
                Modifier.testTag("next-step-primary"),
                enabled = canAct,
                loading = tapped,
                leadingIcon =
                    when {
                        shown.via == StepVia.Chat -> TeachIcons.MessageCircle
                        shown.resumeLesson -> TeachIcons.ArrowRightCircle
                        else -> TeachIcons.Sparkles
                    },
                disabledStateDescription = disabledDescription,
            )
        }
        is StepActions.Choice -> ViaChoice(shown, state.starting, canAct, actions.onStart)
    }
}

/**
 * Chat or lesson for the steps that exist both ways (next-step.md section 4). Chat first, lesson second, always. With a
 * remembered choice there is one primary and a link to the other way; without one, two equal secondary buttons (a primary
 * would be an unintended cue).
 */
@Composable
internal fun ViaChoice(
    choice: StepActions.Choice,
    starting: StepVia?,
    enabled: Boolean,
    onStart: (StepVia) -> Unit,
) {
    val heading = stringResource(R.string.nextstep_via_heading)
    Column(
        Modifier.fillMaxWidth().semantics { paneTitle = heading },
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        TeachText(
            heading,
            Modifier.semantics { heading() },
            style = TeachTheme.typography.ui.label,
            color = TeachTheme.colors.ink,
        )
        val default = choice.defaultVia
        if (default != null) {
            ViaButton(default, choice.resumeLesson, primary = true, last = true, starting == default, enabled, onStart)
            val other = if (default == StepVia.Chat) StepVia.Lesson else StepVia.Chat
            TeachButton(
                stringResource(
                    when {
                        other == StepVia.Chat -> R.string.nextstep_via_change_chat
                        choice.resumeLesson -> R.string.nextstep_via_change_lesson_resume
                        else -> R.string.nextstep_via_change_lesson
                    },
                ),
                { onStart(other) },
                Modifier.testTag("next-step-via-change"),
                variant = ButtonVariant.Text,
                enabled = enabled,
            )
        } else {
            val stacked = LocalDensity.current.fontScale > STACK_ABOVE_FONT_SCALE
            BoxWithConstraints(Modifier.fillMaxWidth()) {
                if (stacked || maxWidth < STACK_BELOW_WIDTH) {
                    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm)) {
                        ViaButton(
                            StepVia.Chat,
                            false,
                            primary = false,
                            last = false,
                            starting == StepVia.Chat,
                            enabled,
                            onStart,
                        )
                        ViaButton(
                            StepVia.Lesson,
                            choice.resumeLesson,
                            primary = false,
                            last = false,
                            starting == StepVia.Lesson,
                            enabled,
                            onStart,
                        )
                    }
                } else {
                    Row(
                        Modifier.height(IntrinsicSize.Max),
                        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
                    ) {
                        ViaButton(
                            StepVia.Chat,
                            false,
                            primary = false,
                            last = false,
                            starting == StepVia.Chat,
                            enabled,
                            onStart,
                            Modifier.weight(1f),
                        )
                        ViaButton(
                            StepVia.Lesson,
                            choice.resumeLesson,
                            primary = false,
                            last = false,
                            starting == StepVia.Lesson,
                            enabled,
                            onStart,
                            Modifier.weight(1f),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ViaButton(
    via: StepVia,
    resume: Boolean,
    primary: Boolean,
    last: Boolean,
    loading: Boolean,
    enabled: Boolean,
    onStart: (StepVia) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val state = rememberInteractionState()
    val shape = TeachTheme.shapes.md
    val label =
        stringResource(
            when {
                via == StepVia.Chat -> R.string.nextstep_via_chat
                resume -> R.string.nextstep_via_lesson_resume
                else -> R.string.nextstep_via_lesson
            },
        )
    val hint =
        stringResource(if (via == StepVia.Chat) R.string.nextstep_via_chat_hint else R.string.nextstep_via_lesson_hint)
    val description =
        stringResource(
            if (last) R.string.nextstep_via_a11y_last else R.string.nextstep_via_a11y,
            label,
            hint.replaceFirstChar { it.lowercase() },
        )
    val busy = stringResource(R.string.lessons_starting)
    val inactive = !enabled || loading
    val fill =
        when {
            inactive && !loading -> colors.disabledFill
            state.pressed -> if (primary) colors.accentPressed else colors.surfacePressed
            primary -> colors.accent
            else -> colors.surface
        }
    val content =
        when {
            inactive && !loading -> colors.disabledInk
            primary -> colors.onAccent
            else -> colors.ink
        }
    Column(
        modifier
            .focusRing(state.focused, shape)
            .clip(shape)
            .background(fill, shape)
            .then(
                if (primary || inactive) {
                    Modifier
                } else {
                    Modifier.border(BorderStroke(TeachTheme.stroke.control, colors.border), shape)
                },
            ).semantics(mergeDescendants = true) {
                contentDescription = description
                if (!enabled) disabled()
                if (loading) stateDescription = busy
            }.clickable(
                interactionSource = state.source,
                indication = null,
                enabled = !inactive,
                role = Role.Button,
                onClick = { onStart(via) },
            ).heightIn(min = VIA_BUTTON_MIN_HEIGHT)
            .fillMaxWidth()
            .padding(horizontal = VIA_BUTTON_PADDING_H, vertical = VIA_BUTTON_PADDING_V)
            .testTag(if (via == StepVia.Chat) "next-step-via-chat" else "next-step-via-lesson"),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs),
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (loading) {
                TeachSpinner(color = content, size = VIA_ICON_SIZE)
            } else {
                TeachIcon(
                    if (via == StepVia.Chat) TeachIcons.MessageCircle else TeachIcons.ListChecks,
                    contentDescription = null,
                    tint = content,
                    size = VIA_ICON_SIZE,
                )
            }
            TeachText(
                if (loading) busy else label,
                style = TeachTheme.typography.ui.label,
                color = content,
            )
        }
        TeachText(hint, style = TeachTheme.typography.ui.body, color = content)
        if (last) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TeachIcon(TeachIcons.History, contentDescription = null, tint = content, size = VIA_LAST_ICON_SIZE)
                TeachText(
                    stringResource(R.string.nextstep_via_last),
                    style = TeachTheme.typography.ui.bodyS,
                    color = content,
                )
            }
        }
    }
}

// --- previews ----------------------------------------------------------------------------------------------------------

private fun sampleStep(
    kind: NextStepKind,
    reason: NextStepReason,
    via: List<StepVia> = emptyList(),
    defaultVia: StepVia? = null,
    dueCount: Int? = null,
    availableAt: Instant? = null,
    lessonId: String? = null,
) = NextStep(kind, reason, "basics", lessonId, null, availableAt, dueCount, via, defaultVia)

private val sampleActions = NextStepActions({}, {}, {}, {}, {}, {})

@Composable
private fun NextStepSample() {
    Column(
        Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md),
    ) {
        val both = listOf(StepVia.Chat, StepVia.Lesson)
        listOf(
            sampleStep(NextStepKind.Diagnostic, NextStepReason.BranchStart, both),
            sampleStep(NextStepKind.Diagnostic, NextStepReason.BranchStart, both, StepVia.Chat),
            sampleStep(NextStepKind.Reviews, NextStepReason.ReviewsDue, dueCount = 4),
            sampleStep(NextStepKind.Recheck, NextStepReason.RecheckDue, listOf(StepVia.Chat)),
            sampleStep(NextStepKind.Lesson, NextStepReason.SkillsBelowTarget, listOf(StepVia.Lesson)),
            sampleStep(
                NextStepKind.Wait,
                NextStepReason.AssessmentCooldown,
                availableAt = Instant.parse("2026-12-02T10:00:00Z"),
            ),
            sampleStep(NextStepKind.Completed, NextStepReason.AllDone),
        ).forEach { NextStepCard(NextStepUiState(NextStepLoad.Ready, it, "Fondamenti"), sampleActions) }
        val mapStep = sampleStep(NextStepKind.Wait, NextStepReason.SkillsGenerating)
        GenerationJob.entries.forEach {
            NextStepCard(NextStepUiState(NextStepLoad.Ready, mapStep, generation = it), sampleActions)
        }
        NextStepCard(NextStepUiState(), sampleActions)
        NextStepCard(NextStepUiState(NextStepLoad.Failed(LoadError.Network)), sampleActions)
        NextStepCard(
            NextStepUiState(
                NextStepLoad.Ready,
                sampleStep(NextStepKind.Diagnostic, NextStepReason.BranchStart, both),
                "Fondamenti",
                starting = StepVia.Chat,
            ),
            sampleActions,
        )
        NextStepCard(
            NextStepUiState(
                NextStepLoad.Ready,
                sampleStep(NextStepKind.Lesson, NextStepReason.SkillsBelowTarget, listOf(StepVia.Lesson)),
                actionError = LoadError.Network,
                lastVia = StepVia.Lesson,
            ),
            sampleActions,
        )
    }
}

@Preview(name = "Next step light", showBackground = true, widthDp = 600, heightDp = 3100)
@Composable
private fun NextStepLightPreview() = TeachTheme(darkTheme = false) { NextStepSample() }

@Preview(name = "Next step dark", showBackground = true, widthDp = 600, heightDp = 3100)
@Composable
private fun NextStepDarkPreview() = TeachTheme(darkTheme = true) { NextStepSample() }

@Preview(name = "Next step phone font 2.0", showBackground = true, widthDp = 360, heightDp = 4400, fontScale = 2f)
@Composable
private fun NextStepLargeFontPreview() = TeachTheme(darkTheme = false) { NextStepSample() }
