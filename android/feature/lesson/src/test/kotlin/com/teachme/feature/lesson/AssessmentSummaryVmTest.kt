package com.teachme.feature.lesson

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AssessmentResult
import com.teachme.core.model.AssessmentStatus
import com.teachme.core.model.Attempt
import com.teachme.core.model.AttemptGrade
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.InMemoryTopicTabInbox
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LessonCompletion
import com.teachme.core.model.LessonKind
import com.teachme.core.model.LessonStatus
import com.teachme.core.model.LessonView
import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.NextStepRepository
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillsRepository
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia
import com.teachme.core.model.TutoringMode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestResult
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.time.Instant

private const val DIAGNOSTIC =
    """{"catalog_version":1,"title":"Diagnosi","objective":"","estimated_minutes":8,
        "glossary":[],"sources":[],"blocks":[
        {"id":"h1","type":"heading","level":1,"text":"Diagnosi"},
        {"id":"d1","type":"open_answer","question":"Uno?","purpose":"diagnostic","difficulty":"medium","max_chars":300},
        {"id":"d2","type":"open_answer","question":"Due?","purpose":"diagnostic","difficulty":"hard","max_chars":300}]}"""

private class CooldownNextSteps : NextStepRepository {
    var step: NextStep? = null
    var calls = 0

    override suspend fun getNextStep(topicId: String): ApiResult<NextStep> {
        calls++
        return step?.let { ApiResult.Success(it) } ?: ApiResult.Failure(ApiFailure.NotFound)
    }

    override suspend fun start(
        topicId: String,
        kind: NextStepKind,
        branchKey: String?,
        via: StepVia,
    ): ApiResult<StartedStep> = ApiResult.Failure(ApiFailure.NotFound)
}

private fun step(
    kind: NextStepKind,
    reason: NextStepReason,
    at: Instant? = null,
) = NextStep(kind, reason, "fundamentals", null, null, at, null, emptyList(), null)

private class FakeSkills : SkillsRepository {
    var result: ApiResult<SkillMap> = ApiResult.Success(sampleTreeMap())
    var calls = 0

    override suspend fun getSkillMap(topicId: String): ApiResult<SkillMap> {
        calls++
        return result
    }

    override suspend fun confirm(
        topicId: String,
        version: Int,
    ): ApiResult<SkillMap> = result
}

/** The summary of a closed diagnostic: the skills are read once the closing job is done, whichever way it got there. */
@OptIn(ExperimentalCoroutinesApi::class)
class AssessmentSummaryVmTest {
    private val backend = FakeLessons()
    private val queue = MemoryQueue()
    private val skills = FakeSkills()
    private val nextSteps = CooldownNextSteps()
    private val created = mutableListOf<LessonViewModel>()

    @Before fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After fun tearDown() = Dispatchers.resetMain()

    private fun vmTest(body: suspend TestScope.() -> Unit): TestResult =
        runTest {
            try {
                body()
            } finally {
                created.forEach { it.viewModelScope.cancel() }
            }
        }

    private fun graded(
        id: String,
        outcome: AttemptOutcome,
        feedback: String,
    ) = Attempt(
        "$id-1",
        id,
        "open_answer",
        1,
        buildJsonObject { put("text", "Risposta a $id.") },
        outcome,
        AttemptGrade(outcome, feedback, null, null, false),
        Instant.ofEpochMilli(1_000),
    )

    private fun open(
        kind: LessonKind,
        jobStatus: JobStatus,
        result: AssessmentResult? = null,
    ) {
        val lesson =
            lesson().copy(
                kind = kind,
                status = LessonStatus.Completed,
                tutoringMode = TutoringMode.Socratic,
                assessmentResult = result,
            )
        val attempts =
            listOf(graded("d1", AttemptOutcome.Correct, "Bene."), graded("d2", AttemptOutcome.Incorrect, "No."))
        val completion =
            LessonCompletion(
                job("lesson_completion", jobStatus, id = "C1", lessonId = "L1"),
                emptyList(),
                emptyList(),
                0,
            )
        backend.view = ApiResult.Success(LessonView(lesson, DIAGNOSTIC, attempts, completion))
        attempts.forEach { backend.store[Triple("L1", it.blockId, it.attemptNumber)] = it }
    }

    private fun vm() =
        LessonViewModel(
            SavedStateHandle(mapOf("key" to "L1")),
            FakeSource(null),
            FakeStore(),
            FakeLogger(),
            ImmediateDispatchers(),
            backend,
            AttemptSyncer(
                backend,
                queue,
                com.teachme.core.model
                    .ManualUserScopes(),
            ),
            HighlightSyncer(
                backend,
                MemoryHighlightStore(),
                com.teachme.core.model
                    .ManualUserScopes(),
            ),
            StrokeSyncer(
                backend,
                MemoryStrokeStore(),
                com.teachme.core.model
                    .ManualUserScopes(),
            ),
            queue,
            InMemoryTopicTabInbox(),
            skills,
            nextSteps,
            CreditTrackingMonitor(),
        ).also { created += it }

