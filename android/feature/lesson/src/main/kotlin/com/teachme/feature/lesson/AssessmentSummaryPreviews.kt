package com.teachme.feature.lesson

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.AssessmentResult
import com.teachme.core.model.AssessmentStatus
import com.teachme.core.model.JobError
import com.teachme.core.model.JobProgress
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LessonKind
import com.teachme.core.model.TopicJob
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.render.ExerciseStates
import com.teachme.sdui.render.LocalSdui
import com.teachme.sdui.render.SduiEnvironment
import com.teachme.sdui.render.SduiHost
import java.time.Instant

private object PreviewHost : SduiHost {
    override fun openTerm(key: String) = Unit

    override fun openSource(key: String) = Unit

    override fun openUrl(url: String) = Unit

    override fun askAgent(promptHint: String) = Unit

    override fun openLesson(lessonId: String) = Unit

    override fun lessonLinkTarget(lessonId: String) = null

    override fun copyText(text: String) = Unit
}

private object PreviewStates : ExerciseStates {
    override fun get(blockId: String) = ExerciseState()

    override fun update(
        blockId: String,
        transform: (ExerciseState) -> ExerciseState,
    ) = Unit

    override fun isLocked(blockId: String) = false
}

private fun sample(
    kind: LessonKind,
    result: AssessmentResult? = null,
    skills: SummarySkills = SummarySkills.Loaded(sampleTreeMap()),
) = AssessmentSummaryData(
    kind = kind,
    objective = "Saper prevedere se una variabile è ancora utilizzabile dopo l'assegnamento.",
    result = result,
    skills = skills,
    branchKey = "fundamentals",
    skillKeys = listOf("own", "ref", "life"),
    rows =
        listOf(
            AssessmentRow("q1", 1, "own", false, AssessmentVerdict.Correct),
            AssessmentRow("q2", 2, "ref", false, AssessmentVerdict.Review),
            AssessmentRow("p", 3, null, true, AssessmentVerdict.Review),
        ),
    answers =
        listOf(
            ReviewedAnswer(
                "d1",
                "Che cosa succede dopo `let b = a;`?",
                "Una copia.",
                AssessmentVerdict.Review,
                "Non proprio.",
            ),
        ),
)

@Composable
private fun Host(
    data: AssessmentSummaryData,
    completion: CompletionUi = CompletionUi.Done(emptyList(), emptyList(), 0),
    dark: Boolean = false,
) = TeachTheme(darkTheme = dark) {
    val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
    CompositionLocalProvider(LocalSdui provides SduiEnvironment(doc, PreviewHost, PreviewStates)) {
        AssessmentSummaryView(data, completion, false, {}, {}, {}, {}, {}, {}, {})
    }
}

private fun previewJob(
    status: JobStatus,
    step: String? = null,
    errorCode: String? = null,
) = TopicJob(
    id = "j",
    topicId = "t",
    kind = "lesson_completion",
    status = status,
    progress = step?.let { JobProgress(it, null) },
    error = errorCode?.let { JobError(it, "dettaglio tecnico") },
    result = null,
    attempt = 1,
    createdAt = Instant.EPOCH,
    startedAt = null,
    finishedAt = null,
    lessonId = "l",
)

private val runningJob = previewJob(JobStatus.Running, step = "assessing")

@Preview(name = "Diagnostic light", showBackground = true, widthDp = 840, heightDp = 900)
@Composable
private fun DiagnosticLight() = Host(sample(LessonKind.Diagnostic))

@Preview(name = "Diagnostic dark", showBackground = true, widthDp = 360, heightDp = 900)
@Composable
private fun DiagnosticDark() = Host(sample(LessonKind.Diagnostic), dark = true)

@Preview(name = "Diagnostic running", showBackground = true, widthDp = 360, heightDp = 400)
@Composable
private fun DiagnosticRunning() = Host(sample(LessonKind.Diagnostic), CompletionUi.Running(runningJob))

@Preview(name = "Branch passed light", showBackground = true, widthDp = 840, heightDp = 900)
@Composable
private fun BranchPassedLight() =
    Host(sample(LessonKind.BranchAssessment, AssessmentResult(AssessmentStatus.Passed, emptyList(), true)))

@Preview(name = "Branch failed light", showBackground = true, widthDp = 840, heightDp = 1100)
@Composable
private fun BranchFailedLight() =
    Host(sample(LessonKind.BranchAssessment, AssessmentResult(AssessmentStatus.Failed, listOf("ref"), false)))

@Preview(name = "Final failed dark", showBackground = true, widthDp = 360, heightDp = 1100)
@Composable
private fun FinalFailedDark() =
    Host(
        sample(LessonKind.FinalAssessment, AssessmentResult(AssessmentStatus.Failed, listOf("ref"), null)),
        dark = true,
    )

@Preview(name = "Job failed", showBackground = true, widthDp = 360, heightDp = 500)
@Composable
private fun JobFailed() =
    Host(
        sample(LessonKind.FinalAssessment),
        CompletionUi.Failed(previewJob(JobStatus.Failed, errorCode = "timeout")),
    )
