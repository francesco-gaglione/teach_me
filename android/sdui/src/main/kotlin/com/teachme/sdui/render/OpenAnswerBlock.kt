package com.teachme.sdui.render

import android.annotation.SuppressLint
import android.content.res.Configuration
import android.os.LocaleList
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.DictationButton
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.rememberTextFieldValue
import com.teachme.core.model.LessonKind
import com.teachme.core.model.LlmKeyVariant
import com.teachme.core.ui.dictationBusy
import com.teachme.core.ui.rememberDictationField
import com.teachme.sdui.R
import com.teachme.sdui.inline.InlineText
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.OpenLoop
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.logic.StrictPartial
import com.teachme.sdui.model.Exercise
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import kotlinx.coroutines.delay
import java.util.Locale

private val ANSWER_MIN_HEIGHT = 120.dp
private const val ANSWER_MAX_LINES = 10
private const val ANSWER_MIN_LINES = 4
private const val NEAR_LIMIT = 0.9f
private const val SLOW_EVALUATION_MS = 8_000L
private const val YOUR_ANSWER_COLLAPSED_LINES = 6
private const val YOUR_ANSWER_COLLAPSED_CHARS = 360
private const val TALK_QUESTION_CHARS = 120
private const val TALK_ANSWER_CHARS = 600
private const val CLOSED_ALPHA = 0.6f
private val INTEGRATED_MIN_HEIGHT = 168.dp
private const val INTEGRATED_MIN_LINES = 6
private const val INTEGRATED_MAX_LINES = 14
private val STACKED_BELOW = 400.dp
private const val STACKED_FONT_SCALE = 1.3f

/**
 * An exercise of a lesson that is already `completed` and has no answer: disabled, with the reason under it
 * (lesson.md section 7.3). Answered exercises and open lessons are drawn as they are.
 */
@Composable
internal fun ReadOnlyIfClosed(
    block: Exercise,
    content: @Composable () -> Unit,
) {
    val env = LocalSdui.current
    if (!env.readOnly || env.states.get(block.id).done) {
        content()
        return
    }
    val reason = stringResource(R.string.sdui_exercise_closed)
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        Box(Modifier.alpha(CLOSED_ALPHA)) {
            Box(Modifier.clearAndSetSemantics { disabled() }) { content() }
            // Swallows taps: the card is only there to be read.
            Box(Modifier.matchParentSize().pointerInput(Unit) { detectTapGestures { } })
        }
        TeachText(
            reason,
            Modifier.semantics { contentDescription = reason },
            style = TeachTheme.typography.ui.body,
            color = TeachTheme.colors.inkSoft,
        )
    }
}

/** The dictation name of the answer field of an open answer (first attempt and follow-up turns share it). */
internal fun openAnswerDictationId(blockId: String) = "open_answer:$blockId"

