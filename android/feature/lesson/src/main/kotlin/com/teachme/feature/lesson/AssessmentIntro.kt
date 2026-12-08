package com.teachme.feature.lesson

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.model.LessonKind

/**
 * Step 0 of a diagnostic or assessment lesson: a static panel with the title and what to expect (assessment-lessons.md
 * sections 3.1, 4 and 5). It is drawn by the app, not part of the document.
 */
@Composable
internal fun AssessmentIntroPanel(
    item: LessonItem.AssessmentIntro,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    Column(
        modifier
            .fillMaxWidth()
            .background(colors.surface, TeachTheme.shapes.md)
            .border(BorderStroke(TeachTheme.stroke.hairline, colors.line), TeachTheme.shapes.md)
            .padding(TeachTheme.spacing.md),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
    ) {
        TeachText(item.title, style = TeachTheme.typography.ui.title3, color = colors.ink)
        val body: List<Int> =
            when (item.kind) {
                LessonKind.Diagnostic ->
                    listOf(R.string.assessment_intro_diagnostic_1, R.string.assessment_intro_diagnostic_2)
                LessonKind.BranchAssessment ->
                    listOf(
                        R.string.assessment_intro_branch_1,
                        R.string.assessment_intro_branch_2,
                        R.string.assessment_intro_branch_3,
                        R.string.assessment_intro_outcome_at_end,
                    )
                else ->
                    listOf(
                        R.string.assessment_intro_final_1,
                        R.string.assessment_intro_final_2,
                        R.string.assessment_intro_final_3,
                        R.string.assessment_intro_outcome_at_end,
                    )
            }
        body.forEach { TeachText(stringResource(it), style = TeachTheme.typography.ui.bodyL, color = colors.ink) }
        if (item.kind == LessonKind.Diagnostic) {
            // Branched maps only: the other branches have their own diagnosis later (socratic-flow.md 6).
            if (item.branched) {
                TeachText(
                    stringResource(R.string.assessment_intro_diagnostic_branch),
                    style = TeachTheme.typography.ui.bodyS,
                    color = colors.inkSoft,
                )
            }
            TeachText(
                stringResource(R.string.assessment_intro_diagnostic_note),
                style = TeachTheme.typography.ui.bodyS,
                color = colors.inkSoft,
            )
            if (item.minutes >= 1) {
                TeachText(
                    pluralStringResource(R.plurals.assessment_intro_minutes, item.minutes, item.minutes),
                    style = TeachTheme.typography.ui.bodyS,
                    color = colors.inkSoft,
                )
            }
        }
    }
}

/** The quiet line above the first card of an assessment reopened more than a day after its last answer. */
@Composable
internal fun LateReopenLine(modifier: Modifier = Modifier) {
    TeachText(
        stringResource(R.string.assessment_late_reopen),
        modifier.fillMaxWidth().padding(bottom = TeachTheme.spacing.sm),
        style = TeachTheme.typography.ui.body,
        color = TeachTheme.colors.inkSoft,
    )
}

@Composable
private fun IntroSample(
    kind: LessonKind,
    dark: Boolean,
) = TeachTheme(darkTheme = dark) {
    Column(Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md)) {
        AssessmentIntroPanel(LessonItem.AssessmentIntro(kind, "Diagnosi: Ownership", 10))
    }
}

@Preview(name = "Intro diagnostic", widthDp = 600, showBackground = true)
@Composable
private fun IntroDiagnosticPreview() = IntroSample(LessonKind.Diagnostic, false)

@Preview(name = "Intro diagnostic, branched map, dark", widthDp = 600, showBackground = true)
@Composable
private fun IntroDiagnosticBranchedPreview() =
    TeachTheme(darkTheme = true) {
        Column(Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md)) {
            AssessmentIntroPanel(
                LessonItem.AssessmentIntro(LessonKind.Diagnostic, "Diagnosi: Ownership", 10, branched = true),
            )
        }
    }

@Preview(name = "Intro branch assessment", widthDp = 600, showBackground = true)
@Composable
private fun IntroBranchPreview() = IntroSample(LessonKind.BranchAssessment, false)

@Preview(name = "Intro final assessment, dark", widthDp = 600, showBackground = true)
@Composable
private fun IntroFinalDarkPreview() = IntroSample(LessonKind.FinalAssessment, true)
