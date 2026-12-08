package com.teachme.feature.lesson

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.WindowWidthClass
import com.teachme.core.designsystem.components.ButtonSize
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachRowDivider
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachSurface
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.currentWindowWidthClass
import com.teachme.core.designsystem.screenMargin
import com.teachme.core.model.AssessmentResult
import com.teachme.core.model.GlossaryTerm
import com.teachme.core.model.LessonKind
import com.teachme.core.model.Skill
import com.teachme.core.model.SkillMap
import com.teachme.sdui.inline.InlineText
import java.time.Instant

/** What the summary of a diagnostic or an assessment needs, already worked out (assessment-lessons.md section 6). */
internal data class AssessmentSummaryData(
    val kind: LessonKind,
    val objective: String,
    val result: AssessmentResult?,
    val skills: SummarySkills,
    val branchKey: String?,
    val skillKeys: List<String>,
    val rows: List<AssessmentRow>,
    val answers: List<ReviewedAnswer>,
    /** The lesson was read again for a missing result (assessment-lessons.md 6.3). */
    val resultChecked: Boolean = false,
    /** When a failed branch assessment can be repeated; `Known(null)` gives the 24 hours line. */
    val repeat: SummaryRepeat = SummaryRepeat.Known(null),
)

private fun LessonKind.titleRes(): Int =
    when (this) {
        LessonKind.Diagnostic -> R.string.assessment_title_diagnostic
        LessonKind.BranchAssessment -> R.string.assessment_title_branch
        else -> R.string.assessment_title_final
    }

/**
 * The summary after "Termina…" of a diagnostic or an assessment (assessment-lessons.md section 6): the same screen as the
 * summary of a lesson, but "Cosa hai fatto" and "Da rivedere" are replaced by the hero below the objective.
 */
@Composable
internal fun AssessmentSummaryView(
    data: AssessmentSummaryData,
    completion: CompletionUi,
    closedElsewhere: Boolean,
    onNextStep: () -> Unit,
    onSeeMap: () -> Unit,
    onAskTutor: () -> Unit,
    onOpenTerm: (GlossaryTerm) -> Unit,
    onSeeRegister: () -> Unit,
    onRetrySend: () -> Unit,
    onRetryJob: () -> Unit,
    modifier: Modifier = Modifier,
    /** "Riprova" of a summary whose job is done but whose result is missing: reads the lesson again. */
    onRetryResult: () -> Unit = {},
    originOf: (String?) -> LessonOrigin? = { null },
    now: Instant = Instant.now(),
) {
    val done = completion as? CompletionUi.Done
    val hero = assessmentHero(data.kind, done != null, data.result, data.skills, data.resultChecked)
    val map = (data.skills as? SummarySkills.Loaded)?.map
    val compact = currentWindowWidthClass() == WindowWidthClass.Compact
    Column(
        modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = screenMargin(), vertical = TeachTheme.spacing.lg),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            Modifier.widthIn(max = TeachTheme.layout.readingMaxWidth).fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.lg),
        ) {
            if (closedElsewhere) {
                TeachStatusPanel(StatusVariant.Info, stringResource(R.string.lesson_closed_elsewhere))
            }
            TeachText(
                stringResource(data.kind.titleRes()),
                Modifier.semantics { heading() },
                style = TeachTheme.typography.ui.title1,
            )
            if (data.objective.isNotBlank()) Objective(data.objective)
            when {
                done == null ->
                    CompletionBlock(
                        completion,
                        onOpenTerm,
                        onSeeRegister,
                        onAskTutor,
                        onRetrySend,
                        onRetryJob,
                        originOf = originOf,
                        kind = data.kind,
                        title = if (completion is CompletionUi.Running) progressTitle(data.kind) else null,
                    )
                hero == AssessmentHero.Progress ->
                    // Done, but nothing to show yet (the map, or the result): the same panel, on the step that is left.
                    CompletionBlock(
                        CompletionUi.Running(null),
                        onOpenTerm,
                        onSeeRegister,
                        onAskTutor,
                        onRetrySend,
                        onRetryJob,
                        kind = data.kind,
                        title = progressTitle(data.kind),
                        stepOverride = "assessing",
                    )
                hero == AssessmentHero.Missing -> MissingResult(onRetryResult)
                hero == AssessmentHero.Placement -> Placement(data, map, onSeeMap)
                else -> Outcome(data, map, hero == AssessmentHero.Passed, now)
            }
            if (done != null && (hero == AssessmentHero.Passed || hero == AssessmentHero.Failed)) {
                Rows(data, map)
                if (hero == AssessmentHero.Failed) WhatNow(data, map, now)
            }
            // The recorder block only when it has something: the "nothing recorded" state would sound like a test result.
            if (done != null && !done.isEmpty) {
                CompletionBlock(
                    done,
                    onOpenTerm,
                    onSeeRegister,
                    onAskTutor,
                    onRetrySend,
                    onRetryJob,
                    originOf = originOf,
                    kind = data.kind,
                )
            }
            val actions: @Composable (Modifier) -> Unit = { m ->
                TeachButton(
                    stringResource(R.string.assessment_see_map),
                    onSeeMap,
                    m,
                    variant = ButtonVariant.Secondary,
                )
                TeachButton(
                    stringResource(R.string.lesson_ask_tutor),
                    onAskTutor,
                    m,
                    variant = ButtonVariant.Secondary,
                )
            }
            Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
                TeachButton(
                    stringResource(R.string.assessment_next_step),
                    onNextStep,
                    Modifier.fillMaxWidth(),
                    size = ButtonSize.Large,
                )
                if (compact) {
                    actions(Modifier.fillMaxWidth())
                } else {
                    Row(horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
                        actions(Modifier.weight(1f))
                    }
                }
            }
        }
    }
}