/** `open_answer` (docs/design/components/open_answer.md). The rubric never reaches the app; the Grader answers inside the request. */
@Composable
internal fun OpenAnswerBlock(block: OpenAnswer) {
    val env = LocalSdui.current
    val state = env.states.get(block.id)
    val update = { f: (ExerciseState) -> ExerciseState -> env.states.update(block.id, f) }
    val field = rememberTextFieldValue(state.texts[ExerciseReducers.ANSWER_KEY].orEmpty(), block.id)
    // The socratic loop: from the first follow-up on, the block is a thread of turns (open_answer.md section S2).
    val thread = OpenLoop.isThread(block, env.socratic, state)
    val dictating = dictationBusy(openAnswerDictationId(block.id))
    val canSubmit =
        !dictating && if (thread) ExerciseReducers.canSubmitFollowUp(state) else ExerciseReducers.canSubmit(state)
    val submit = {
        update { if (thread) ExerciseReducers.submitFollowUp(it) else ExerciseReducers.submit(it) }
    }
    val question = plain(block.question)

    val diagnostic = block.purpose == OpenAnswerPurpose.Diagnostic
    val integrated = block.purpose == OpenAnswerPurpose.Integrated
    // Scroll to the panel once, when a grade that was awaited here arrives and the loop goes on (open_answer.md S2.6).
    // Seen from the transition only: reopening a graded block or scrolling it back in never moves the list.
    var waitedForGrade by remember(block.id) { mutableStateOf(state.evaluating) }
    LaunchedEffect(state.evaluating, state.graded) {
        if (state.evaluating) {
            waitedForGrade = true
        } else if (waitedForGrade && state.graded) {
            waitedForGrade = false
            // A late follow-up in a section already passed, or in a closed lesson, never moves the list (open_answer.md S2.4).
            val live = !env.readOnly && !env.states.isLocked(block.id)
            if (live && OpenLoop.applies(block, env.socratic) && (state.awaitingFollowUp || state.explained)) {
                env.anchors.onGraded(block.id)
            }
        }
    }
    val questionLine =
        with(LocalDensity.current) {
            TeachTheme.typography.reading.question.lineHeight
                .toPx()
        }
    ExerciseCard(
        required = block.required,
        icon = if (integrated) TeachIcons.Puzzle else TeachIcons.PenLine,
        typeLabel = stringResource(if (integrated) R.string.sdui_type_problem else R.string.sdui_type_open_answer),
        onPrimary = if (canSubmit && (!thread || !env.readOnly)) ({ submit() }) else null,
    ) {
        ExerciseCodeSlot(block.code, block.id)
        if (thread) {
            OpenAnswerThread(block, state, update, question, submit)
            return@ExerciseCard
        }
        QuestionAndInstruction(
            block.question,
            stringResource(
                if (integrated) R.string.sdui_open_instruction_integrated else R.string.sdui_open_instruction,
            ),
            block.lang,
        )
        AnswerInput(
            field = field,
            dictationId = openAnswerDictationId(block.id),
            maxChars = block.maxChars,
            locked = state.submitted,
            subject = question,
            descriptionRes = R.plurals.sdui_answer_a11y,
            showCounter = !state.submitted,
            onText = { text -> update { ExerciseReducers.setAnswer(it, text, block.maxChars) } },
            // The question steps of a diagnostic or assessment keep the field in the free part of the screen with the
            // keyboard open (assessment-lessons.md sections 2 and 7b); other lessons are left to the text field itself.
            onFocused =
                if (env.kind != LessonKind.Lesson && !state.submitted) {
                    { env.anchors.onFieldFocused(block.id, if (integrated) 0 else 2, false) }
                } else {
                    null
                },
            onPlaced =
                if (env.kind != LessonKind.Lesson) {
                    { field ->
                        env.anchors.entry(block.id).apply {
                            this.fieldBox = field
                            lineHeight = questionLine
                        }
                    }
                } else {
                    null
                },
            minHeight = if (integrated) INTEGRATED_MIN_HEIGHT else ANSWER_MIN_HEIGHT,
            minLines = if (integrated) INTEGRATED_MIN_LINES else ANSWER_MIN_LINES,
            maxLines = if (integrated) INTEGRATED_MAX_LINES else ANSWER_MAX_LINES,
        )
        val dontKnow = topicString(R.string.sdui_diagnostic_dont_know_answer, env.contentLanguage)
        when {
            !state.submitted && diagnostic ->
                DiagnosticActions(
                    canSubmit = canSubmit,
                    onSend = { submit() },
                    onDontKnow = {
                        // The fixed answer is a normal attempt: written to the box too, which only reads the state once.
                        field.value = TextFieldValue(dontKnow)
                        update { ExerciseReducers.submit(ExerciseReducers.setAnswer(it, dontKnow, block.maxChars)) }
                    },
                )
            !state.submitted ->
                PrimaryAction(
                    label = stringResource(R.string.sdui_send),
                    enabled = canSubmit,
                    disabledReason = stringResource(R.string.sdui_open_reason),
                    onClick = { submit() },
                )
            // Nothing is graded or shown before the lesson ends: the card says the answer is kept, in every state.
            diagnostic -> SavedLine(R.string.sdui_diagnostic_saved)
            env.assessmentHeld -> SavedLine(R.string.sdui_assessment_saved_held)
            else -> OpenAnswerResult(block, state, question)
        }
    }
}

/**
 * The answer field with its counter: the same for the first attempt and for a follow-up (open_answer.md section S2.1).
 * [descriptionRes] takes (question, characters, limit).
 */
