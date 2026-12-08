package com.teachme.feature.lesson

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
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
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachSpinner
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.currentWindowWidthClass
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason

/** Above this font scale the action goes full width under the text (socratic-flow.md 3.2, as `LessonRequestCard`). */
private const val PATH_STEP_STACK_FONT_SCALE = 1.3f

/** The states of the pointer drawn at the end of the chat (socratic-flow.md 3.2). */
enum class PathStep { Generating, Proposed, Stalled, Failed }

/**
 * The pointer of the chat, derived on the device from the Topic and `next-step` (socratic-flow.md 3.1): null unless the
 * Topic is ready and socratic and the step is `wait` / `skills_generating` or `confirm_skills`.
 */
fun pathStepOf(
    socraticReady: Boolean,
    state: NextStepUiState,
): PathStep? {
    val step = state.step
    return when {
        !socraticReady || step == null -> null
        step.kind == NextStepKind.ConfirmSkills -> PathStep.Proposed
        step.kind == NextStepKind.Wait && step.reason == NextStepReason.SkillsGenerating ->
            when (state.generation) {
                GenerationJob.Failed -> PathStep.Failed
                GenerationJob.Stalled -> PathStep.Stalled
                GenerationJob.Active -> PathStep.Generating
            }
        else -> null
    }
}

/**
 * The chat-side face of the `NextStepCard` rows 1 and 2 (socratic-flow.md 3). Not a message: no avatar, no bubble, no copy
 * footer. [onOpenMap] goes to "Cosa sai", voice Mappa. Redraws in place when the state changes; announces a change (not
 * the state it opened with) through a polite live region.
 */
@Composable
fun PathStepCard(
    step: PathStep,
    onOpenMap: () -> Unit,
    modifier: Modifier = Modifier,
    memory: PathStepMemory = remember { PathStepMemory() },
) {
    val colors = TeachTheme.colors
    val paneTitle = stringResource(R.string.pathstep_eyebrow)
    val stacked =
        currentWindowWidthClass() != WindowWidthClass.Expanded ||
            LocalDensity.current.fontScale > PATH_STEP_STACK_FONT_SCALE
    val buttonModifier = if (stacked) Modifier.fillMaxWidth() else Modifier
    Box(modifier.fillMaxWidth().testTag("path-step").semantics { this.paneTitle = paneTitle }) {
        when (step) {
            PathStep.Failed ->
                TeachStatusPanel(
                    StatusVariant.Danger,
                    stringResource(R.string.pathstep_failed_title),
                    body = stringResource(R.string.pathstep_failed_body),
                    announce = false,
                    extra = {
                        TeachButton(
                            stringResource(R.string.pathstep_see_map),
                            onOpenMap,
                            buttonModifier.testTag("path-step-action"),
                            variant = ButtonVariant.Text,
                        )
                    },
                )
            else ->
                TeachCard(
                    Modifier.fillMaxWidth(),
                    if (step == PathStep.Proposed) CardVariant.Emphasis else CardVariant.Static,
                ) {
                    Column(
                        Modifier.fillMaxWidth().padding(TeachTheme.spacing.md),
                        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                    ) {
                        TeachText(
                            stringResource(R.string.pathstep_eyebrow),
                            style = TeachTheme.typography.ui.labelS,
                            color = colors.ink,
                        )
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                        ) {
                            when (step) {
                                PathStep.Generating -> TeachSpinner(size = TeachTheme.layout.iconSizeSmall)
                                PathStep.Stalled ->
                                    TeachIcon(
                                        TeachIcons.Info,
                                        null,
                                        tint = colors.inkSoft,
                                        size = TeachTheme.layout.iconSizeSmall,
                                    )
                                else -> Unit
                            }
                            TeachText(
                                stringResource(titleOf(step)),
                                Modifier.semantics { heading() },
                                style = TeachTheme.typography.ui.title3,
                                color = colors.ink,
                            )
                        }
                        TeachText(
                            stringResource(bodyOf(step)),
                            style = TeachTheme.typography.ui.body,
                            color = colors.ink,
                        )
                        if (step == PathStep.Proposed) {
                            TeachButton(
                                stringResource(R.string.pathstep_proposed_action),
                                onOpenMap,
                                buttonModifier.testTag("path-step-action"),
                                leadingIcon = TeachIcons.ArrowRight,
                            )
                        } else {
                            TeachButton(
                                stringResource(R.string.pathstep_see_map),
                                onOpenMap,
                                buttonModifier.testTag("path-step-action"),
                                variant = ButtonVariant.Text,
                            )
                        }
                    }
                }
        }
        PathStepAnnouncer(step, memory)
    }
}

