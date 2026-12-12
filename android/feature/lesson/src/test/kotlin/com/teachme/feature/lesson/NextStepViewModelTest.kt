package com.teachme.feature.lesson

import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiError
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.ChatEvent
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LoadError
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.SessionOpenedFrom
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionStatus
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class NextStepViewModelTest {
    private val steps = FakeNextSteps()
    private val skills = FakeMapSkills()

    @Before
    fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private val lessons = FakeLessons()

    private fun vm() = NextStepViewModel("T1", steps, skills, lessons)

    private fun refused(
        http: Int,
        code: String,
    ) = ApiResult.Failure(ApiFailure.Unexpected(http, ApiError(code, "m")))

    @Test
    fun `nothing is read until the card is on screen, then the step and the branch name are`() =
        runTest {
            val vm = vm()
            vm.refresh()
            runCurrent()
            assertEquals(0, steps.gets)
            vm.setVisible(true)
            runCurrent()
            val s = vm.state.value
            assertEquals(NextStepLoad.Ready, s.load)
            assertEquals(NextStepKind.Diagnostic, s.step?.kind)
            assertEquals("Fondamenti del linguaggio", s.branchName)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `confirming the skills on this device marks the landing and the card handles it once`() =
        runTest {
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.onMapConfirmed(landing = true)
            assertTrue(vm.state.value.landingPending)
            assertNull(vm.state.value.step)
            runCurrent()
            assertTrue(vm.state.value.landingPending)
            vm.onLandingHandled()
            assertEquals(false, vm.state.value.landingPending)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a failed read after the confirmation drops the pending announcement`() =
        runTest {
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            steps.next = refused(500, "boom")
            vm.onMapConfirmed(landing = true)
            runCurrent()
            assertTrue(vm.state.value.load is NextStepLoad.Failed)
            assertEquals(false, vm.state.value.landingPending)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `leaving the screen before a card is drawn drops the pending announcement`() =
        runTest {
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.onMapConfirmed(landing = true)
            assertTrue(vm.state.value.landingPending)
            vm.setVisible(false)
            runCurrent()
            assertEquals(false, vm.state.value.landingPending)
            vm.setVisible(true)
            runCurrent()
            assertEquals(false, vm.state.value.landingPending)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a confirmation seen from another device or a refusal does not ask for the announcement`() =
        runTest {
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.onMapConfirmed()
            assertEquals(false, vm.state.value.landingPending)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a flat map has no branch name and says so for the final assessment wording`() =
        runTest {
            skills.map = ApiResult.Success(sampleFlatMap())
            steps.next =
                ApiResult.Success(
                    step(NextStepKind.FinalAssessment, NextStepReason.TopicReady, BOTH_WAYS, branchKey = null),
                )
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            assertNull(vm.state.value.branchName)
            assertTrue(vm.state.value.flat)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a map that cannot be read leaves the title without a branch name, the step still shows`() =
        runTest {
            skills.map = ApiResult.Failure(ApiFailure.Unexpected(500))
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            assertNull(vm.state.value.branchName)
            assertNotNull(vm.state.value.step)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `the first failure is the error state, a later one keeps the step on screen`() =
        runTest {
            steps.next = ApiResult.Failure(ApiFailure.Unexpected(500))
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            assertEquals(NextStepLoad.Failed(LoadError.Server), vm.state.value.load)
            assertNull(vm.state.value.step)
            steps.next = ApiResult.Success(lessonStep())
            vm.retry()
            runCurrent()
            assertEquals(NextStepLoad.Ready, vm.state.value.load)
            steps.next = ApiResult.Failure(ApiFailure.Unexpected(500))
            vm.refresh()
            runCurrent()
            assertEquals(
                NextStepKind.Lesson,
                vm.state.value.step
                    ?.kind,
            )
            assertEquals(NextStepLoad.Ready, vm.state.value.load)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `no active skills is its own state, not the error state`() =
        runTest {
            steps.next = refused(409, "no_active_skills")
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            assertTrue(vm.state.value.noActiveSkills)
            assertNull(vm.state.value.step)
            assertEquals(NextStepLoad.Ready, vm.state.value.load)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a way is started with the kind and branch of the step shown and the lesson job goes to the host`() =
        runTest {
            val job = job("lesson_generation", JobStatus.Queued, id = "G9")
            steps.started = ApiResult.Success(StartedStep.Lesson(job))
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            steps.next = ApiResult.Success(step(NextStepKind.Wait, NextStepReason.LessonGenerating, jobId = "G9"))
            vm.start(StepVia.Lesson)
            assertEquals(StepVia.Lesson, vm.state.value.starting)
            runCurrent()
            assertEquals(listOf(Triple(NextStepKind.Diagnostic, "fundamentals", StepVia.Lesson)), steps.starts)
            assertEquals(NextStepEffect.LessonStarted(job), vm.effects.first())
            assertNull(vm.state.value.starting)
            // The step is read again: it is now the waiting card.
            assertEquals(
                NextStepKind.Wait,
                vm.state.value.step
                    ?.kind,
            )
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a second tap while a request is in flight sends nothing`() =
        runTest {
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.start(StepVia.Chat)
            vm.start(StepVia.Lesson)
            runCurrent()
            assertEquals(1, steps.starts.size)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a way the step does not offer is never sent`() =
        runTest {
            steps.next = ApiResult.Success(lessonStep())
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.start(StepVia.Chat)
            runCurrent()
            assertTrue(steps.starts.isEmpty())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `with a lesson id any way opens that lesson and sends nothing`() =
        runTest {
            steps.next = ApiResult.Success(diagnostic(StepVia.Chat, lessonId = "L7"))
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.start(StepVia.Chat)
            runCurrent()
            assertEquals(NextStepEffect.OpenLesson("L7"), vm.effects.first())
            vm.start(StepVia.Lesson)
            runCurrent()
            assertEquals(NextStepEffect.OpenLesson("L7"), vm.effects.first())
            assertTrue(steps.starts.isEmpty())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a chat answer opens the chat tab and hands over the session it opened`() =
        runTest {
            steps.started = ApiResult.Success(StartedStep.Chat(chatSession()))
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.start(StepVia.Chat)
            runCurrent()
            assertEquals(NextStepEffect.OpenChat(chatSession()), vm.effects.first())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `the dedicated errors each give their own notice, and the steps that changed are read again`() =
        runTest {
            val cases =
                listOf(
                    Triple("not_next_step", NextStepEffect.StepChanged, true),
                    Triple("session_active", NextStepEffect.SessionActive, false),
                    Triple("attempt_pending", NextStepEffect.AttemptPending, true),
                    Triple("assessment_locked", NextStepEffect.AssessmentLocked, true),
                )
            for ((code, effect, refetches) in cases) {
                steps.gets = 0
                steps.started = refused(409, code)
                val vm = vm()
                vm.setVisible(true)
                runCurrent()
                val before = steps.gets
                vm.start(StepVia.Chat)
                runCurrent()
                assertEquals(code, effect, vm.effects.first())
                assertEquals(code, if (refetches) before + 1 else before, steps.gets)
                assertNull(code, vm.state.value.actionError)
                vm.viewModelScope.cancel()
            }
        }

    @Test
    fun `skills not confirmed refetches in silence, the temporary 501 says not yet`() =
        runTest {
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            val before = steps.gets
            steps.started = refused(409, "skills_not_confirmed")
            vm.start(StepVia.Chat)
            runCurrent()
            assertEquals(before + 1, steps.gets)
            assertNull(vm.state.value.actionError)
            vm.viewModelScope.cancel()
            steps.started = refused(501, "not_implemented")
            val second = vm()
            second.setVisible(true)
            runCurrent()
            second.start(StepVia.Chat)
            runCurrent()
            assertEquals(NextStepEffect.NotAvailableYet, second.effects.first())
            assertNull(second.state.value.actionError)
            second.viewModelScope.cancel()
        }

    @Test
    fun `a conflict on a chat recheck start says the Tutor is busy and keeps the card`() =
        runTest {
            steps.next =
                ApiResult.Success(
                    step(NextStepKind.Recheck, NextStepReason.RecheckDue, BOTH_WAYS, StepVia.Chat),
                )
            steps.started = ApiResult.Failure(ApiFailure.Conflict)
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            val before = steps.gets
            vm.start(StepVia.Chat)
            runCurrent()
            assertEquals(NextStepEffect.TutorBusy, vm.effects.first())
            assertEquals(before, steps.gets)
            assertNull(vm.state.value.actionError)
            assertNull(vm.state.value.starting)
            assertEquals(
                NextStepKind.Recheck,
                vm.state.value.step
                    ?.kind,
            )
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a conflict on a step that has a lesson opens that lesson directly`() =
        runTest {
            steps.next = ApiResult.Success(diagnostic(StepVia.Chat))
            steps.started = ApiResult.Failure(ApiFailure.Conflict)
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            steps.next = ApiResult.Success(diagnostic(StepVia.Chat, lessonId = "L4"))
            vm.start(StepVia.Chat)
            runCurrent()
            assertEquals(NextStepEffect.OpenLesson("L4"), vm.effects.first())
            assertNull(vm.state.value.actionError)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a conflict on a step that has a job reads the lessons again so that its panel shows`() =
        runTest {
            steps.next = ApiResult.Success(diagnostic())
            steps.started = ApiResult.Failure(ApiFailure.Conflict)
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            steps.next = ApiResult.Success(step(NextStepKind.Wait, NextStepReason.LessonGenerating, jobId = "G1"))
            vm.start(StepVia.Chat)
            runCurrent()
            assertEquals(NextStepEffect.FollowJob, vm.effects.first())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a refresh keeps the branch name while the step is about the same branch`() =
        runTest {
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            assertEquals("Fondamenti del linguaggio", vm.state.value.branchName)
            skills.map = ApiResult.Failure(ApiFailure.Unexpected(500))
            vm.refresh()
            runCurrent()
            assertEquals("Fondamenti del linguaggio", vm.state.value.branchName)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a network failure keeps the card and offers a retry of the same way, the key refusal is a notice`() =
        runTest {
            steps.started = ApiResult.Failure(NETWORK_DOWN)
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.start(StepVia.Lesson)
            runCurrent()
            assertEquals(LoadError.Network, vm.state.value.actionError)
            assertEquals(StepVia.Lesson, vm.state.value.lastVia)
            assertNotNull(vm.state.value.step)
            steps.started = ApiResult.Failure(ApiFailure.LlmKeyMissing)
            vm.start(StepVia.Lesson)
            runCurrent()
            assertNotNull(vm.state.value.keyNotice)
            assertNull(vm.state.value.actionError)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a job of the topic or a resync reads the step again, only while the card is on screen`() =
        runTest {
            val vm = vm()
            vm.onEvent(ChatEvent.ResyncRequired)
            runCurrent()
            assertEquals(0, steps.gets)
            vm.setVisible(true)
            runCurrent()
            val base = steps.gets
            vm.onEvent(ChatEvent.JobUpdated(job("lesson_generation", JobStatus.Succeeded)))
            runCurrent()
            // A progress tick of a running job moves nothing.
            vm.onEvent(ChatEvent.JobUpdated(job("lesson_generation", JobStatus.Running, step = "writing")))
            runCurrent()
            vm.onEvent(ChatEvent.ResyncRequired)
            runCurrent()
            assertEquals(base + 2, steps.gets)
            vm.setVisible(false)
            vm.onEvent(ChatEvent.ResyncRequired)
            runCurrent()
            assertEquals(base + 2, steps.gets)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a closed tutor session reads the step again, an open one does not`() =
        runTest {
            // Issue #97: once the recheck question is answered and graded the session finishes, and the card must leave.
            fun recheck(
                status: TutorSessionStatus,
                topic: String = "T1",
            ) = TutorSession(
                id = "S1",
                topicId = topic,
                createdAt = java.time.Instant.EPOCH,
                finishedAt = null,
                mode = TutorSessionMode.Surprise,
                assessmentKind = null,
                branchKey = null,
                openedFrom = SessionOpenedFrom.NextStep,
                status = status,
                result = null,
            )
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            val base = steps.gets
            vm.onEvent(ChatEvent.SessionUpdated(recheck(TutorSessionStatus.Active)))
            // A session of another Topic says nothing about this step.
            vm.onEvent(ChatEvent.SessionUpdated(recheck(TutorSessionStatus.Finished, topic = "T2")))
            runCurrent()
            assertEquals(base, steps.gets)
            vm.onEvent(ChatEvent.SessionUpdated(recheck(TutorSessionStatus.Finished)))
            runCurrent()
            vm.onEvent(ChatEvent.SessionUpdated(recheck(TutorSessionStatus.Abandoned)))
            runCurrent()
            assertEquals(base + 2, steps.gets)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `generating a lesson is offered only on a lesson step with nothing to resume`() {
        assertTrue(NextStepUiState(step = lessonStep()).canGenerateLesson)
        assertTrue(!NextStepUiState(step = lessonStep("L1")).canGenerateLesson)
        assertTrue(!NextStepUiState(step = diagnostic()).canGenerateLesson)
        assertTrue(!NextStepUiState(step = lessonStep(), starting = StepVia.Lesson).canGenerateLesson)
        assertTrue(!NextStepUiState().canGenerateLesson)
        assertEquals(SkillMapStatus.Confirmed, sampleTreeMap().status)
    }

    @Test
    fun `a pending resume is dropped when the card leaves the screen`() =
        runTest {
            steps.started = ApiResult.Failure(ApiFailure.Conflict)
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.start(StepVia.Chat)
            vm.setVisible(false)
            runCurrent()
            steps.next = ApiResult.Success(diagnostic(StepVia.Chat, lessonId = "L9"))
            vm.setVisible(true)
            runCurrent()
            vm.start(StepVia.Lesson)
            runCurrent()
            // Only the explicit tap opens the lesson: nothing was queued by the dropped conflict.
            assertEquals(NextStepEffect.OpenLesson("L9"), vm.effects.first())
            assertTrue(
                vm.state.value.step
                    ?.lessonId == "L9",
            )
            vm.viewModelScope.cancel()
        }
}