@Composable
internal fun AnswerInput(
    field: MutableState<TextFieldValue>,
    maxChars: Int,
    locked: Boolean,
    subject: String,
    descriptionRes: Int,
    showCounter: Boolean,
    onText: (String) -> Unit,
    minHeight: Dp = ANSWER_MIN_HEIGHT,
    minLines: Int = ANSWER_MIN_LINES,
    maxLines: Int = ANSWER_MAX_LINES,
    /** Called when the field gets focus (the lesson list then scrolls the field into the free part of the screen). */
    onFocused: (() -> Unit)? = null,
    /** Reports where the field sits, for that scroll. */
    onPlaced: ((LayoutCoordinates) -> Unit)? = null,
    /** Names the field for dictation; the host disables its primary action with [dictationBusy] of the same id. */
    dictationId: String? = null,
) {
    val env = LocalSdui.current

    fun change(new: TextFieldValue) {
        val bounded = if (new.text.length > maxChars) TextFieldValue(new.text.take(maxChars)) else new
        val changed = bounded.text != field.value.text
        field.value = bounded
        if (changed) onText(bounded.text)
    }
    val dictation =
        rememberDictationField(
            value = field.value,
            onValueChange = ::change,
            fieldId = dictationId,
            maxChars = maxChars,
            enabled = !locked,
        )
    val colors = TeachTheme.colors
    val count = field.value.text.length
    val nearLimit = count >= (maxChars * NEAR_LIMIT).toInt()
    val atLimit = count >= maxChars
    val description = pluralStringResource(descriptionRes, count, subject, count, maxChars)
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
        var focused by remember { mutableStateOf(false) }
        AnswerFrame(
            focused = focused,
            locked = locked,
            modifier = if (onPlaced != null) Modifier.onGloballyPositioned { onPlaced(it) } else Modifier,
        ) {
            Row(verticalAlignment = Alignment.Bottom) {
                BasicTextField(
                    value = field.value,
                    onValueChange = ::change,
                    modifier =
                        Modifier
                            .weight(1f)
                            .heightIn(min = minHeight)
                            .onFocusChanged {
                                val gained = it.isFocused && !focused
                                focused = it.isFocused
                                if (gained) onFocused?.invoke()
                            }.then(dictation.keys)
                            .semantics { contentDescription = description },
                    readOnly = locked || dictation.busy,
                    minLines = minLines,
                    maxLines = maxLines,
                    textStyle =
                        TeachTheme.typography.reading.body
                            .copy(color = colors.ink),
                    cursorBrush = SolidColor(colors.accent),
                    keyboardOptions =
                        KeyboardOptions(
                            capitalization = KeyboardCapitalization.Sentences,
                            autoCorrectEnabled = true,
                            // The keyboard spell-checks in the language of the Topic (ADR 0019).
                            hintLocales = localesFor(env.contentLanguage),
                        ),
                    visualTransformation = dictation.highlight,
                    interactionSource = null,
                )
                if (dictation.visible) DictationButton(dictation.buttonState, dictation.onMicClick)
            }
        }
        dictation.Panels()
        if (showCounter) {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (atLimit) {
                    TeachText(
                        stringResource(R.string.sdui_answer_limit),
                        Modifier.weight(1f),
                        style = TeachTheme.typography.ui.bodyS,
                        color = colors.inkSoft,
                    )
                }
                TeachText(
                    "$count / $maxChars",
                    style = if (nearLimit) TeachTheme.typography.ui.label else TeachTheme.typography.ui.bodyS,
                    color = colors.inkSoft,
                )
            }
        }
    }
}