    private fun ready(vm: LessonViewModel) = vm.state.value as LessonUiState.Ready

    @Test fun `a closed diagnostic reads the skills once its job is done`() =
        vmTest {
            open(LessonKind.Diagnostic, JobStatus.Succeeded)
            val vm = vm()
            runCurrent()
            runCurrent()
            assertTrue(ready(vm).skills is SummarySkills.Loaded)
            assertEquals(1, skills.calls)
            // The graded answers are there for "Rivedi le tue risposte", with the feedback.
            val answers = reviewedAnswers(ready(vm).sections, { ready(vm).exercise(it) })
            assertEquals(listOf("Bene.", "No."), answers.map { it.feedback })
            assertEquals("Risposta a d1.", answers.first().answer)
        }

    @Test fun `the skills are not read while the job runs or fails`() =
        vmTest {
            open(LessonKind.Diagnostic, JobStatus.Running)
            val vm = vm()
            runCurrent()
            assertEquals(SummarySkills.Idle, ready(vm).skills)
            assertEquals(0, skills.calls)
        }

    @Test fun `a failed skills request leaves the starting point on the map`() =
        vmTest {
            skills.result = ApiResult.Failure(ApiFailure.NotFound)
            open(LessonKind.Diagnostic, JobStatus.Succeeded)
            val vm = vm()
            runCurrent()
            runCurrent()
            assertEquals(SummarySkills.Failed, ready(vm).skills)
            assertEquals(1, skills.calls)
        }

    @Test fun `an ordinary lesson never reads the skills for its summary`() =
        vmTest {
            open(LessonKind.Lesson, JobStatus.Succeeded)
            val vm = vm()
            runCurrent()
            runCurrent()
            assertEquals(SummarySkills.Idle, ready(vm).skills)
            assertEquals(0, skills.calls)
        }

    @Test fun `a done job with no result reads the lesson once more and then stops`() =
        vmTest {
            open(LessonKind.BranchAssessment, JobStatus.Succeeded)
            val vm = vm()
            runCurrent()
            runCurrent()
            assertEquals(ResultCheck.Checked, ready(vm).resultCheck)
            assertEquals(2, backend.getCalls)
            // No loop: the state stays as it is until the learner asks again.
            runCurrent()
            assertEquals(2, backend.getCalls)
            // "Riprova" reads again, and a result that has arrived is picked up.
            open(LessonKind.BranchAssessment, JobStatus.Succeeded, AssessmentResult(AssessmentStatus.Passed))
            vm.retryResult()
            runCurrent()
            runCurrent()
            assertEquals(3, backend.getCalls)
            assertEquals(AssessmentStatus.Passed, ready(vm).lesson?.assessmentResult?.status)
        }

    @Test fun `a result that is there is not read again, and a diagnostic has none to wait for`() =
        vmTest {
            open(LessonKind.FinalAssessment, JobStatus.Succeeded, AssessmentResult(AssessmentStatus.Passed))
            val vm = vm()
            runCurrent()
            runCurrent()
            assertEquals(ResultCheck.Idle, ready(vm).resultCheck)
            assertEquals(1, backend.getCalls)
        }

    @Test fun `a failed branch assessment reads the cooldown from the next step`() =
        vmTest {
            val at = Instant.parse("2026-12-07T09:00:00Z")
            nextSteps.step = step(NextStepKind.Wait, NextStepReason.AssessmentCooldown, at)
            open(
                LessonKind.BranchAssessment,
                JobStatus.Succeeded,
                AssessmentResult(AssessmentStatus.Failed, listOf("a")),
            )
            val vm = vm()
            runCurrent()
            runCurrent()
            assertEquals(SummaryRepeat.Known(at), ready(vm).repeat)
            assertEquals(1, nextSteps.calls)
        }

    @Test fun `any other next step gives no time, and a passed branch never asks`() =
        vmTest {
            nextSteps.step = step(NextStepKind.Lesson, NextStepReason.BranchReady, Instant.EPOCH)
            open(LessonKind.BranchAssessment, JobStatus.Succeeded, AssessmentResult(AssessmentStatus.Failed))
            val vm = vm()
            runCurrent()
            runCurrent()
            assertEquals(SummaryRepeat.Known(null), ready(vm).repeat)
        }

    @Test fun `a passed branch does not read the next step`() =
        vmTest {
            open(LessonKind.BranchAssessment, JobStatus.Succeeded, AssessmentResult(AssessmentStatus.Passed))
            val vm = vm()
            runCurrent()
            runCurrent()
            assertEquals(0, nextSteps.calls)
        }
}