private fun titleOf(step: PathStep): Int =
    when (step) {
        PathStep.Generating -> R.string.pathstep_generating_title
        PathStep.Proposed -> R.string.pathstep_proposed_title
        PathStep.Stalled -> R.string.pathstep_stalled_title
        PathStep.Failed -> R.string.pathstep_failed_title
    }

private fun bodyOf(step: PathStep): Int =
    when (step) {
        PathStep.Generating -> R.string.pathstep_generating_body
        PathStep.Proposed -> R.string.pathstep_proposed_body
        PathStep.Stalled -> R.string.pathstep_stalled_body
        PathStep.Failed -> R.string.pathstep_failed_body
    }

/**
 * The last state of the pointer the learner was given, kept by the host so that it survives the card leaving the
 * composition (a chat turn hides it): a change that happened meanwhile is announced when the card comes back. Null until a
 * first state is shown, and again once the pointer is gone, so the opening state is never announced.
 */
class PathStepMemory {
    internal var seen: PathStep? = null

    /** The pointer is gone: the next one is an opening state again. */
    fun forget() {
        seen = null
    }
}

/**
 * One invisible polite node; it speaks when the state differs from the last one seen in [memory], never for the opening
 * state.
 */
@Composable
private fun PathStepAnnouncer(
    step: PathStep,
    memory: PathStepMemory,
) {
    var announced by remember { mutableStateOf<PathStep?>(null) }
    var id by remember { mutableIntStateOf(0) }
    LaunchedEffect(step) {
        val previous = memory.seen
        memory.seen = step
        if (previous != null && previous != step && (step == PathStep.Generating || step == PathStep.Proposed)) {
            announced = step
            id++
        }
    }
    val text =
        when (announced) {
            PathStep.Generating -> stringResource(R.string.pathstep_announce_generating)
            PathStep.Proposed -> stringResource(R.string.pathstep_announce_proposed)
            else -> return
        }
    key(id) {
        Box(
            Modifier.size(1.dp).semantics {
                liveRegion = LiveRegionMode.Polite
                contentDescription = text
            },
        )
    }
}

@Composable
private fun PathStepPreview(
    step: PathStep,
    dark: Boolean,
) = TeachTheme(darkTheme = dark) {
    Box(Modifier.padding(TeachTheme.spacing.md)) { PathStepCard(step, onOpenMap = {}) }
}

@Preview(name = "Generating", showBackground = true, widthDp = 600)
@Composable
private fun PathStepGeneratingPreview() = PathStepPreview(PathStep.Generating, dark = false)

@Preview(name = "Proposed", showBackground = true, widthDp = 600)
@Composable
private fun PathStepProposedPreview() = PathStepPreview(PathStep.Proposed, dark = false)

@Preview(name = "Proposed dark", showBackground = true, widthDp = 360)
@Composable
private fun PathStepProposedDarkPreview() = PathStepPreview(PathStep.Proposed, dark = true)

@Preview(name = "Stalled", showBackground = true, widthDp = 600)
@Composable
private fun PathStepStalledPreview() = PathStepPreview(PathStep.Stalled, dark = false)

@Preview(name = "Failed dark", showBackground = true, widthDp = 600)
@Composable
private fun PathStepFailedPreview() = PathStepPreview(PathStep.Failed, dark = true)
