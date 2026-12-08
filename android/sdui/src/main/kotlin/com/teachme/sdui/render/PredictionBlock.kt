package com.teachme.sdui.render

import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.WindowWidthClass
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.rememberTextFieldValue
import com.teachme.core.designsystem.currentWindowWidthClass
import com.teachme.core.ui.dictationBusy
import com.teachme.sdui.R
import com.teachme.sdui.inline.InlineText
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.PredictionLogic
import com.teachme.sdui.model.Prediction

private val PREDICTION_MIN_HEIGHT = 96.dp
private const val PREDICTION_MIN_LINES = 3
private const val PREDICTION_MAX_LINES = 8
private val PREDICTION_STACK_WIDTH = 400.dp
private const val PREDICTION_STACK_FONT_SCALE = 1.3f
private val PREDICTION_DASH_ON = 6.dp
private val PREDICTION_DASH_OFF = 4.dp
private val PREDICTION_PILL_HEIGHT = 24.dp

/**
 * `prediction` (docs/design/components/prediction.md): a guess written before the explanation. Local only: the text lives in
 * the lesson's saved state and nothing is sent. It is not an exercise: no verdict, no feedback, no Tutor button. Until it
 * is fixed or skipped the lesson screen hides the rest of its section (see [PredictionLogic.pending]).
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PredictionBlock(block: Prediction) {
    val env = LocalSdui.current
    val state = env.states.get(block.id)
    val fixed = state.predictionFixed
    val skipped = state.predictionSkipped
    val resolved = fixed || skipped
    val open = !resolved && !env.readOnly
    val update = { f: (ExerciseState) -> ExerciseState -> env.states.update(block.id, f) }
    val field = rememberTextFieldValue(state.texts[PredictionLogic.TEXT_KEY].orEmpty(), block.id)
    val view = LocalView.current
    val statusFocus = remember { FocusRequester() }
    var focusStatus by remember { mutableStateOf(false) }
    val fixedAnnounce = stringResource(R.string.sdui_prediction_fixed_announce)
    val skippedAnnounce = stringResource(R.string.sdui_prediction_skipped_announce)
    // The pressed button disappears: focus moves to the status line, once, and only after a press (not on reopening).
    LaunchedEffect(focusStatus) {
        if (focusStatus) {
            withFrameNanos { }
            runCatching { statusFocus.requestFocus() }
        }
    }

    fun resolve(
        transform: (ExerciseState) -> ExerciseState,
        announcement: String,
    ) {
        update(transform)
        @Suppress("DEPRECATION")
        view.announceForAccessibility(announcement)
        focusStatus = true
    }

    val dictating = dictationBusy("prediction:${block.id}")
    val fix = {
        if (PredictionLogic.canFix(env.states.get(block.id)) && !dictating) resolve(PredictionLogic::fix, fixedAnnounce)
    }
    val skip = { resolve(PredictionLogic::skip, skippedAnnounce) }
    val padding =
        if (currentWindowWidthClass() == WindowWidthClass.Compact) TeachTheme.spacing.md else EXERCISE_CARD_PADDING
    val colors = TeachTheme.colors
    Column(
        Modifier
            .fillMaxWidth()
            .background(colors.surface, TeachTheme.shapes.md)
            .dashedBorder(colors.border, TeachTheme.stroke.control, TeachTheme.shapes.md)
            .onFocusChanged { env.focusInExercise = it.hasFocus }
            .onPreviewKeyEvent { event ->
                val ctrlEnter =
                    event.type == KeyEventType.KeyDown &&
                        event.isCtrlPressed &&
                        (event.key == Key.Enter || event.key == Key.NumPadEnter)
                if (ctrlEnter && open) {
                    fix()
                    true
                } else {
                    false
                }
            }.padding(padding),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
    ) {
        // Not the exercise header: no "Risposta aperta", no "Facoltativo" chip. A note-to-self icon, a "not a test" pill,
        // one heading for TalkBack: "Un'idea tua, prima della lezione. Non è un test." (prediction.md).
        FlowRow(
            Modifier.semantics(mergeDescendants = true) { heading() },
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            TeachIcon(
                TeachIcons.NotebookPen,
                contentDescription = null,
                tint = colors.inkSoft,
                size = TeachTheme.layout.iconSizeSmall,
            )
            TeachText(
                stringResource(R.string.sdui_prediction_label),
                style = TeachTheme.typography.ui.label,
                color = colors.inkSoft,
            )
            NotATestPill()
        }
        InlineText(
            block.prompt,
            TeachTheme.typography.reading.body,
            interactive = false,
            lang = block.lang,
        )
        if (open) {
            TeachText(
                stringResource(R.string.sdui_prediction_hint),
                style = TeachTheme.typography.ui.body,
                color = colors.inkSoft,
            )
        }
        if (open || fixed) {
            AnswerInput(
                field = field,
                dictationId = "prediction:${block.id}",
                maxChars = PredictionLogic.MAX_CHARS,
                locked = !open,
                subject = plain(block.prompt),
                descriptionRes = R.plurals.sdui_prediction_a11y,
                showCounter = open,
                onText = { text -> update { PredictionLogic.setDraft(it, text) } },
                minHeight = PREDICTION_MIN_HEIGHT,
                minLines = PREDICTION_MIN_LINES,
                maxLines = PREDICTION_MAX_LINES,
            )
        }
        if (open) {
            PredictionActions(canFix = PredictionLogic.canFix(state) && !dictating, onFix = fix, onSkip = skip)
        } else if (resolved) {
            TeachText(
                stringResource(if (fixed) R.string.sdui_prediction_fixed else R.string.sdui_prediction_skipped),
                Modifier.focusRequester(statusFocus).focusable(),
                style = if (fixed) TeachTheme.typography.ui.label else TeachTheme.typography.ui.body,
                color = colors.inkSoft,
            )
        }
    }
}

/** Not interactive; words, not colour: it says the card is not graded. */
@Composable
private fun NotATestPill() {
    val colors = TeachTheme.colors
    Box(
        Modifier
            .heightIn(min = PREDICTION_PILL_HEIGHT)
            .background(colors.surfaceSunken, TeachTheme.shapes.full)
            .padding(horizontal = TeachTheme.spacing.xs),
        contentAlignment = Alignment.Center,
    ) {
        TeachText(
            stringResource(R.string.sdui_prediction_not_a_test),
            style = TeachTheme.typography.ui.labelS,
            color = colors.inkSoft,
        )
    }
}