@Composable
private fun progressTitle(kind: LessonKind): String =
    stringResource(
        if (kind == LessonKind.Diagnostic) {
            R.string.assessment_hero_running_diagnostic
        } else {
            R.string.assessment_hero_running_assessment
        },
    )

@Composable
private fun Objective(objective: String) {
    val colors = TeachTheme.colors
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        ) {
            TeachIcon(
                TeachIcons.Target,
                contentDescription = null,
                tint = colors.inkSoft,
                size = TeachTheme.layout.iconSizeSmall,
            )
            TeachText(
                stringResource(R.string.lesson_summary_objective),
                style = TeachTheme.typography.ui.label,
                color = colors.inkSoft,
            )
        }
        InlineText(objective, TeachTheme.typography.reading.body, interactive = false)
    }
}

@Composable
private fun HeroSurface(content: @Composable () -> Unit) {
    TeachSurface(
        Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        border = BorderStroke(TeachTheme.stroke.hairline, TeachTheme.colors.line),
        content = content,
    )
}

/** "Il tuo punto di partenza" (section 6.2): the levels now, never "you went up/down". */
@Composable
private fun Placement(
    data: AssessmentSummaryData,
    map: SkillMap?,
    onSeeMap: () -> Unit,
) {
    val colors = TeachTheme.colors
    var showAnswers by rememberSaveable { mutableStateOf(false) }
    HeroSurface {
        Column(
            Modifier.fillMaxWidth().padding(TeachTheme.spacing.md),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
        ) {
            TeachText(
                stringResource(R.string.assessment_placement_title),
                Modifier.semantics { heading() },
                style = TeachTheme.typography.ui.title3,
            )
            if (map == null) {
                TeachText(stringResource(R.string.assessment_placement_on_map), style = TeachTheme.typography.ui.body)
                TeachButton(stringResource(R.string.assessment_see_map), onSeeMap, variant = ButtonVariant.Text)
                // The map could not be read: variant D, the path in its shortest form.
                DiagnosticPathBlock(diagnosticPath(null, data.branchKey))
            } else {
                val placed = placedSkills(map, data.skillKeys, data.branchKey)
                placed.forEachIndexed { i, skill ->
                    if (i > 0) TeachRowDivider()
                    PlacedSkill(skill, map.targetLevel)
                }
                if (placed.anyAtZero()) {
                    TeachText(
                        stringResource(R.string.assessment_placement_zero_note),
                        style = TeachTheme.typography.ui.bodyS,
                        color = colors.inkSoft,
                    )
                }
                TeachText(
                    stringResource(R.string.assessment_placement_next),
                    style = TeachTheme.typography.ui.body,
                    color = colors.inkSoft,
                )
                DiagnosticPathBlock(diagnosticPath(map, data.branchKey))
            }
            if (data.answers.isNotEmpty()) {
                TeachButton(
                    stringResource(
                        if (showAnswers) R.string.assessment_review_hide else R.string.assessment_review_answers,
                    ),
                    { showAnswers = !showAnswers },
                    variant = ButtonVariant.Text,
                )
                if (showAnswers) {
                    data.answers.forEachIndexed { i, answer ->
                        if (i > 0) TeachRowDivider()
                        ReviewedAnswerItem(answer)
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PlacedSkill(
    skill: Skill,
    target: Int,
) {
    val level = levelName(skill.level)
    val spoken = level.replaceFirstChar { it.lowercase() }
    val a11y = stringResource(R.string.skillmap_row_a11y, skill.name, skill.level, target, spoken)
    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(min = TeachTheme.layout.minTouchTarget)
            .semantics(mergeDescendants = true) { contentDescription = a11y },
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        TeachText(skill.name, style = TeachTheme.typography.ui.bodyL)
        // The meter sits below the name, always: the same arrangement as the map's row on a compact screen.
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            LevelMeter(skill.level, target)
            TeachText(
                stringResource(R.string.skillmap_level_line, skill.level, level),
                style = TeachTheme.typography.ui.bodyS,
                color = TeachTheme.colors.inkSoft,
            )
        }
    }
}

/** One answer of the diagnostic, read-only: question, "La tua risposta", verdict word and feedback (section 6.2). */
@Composable
private fun ReviewedAnswerItem(answer: ReviewedAnswer) {
    val colors = TeachTheme.colors
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        TeachText(answer.question, style = TeachTheme.typography.ui.bodyL)
        TeachText(
            stringResource(R.string.assessment_your_answer),
            style = TeachTheme.typography.ui.label,
            color = colors.inkSoft,
        )
        SelectionContainer {
            TeachText(answer.answer, style = TeachTheme.typography.reading.body, color = colors.ink)
        }
        Verdict(answer.verdict, integrated = false)
        answer.feedback?.takeIf { it.isNotBlank() }?.let {
            InlineText(it, TeachTheme.typography.ui.body, interactive = false)
        }
    }
}

@Composable
private fun Verdict(
    verdict: AssessmentVerdict,
    integrated: Boolean,
) {
    val colors = TeachTheme.colors
    val words =
        stringResource(
            when {
                verdict == AssessmentVerdict.Correct -> R.string.lesson_summary_open_correct
                verdict == AssessmentVerdict.Pending -> R.string.lesson_summary_open_pending
                integrated -> R.string.assessment_integrated_retry
                else -> R.string.lesson_summary_review
            },
        )
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        TeachIcon(
            when (verdict) {
                AssessmentVerdict.Correct -> TeachIcons.CheckCircle
                AssessmentVerdict.Review -> TeachIcons.MinusCircle
                AssessmentVerdict.Pending -> TeachIcons.Clock
            },
            contentDescription = null,
            tint =
                when (verdict) {
                    AssessmentVerdict.Correct -> colors.correct
                    AssessmentVerdict.Review -> colors.partial
                    AssessmentVerdict.Pending -> colors.inkSoft
                },
        )
        TeachText(words, style = TeachTheme.typography.ui.body, color = colors.inkSoft)
    }
}

/** The outcome of a branch or final assessment (section 6.3). A failure is information: `info`, never a fault colour. */
@Composable
private fun Outcome(
    data: AssessmentSummaryData,
    map: SkillMap?,
    passed: Boolean,
    now: Instant,
) {
    if (!passed) {
        TeachStatusPanel(
            StatusVariant.Info,
            stringResource(R.string.assessment_retry_title),
            body = stringResource(R.string.assessment_retry_body),
        )
        return
    }
    val final = data.kind == LessonKind.FinalAssessment
    val branch = map?.branchName(data.branchKey)
    val title =
        when {
            final -> stringResource(R.string.assessment_passed_final_title)
            branch != null -> stringResource(R.string.assessment_passed_branch_title, branch)
            else -> stringResource(R.string.assessment_passed_branch_title_unnamed)
        }
    HeroSurface {
        Column(
            Modifier.fillMaxWidth().padding(TeachTheme.spacing.md),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
            ) {
                TeachIcon(TeachIcons.CheckCircle, contentDescription = null, tint = TeachTheme.colors.correct)
                TeachText(title, Modifier.semantics { heading() }, style = TeachTheme.typography.ui.title3)
            }
            TeachText(
                if (final) {
                    stringResource(R.string.assessment_passed_final_body)
                } else {
                    when (val next = passedNext(map, data.branchKey)) {
                        is PassedNext.Branch -> stringResource(R.string.assessment_passed_branch_body_next, next.name)
                        PassedNext.FinalCheck -> stringResource(R.string.assessment_passed_branch_body_last)
                        PassedNext.Unknown -> stringResource(R.string.assessment_passed_branch_body_unknown)
                    }
                },
                style = TeachTheme.typography.ui.body,
                color = TeachTheme.colors.inkSoft,
            )
        }
    }
}

/** "Cosa hai fatto": one row per question in document order (section 6.3). */
@Composable
private fun Rows(
    data: AssessmentSummaryData,
    map: SkillMap?,
) {
    val colors = TeachTheme.colors
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        TeachText(
            stringResource(R.string.lesson_summary_done_title),
            Modifier.semantics { heading() },
            style = TeachTheme.typography.ui.title3,
        )
        data.rows.forEach { row ->
            val title =
                when {
                    row.integrated -> stringResource(R.string.assessment_integrated_row)
                    else ->
                        map?.skillName(row.skillKey)
                            ?: stringResource(R.string.assessment_question_number, row.number)
                }
            val words =
                stringResource(
                    when {
                        row.verdict == AssessmentVerdict.Correct -> R.string.lesson_summary_open_correct
                        row.verdict == AssessmentVerdict.Pending -> R.string.lesson_summary_open_pending
                        row.integrated -> R.string.assessment_integrated_retry
                        else -> R.string.lesson_summary_review
                    },
                )
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = TeachTheme.layout.minTouchTarget)
                    .semantics(mergeDescendants = true) { contentDescription = "$title: $words" },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
            ) {
                TeachIcon(
                    when (row.verdict) {
                        AssessmentVerdict.Correct -> TeachIcons.CheckCircle
                        AssessmentVerdict.Review -> TeachIcons.MinusCircle
                        AssessmentVerdict.Pending -> TeachIcons.Clock
                    },
                    contentDescription = null,
                    tint =
                        when (row.verdict) {
                            AssessmentVerdict.Correct -> colors.correct
                            AssessmentVerdict.Review -> colors.partial
                            AssessmentVerdict.Pending -> colors.inkSoft
                        },
                )
                Column(Modifier.weight(1f)) {
                    TeachText(
                        title,
                        style = TeachTheme.typography.ui.bodyL,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    TeachText(words, style = TeachTheme.typography.ui.body, color = colors.inkSoft)
                }
            }
        }
    }
}