/** What follows "Invia": evaluating, graded, or "Risposta registrata" (open_answer.md, States). */
@Composable
internal fun OpenAnswerResult(
    block: OpenAnswer,
    state: ExerciseState,
    question: String,
    thread: Boolean = false,
) {
    val env = LocalSdui.current
    val closed = env.readOnly
    val answer = state.texts[ExerciseReducers.ANSWER_KEY].orEmpty()
    val loop = OpenLoop.applies(block, env.socratic)
    // A wrong verdict with no way forward cannot happen; if it does, it is drawn as "registered" (state L7).
    val missingFollowUp = !closed && OpenLoop.isMissingFollowUp(block, env.socratic, state)
    // In a thread the learner's answer comes first, then the panel (open_answer.md section S2.2).
    if (thread) YourAnswer(answer)
    when {
        state.evaluating -> {
            val slow by produceState(false, state.evaluating) {
                value = false
                delay(SLOW_EVALUATION_MS)
                value = true
            }
            TeachStatusPanel(
                StatusVariant.Progress,
                stringResource(if (slow) R.string.sdui_open_evaluating_slow else R.string.sdui_open_evaluating),
                modifier = Modifier.semantics { contentDescription = "" },
            )
        }
        state.graded && !missingFollowUp -> {
            val verdict = state.outcome ?: Outcome.Incorrect
            val variant =
                when (verdict) {
                    Outcome.Correct -> StatusVariant.Correct
                    Outcome.Partial -> StatusVariant.Partial
                    Outcome.Incorrect -> StatusVariant.Incorrect
                }
            val word =
                stringResource(
                    when (verdict) {
                        Outcome.Correct -> R.string.sdui_open_correct
                        Outcome.Partial -> R.string.sdui_open_partial
                        Outcome.Incorrect -> R.string.sdui_open_incorrect
                    },
                )
            // The fourth error is not a fifth verdict: the explanation comes under its own title (open_answer.md S2.5).
            val explained = thread && state.explained
            // The panel of a graded attempt that asks a follow-up reads the follow-up too: "<word>. <feedback>. Rilancio: <question>."
            // (open_answer.md S2.8). One live region with one explicit reading: a node of no size would not reach a screen reader.
            val heardFollowUp =
                if (state.awaitingFollowUp) {
                    stringResource(R.string.sdui_open_followup_announce, plain(state.followUp.orEmpty()))
                } else {
                    null
                }
            val heard = heardFollowUp?.let { "$word. ${plain(state.feedback.orEmpty())} $it" }
            Box(
                if (heard != null) {
                    Modifier.clearAndSetSemantics {
                        liveRegion = LiveRegionMode.Polite
                        contentDescription = heard
                    }
                } else {
                    Modifier
                },
            ) {
                TeachStatusPanel(
                    if (explained) StatusVariant.Tip else variant,
                    if (explained) stringResource(R.string.sdui_open_explained_title) else word,
                    modifier = Modifier.onGloballyPositioned { env.anchors.entry(block.id).panel = it },
                    announce = heard == null,
                ) {
                    // The feedback is drawn whole: never truncated, never an inner scroll.
                    InlineText(
                        state.feedback.orEmpty(),
                        TeachTheme.typography.ui.bodyL,
                        interactive = false,
                        lang = block.lang,
                    )
                }
            }
            // Strict purposes: "Quasi" counts as failed, and one fixed line says so (open_answer.md section S4).
            val surprise = OpenLoop.isSurpriseCheck(block, env.socratic)
            val strict = OpenLoop.strictPartial(block)?.takeIf { verdict == Outcome.Partial }
            if (strict != null && !surprise) SoftLine(stringResource(strictLine(strict)))
            if (!thread) YourAnswer(answer)
            if (surprise) {
                // One neutral line after the answer, for every verdict; no word about levels (open_answer.md section S3).
                SoftLine(stringResource(R.string.sdui_open_surprise_disclosure))
                if (strict != null) SoftLine(stringResource(strictLine(strict)))
            }
            if (thread && verdict == Outcome.Correct && state.openAttempt >= 2) {
                TeachText(
                    stringResource(R.string.sdui_open_guided_caption),
                    style = TeachTheme.typography.ui.body,
                    color = TeachTheme.colors.inkSoft,
                )
            }
            // The Tutor button appears when the loop is over; never inside an open loop, never after a correct answer.
            val tutor = if (thread) state.explained else !loop
            // Assessment lessons never offer the Tutor on a card: the summary does (assessment-lessons.md section 4).
            if (verdict != Outcome.Correct && tutor && env.kind == LessonKind.Lesson) {
                TalkToTutor(question, answer, env)
            }
        }
        else -> {
            // With the key known missing or refused, the panel says why and offers the key (llm-key.md 5.1).
            val keyProblem = env.keyProblem.takeIf { !closed && !state.notEvaluable }
            val body =
                when {
                    state.notEvaluable -> R.string.sdui_open_not_evaluable
                    keyProblem == LlmKeyVariant.Missing -> R.string.sdui_open_key_missing_body
                    keyProblem == LlmKeyVariant.Rejected -> R.string.sdui_open_key_rejected_body
                    keyProblem == LlmKeyVariant.Credit -> R.string.sdui_open_pending_credit
                    closed -> R.string.sdui_open_registered_closed
                    state.serverPending || missingFollowUp -> R.string.sdui_open_registered_pending
                    else -> R.string.sdui_open_registered_local
                }
            TeachStatusPanel(
                StatusVariant.Info,
                stringResource(R.string.sdui_answer_registered),
                body = stringResource(body),
            ) {
                if (state.reevalFailed) {
                    TeachText(
                        stringResource(R.string.sdui_open_reeval_failed),
                        Modifier.padding(top = TeachTheme.spacing.xs),
                        style = TeachTheme.typography.ui.bodyS,
                        color = TeachTheme.colors.ink,
                    )
                }
            }
            // The credit has no way to Settings: "Valuta ora" is its "Riprova" (llm-key.md 9.5).
            if (keyProblem == LlmKeyVariant.Missing || keyProblem == LlmKeyVariant.Rejected) {
                TeachButton(
                    stringResource(
                        if (keyProblem ==
                            LlmKeyVariant.Missing
                        ) {
                            R.string.sdui_open_key_enter
                        } else {
                            R.string.sdui_open_key_replace
                        },
                    ),
                    { env.host.openKeySettings(keyProblem) },
                    variant = ButtonVariant.Secondary,
                    leadingIcon = TeachIcons.KeyRound,
                )
            } else if (!closed && !state.notEvaluable) {
                TeachButton(
                    stringResource(R.string.sdui_open_reeval),
                    { env.host.reevaluate(block.id) },
                    variant = ButtonVariant.Secondary,
                )
            }
            if (!thread) YourAnswer(answer)
        }
    }
}