/** A dashed outline (a note to self, not a practice card with its solid one): token `border`, stroke `control`, 6 dp / 4 dp. */
private fun Modifier.dashedBorder(
    color: Color,
    width: Dp,
    shape: Shape,
): Modifier =
    drawBehind {
        val strokePx = width.toPx()
        val inset = strokePx / 2
        val outline = shape.createOutline(Size(size.width - strokePx, size.height - strokePx), layoutDirection, this)
        translate(inset, inset) {
            drawOutline(
                outline = outline,
                color = color,
                style =
                    Stroke(
                        width = strokePx,
                        pathEffect =
                            PathEffect.dashPathEffect(
                                floatArrayOf(PREDICTION_DASH_ON.toPx(), PREDICTION_DASH_OFF.toPx()),
                            ),
                    ),
            )
        }
    }

/** "Fissa la previsione" and "Non ne ho idea": side by side, stacked and full width on a narrow card or a large font. */
@Composable
private fun PredictionActions(
    canFix: Boolean,
    onFix: () -> Unit,
    onSkip: () -> Unit,
) {
    val reason = stringResource(R.string.sdui_prediction_reason)
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        if (!canFix) {
            TeachText(reason, style = TeachTheme.typography.ui.body, color = TeachTheme.colors.inkSoft)
        }
        val fix: @Composable (Modifier) -> Unit = { m ->
            TeachButton(
                text = stringResource(R.string.sdui_prediction_fix),
                onClick = onFix,
                modifier = m.semantics { if (!canFix) stateDescription = reason },
                enabled = canFix,
            )
        }
        val skip: @Composable (Modifier) -> Unit = { m ->
            TeachButton(
                text = stringResource(R.string.sdui_prediction_skip),
                onClick = onSkip,
                modifier = m,
                variant = ButtonVariant.Text,
            )
        }
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val stacked =
                maxWidth < PREDICTION_STACK_WIDTH || LocalDensity.current.fontScale >= PREDICTION_STACK_FONT_SCALE
            if (stacked) {
                Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
                    fix(Modifier.fillMaxWidth())
                    skip(Modifier.fillMaxWidth())
                }
            } else {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                ) {
                    fix(Modifier)
                    skip(Modifier)
                }
            }
        }
    }
}