/** "Cosa succede ora" after a failed assessment (section 6.3): three plain lines, none about the future checks. */
@Composable
private fun WhatNow(
    data: AssessmentSummaryData,
    map: SkillMap?,
    now: Instant,
) {
    val colors = TeachTheme.colors
    val failedKeys = data.result?.failedSkillKeys.orEmpty()
    val repeat = data.repeat
    // The next step is read for the branch; the final assessment falls back on the map. The line waits for the answer.
    val availableAt =
        ((repeat as? SummaryRepeat.Known)?.at)
            ?: if (data.kind == LessonKind.FinalAssessment) map?.finalAvailableAt(now) else null
    val repeatKnown = repeat is SummaryRepeat.Known
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        if (failedKeys.isNotEmpty()) {
            TeachText(
                stringResource(R.string.assessment_to_reinforce),
                Modifier.semantics { heading() },
                style = TeachTheme.typography.ui.title3,
            )
            failedKeys.forEachIndexed { i, key ->
                val name = map?.skillName(key) ?: stringResource(R.string.assessment_question_number, i + 1)
                val words = stringResource(R.string.lesson_summary_review)
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = TeachTheme.layout.minTouchTarget)
                        .semantics(mergeDescendants = true) { contentDescription = "$name: $words" },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
                ) {
                    TeachIcon(TeachIcons.MinusCircle, contentDescription = null, tint = colors.partial)
                    Column(Modifier.weight(1f)) {
                        TeachText(name, style = TeachTheme.typography.ui.bodyL)
                        TeachText(words, style = TeachTheme.typography.ui.body, color = colors.inkSoft)
                    }
                }
            }
        }
        TeachText(
            stringResource(R.string.assessment_now_title),
            Modifier.semantics { heading() },
            style = TeachTheme.typography.ui.title3,
        )
        TeachText(stringResource(R.string.assessment_now_counts), style = TeachTheme.typography.ui.body)
        TeachText(
            stringResource(
                if (failedKeys.isNotEmpty()) {
                    R.string.assessment_now_levels_down
                } else {
                    R.string.assessment_now_levels_none
                },
            ),
            style = TeachTheme.typography.ui.body,
        )
        if (repeatKnown) {
            TeachText(
                if (availableAt != null) {
                    stringResource(R.string.assessment_now_retry_when, formatAvailableAt(availableAt, now))
                } else {
                    stringResource(R.string.assessment_now_retry_24h)
                },
                style = TeachTheme.typography.ui.body,
            )
        }
    }
}

/**
 * The closing job is done but the backend still has no `assessment_result`: nothing is shown as a result, and there is no
 * spinner. The copy is the one of a job that could not grade everything (assessment-lessons.md 6.4), with "Riprova".
 */
@Composable
private fun MissingResult(onRetry: () -> Unit) {
    TeachStatusPanel(
        StatusVariant.Info,
        stringResource(R.string.assessment_failed_title),
        body = stringResource(R.string.assessment_failed_body_assessment),
        extra = {
            TeachButton(stringResource(R.string.completion_retry), onRetry, variant = ButtonVariant.Secondary)
        },
    )
}