private fun strictLine(kind: StrictPartial): Int =
    when (kind) {
        StrictPartial.Review -> R.string.sdui_open_strict_partial
        StrictPartial.Retry -> R.string.sdui_open_strict_partial_integrated
    }

/** The line of a card whose verdict is not shown: a lock and one sentence, `ui.body` in `inkSoft` (assessment-lessons.md 3.2, 4). */
@Composable
private fun SavedLine(text: Int) {
    Row(
        // "Risposta salvata.": read when it appears, and nothing about right or wrong (assessment-lessons.md section 8).
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        TeachIcon(
            TeachIcons.Lock,
            contentDescription = null,
            tint = TeachTheme.colors.inkSoft,
            size = TeachTheme.layout.iconSizeSmall,
        )
        TeachText(stringResource(text), style = TeachTheme.typography.ui.body, color = TeachTheme.colors.inkSoft)
    }
}

/**
 * "Invia" and "Non lo so ancora" of a diagnostic card (assessment-lessons.md 3.2 and 7b): on one row, "Invia" first; stacked
 * and full width below 400 dp of screen width or at font scale 1.3 and up.
 */
@Composable
private fun DiagnosticActions(
    canSubmit: Boolean,
    onSend: () -> Unit,
    onDontKnow: () -> Unit,
) {
    val reason = stringResource(R.string.sdui_open_reason)
    val density = LocalDensity.current
    val widthDp =
        with(density) {
            LocalWindowInfo.current.containerSize.width
                .toDp()
        }
    val stacked =
        widthDp < STACKED_BELOW ||
            LocalDensity.current.fontScale >= STACKED_FONT_SCALE
    val send: @Composable (Modifier) -> Unit = { m ->
        TeachButton(
            text = stringResource(R.string.sdui_send),
            onClick = onSend,
            modifier = m.semantics { if (!canSubmit) stateDescription = reason },
            enabled = canSubmit,
        )
    }
    val dontKnow: @Composable (Modifier) -> Unit = { m ->
        TeachButton(
            stringResource(R.string.sdui_diagnostic_dont_know),
            onDontKnow,
            m,
            variant = ButtonVariant.Text,
        )
    }
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        if (stacked) {
            send(Modifier.fillMaxWidth())
            dontKnow(Modifier.fillMaxWidth())
        } else {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
            ) {
                send(Modifier)
                dontKnow(Modifier)
            }
        }
        if (!canSubmit) {
            TeachText(reason, style = TeachTheme.typography.ui.body, color = TeachTheme.colors.inkSoft)
        }
    }
}

