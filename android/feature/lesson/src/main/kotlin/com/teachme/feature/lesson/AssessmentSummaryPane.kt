package com.teachme.feature.lesson

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.res.stringResource
import com.teachme.core.model.GlossaryTerm

/** The closing screen of a diagnostic or an assessment: the data of [AssessmentSummaryView] from the lesson state. */
@Composable
internal fun AssessmentSummaryPane(
    ready: LessonUiState.Ready,
    title: String,
    vm: LessonViewModel,
    onClose: () -> Unit,
    onAsk: (String) -> Unit,
    onOpenTerm: (GlossaryTerm) -> Unit,
    backToTopic: () -> Unit,
) {
    val lesson = ready.lesson
    val result = lesson?.assessmentResult
    val data =
        remember(ready.sections, ready.saved, ready.skills, result, lesson?.kind, ready.resultCheck, ready.repeat) {
            AssessmentSummaryData(
                kind = ready.kind,
                objective = ready.document.objective,
                result = result,
                skills = ready.skills,
                branchKey = lesson?.branchKey,
                skillKeys = lesson?.skillKeys.orEmpty(),
                resultChecked = ready.resultCheck == ResultCheck.Checked,
                repeat = ready.repeat,
                rows = assessmentRows(ready.sections, { ready.exercise(it) }, result?.integratedPassed),
                answers =
                    reviewedAnswers(
                        ready.sections,
                        { ready.exercise(it) },
                    ) { ready.document.glossaryEntry(it)?.term },
            )
        }
    val ask = stringResource(R.string.assessment_ask_done, title)
    AssessmentSummaryView(
        data = data,
        completion = ready.completion,
        closedElsewhere = ready.closedElsewhere,
        onNextStep = backToTopic,
        onSeeMap = {
            vm.requestProgressTab()
            onClose()
        },
        onAskTutor = { onAsk(ask) },
        onOpenTerm = onOpenTerm,
        onSeeRegister = {
            vm.requestProgressTab()
            onClose()
        },
        onRetrySend = vm::retryCompletion,
        onRetryJob = vm::retryCompletionJob,
        onRetryResult = vm::retryResult,
    )
}