/** The language of the fixed "Non lo so." answer: Italian for an Italian Topic, English for any other language. */
internal fun fixedAnswerLanguage(lang: String): String =
    if (lang.substringBefore('-').equals("it", ignoreCase = true)) "it" else "en"

/** A string in the language of the Topic (the fixed "Non lo so." is sent as the learner's answer): it or en only, English otherwise.
 * Suppressed: the app is sideloaded (ADR 0001), not an App Bundle, so there are no language splits to download. */
@SuppressLint("AppBundleLocaleChanges")
@Composable
private fun topicString(
    res: Int,
    lang: String,
): String {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val resources = LocalResources.current
    return remember(res, lang, context, configuration, resources) {
        runCatching {
            val config = Configuration(configuration)
            config.setLocales(LocaleList(Locale.forLanguageTag(fixedAnswerLanguage(lang))))
            context.createConfigurationContext(config).resources.getString(res)
        }.getOrElse { resources.getString(res) }
    }
}

/** A quiet line under a panel: `ui.body` in `inkSoft`. */
@Composable
private fun SoftLine(text: String) {
    TeachText(text, style = TeachTheme.typography.ui.body, color = TeachTheme.colors.inkSoft)
}

/** The learner's own words, in a sunken box; long ones are folded behind "Mostra tutto". */
@Composable
internal fun YourAnswer(answer: String) {
    if (answer.isBlank()) return
    val long = answer.length > YOUR_ANSWER_COLLAPSED_CHARS || answer.count { it == '\n' } >= YOUR_ANSWER_COLLAPSED_LINES
    var expanded by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
        TeachText(
            stringResource(R.string.sdui_open_your_answer),
            style = TeachTheme.typography.ui.label,
            color = TeachTheme.colors.inkSoft,
        )
        Column(
            Modifier
                .fillMaxWidth()
                .background(TeachTheme.colors.surfaceSunken, TeachTheme.shapes.sm)
                .padding(TeachTheme.spacing.sm),
        ) {
            SelectionContainer {
                TeachText(
                    answer,
                    style = TeachTheme.typography.reading.body,
                    color = TeachTheme.colors.ink,
                    maxLines = if (long && !expanded) YOUR_ANSWER_COLLAPSED_LINES else Int.MAX_VALUE,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (long) {
            TeachButton(
                stringResource(if (expanded) R.string.sdui_open_show_less else R.string.sdui_open_show_all),
                { expanded = !expanded },
                variant = ButtonVariant.Text,
            )
        }
    }
}

/** "Ne parlo col Tutor": the chat opens with this answer already written (open_answer.md). */
@Composable
internal fun TalkToTutor(
    question: String,
    answer: String,
    env: SduiEnvironment,
) {
    val prompt =
        stringResource(
            R.string.sdui_open_talk_prompt,
            question.take(TALK_QUESTION_CHARS),
            answer.take(TALK_ANSWER_CHARS),
        )
    TeachButton(
        stringResource(R.string.sdui_open_talk),
        { env.host.askAgent(prompt) },
        variant = ButtonVariant.Text,
    )
}

@Composable
private fun AnswerFrame(
    focused: Boolean,
    locked: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val colors = TeachTheme.colors
    Column(
        modifier
            .fillMaxWidth()
            .background(colors.surfaceSunken, TeachTheme.shapes.sm)
            .border(
                if (focused) TeachTheme.stroke.focus else TeachTheme.stroke.control,
                if (focused && !locked) colors.focus else colors.border,
                TeachTheme.shapes.sm,
            ).padding(TeachTheme.spacing.sm),
    ) { content() }
}
