package com.teachme.feature.lesson

import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.ChatEvent
import com.teachme.core.model.JobStatus
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.UnreachableReason
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** The topic-level read of the next step that feeds the `PathStepCard` (socratic-flow.md 2 and 3). */
@OptIn(ExperimentalCoroutinesApi::class)
class PathStepViewModelTest {
    private val steps = FakeNextSteps()
    private val skills = FakeMapSkills()
    private val lessons = FakeLessons()

    @Before
    fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun vm() = NextStepViewModel("T1", steps, skills, lessons)

    private fun generating(jobId: String? = "J1") =
        step(NextStepKind.Wait, NextStepReason.SkillsGenerating, branchKey = null, jobId = jobId)

    private fun toConfirm() = step(NextStepKind.ConfirmSkills, NextStepReason.SkillsToConfirm, branchKey = null)

    private fun jobs(status: JobStatus) {
        lessons.jobs = ApiResult.Success(listOf(job("skill_decomposition", status, id = "J1")))
    }

    private suspend fun TestScope.ready(vm: NextStepViewModel) {
        vm.setVisible(true)
        runCurrent()
    }

    @Test
    fun `a running decomposition job is the generating state`() =
        runTest {
            steps.next = ApiResult.Success(generating())
            jobs(JobStatus.Running)
            val vm = vm()
            ready(vm)
            assertEquals(GenerationJob.Active, vm.state.value.generation)
            assertEquals(PathStep.Generating, pathStepOf(true, vm.state.value))
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a failed decomposition job is the failed state`() =
        runTest {
            steps.next = ApiResult.Success(generating())
            jobs(JobStatus.Failed)
            val vm = vm()
            ready(vm)
            assertEquals(PathStep.Failed, pathStepOf(true, vm.state.value))
            vm.viewModelScope.cancel()
        }

    @Test
    fun `no job after the two bounded reloads is the stalled state, with a spinner until then`() =
        runTest {
            steps.next = ApiResult.Success(generating(jobId = null))
            val vm = vm()
            ready(vm)
            assertEquals(1, steps.gets)
            assertEquals(PathStep.Generating, pathStepOf(true, vm.state.value))
            advanceTimeBy(3_001)
            runCurrent()
            assertEquals(2, steps.gets)
            assertEquals(PathStep.Generating, pathStepOf(true, vm.state.value))
            advanceTimeBy(3_001)
            runCurrent()
            assertEquals(3, steps.gets)
            assertEquals(PathStep.Stalled, pathStepOf(true, vm.state.value))
            // Bounded: nothing more is read by itself.
            advanceTimeBy(60_000)
            runCurrent()
            assertEquals(3, steps.gets)
            vm.viewModelScope.cancel()
        }

    private suspend fun TestScope.stalled(vm: NextStepViewModel) {
        steps.next = ApiResult.Success(generating(jobId = null))
        ready(vm)
        advanceTimeBy(6_002)
        runCurrent()
        assertEquals(GenerationJob.Stalled, vm.state.value.generation)
    }

    @Test
    fun `a retry from stalled that finds a job goes back to active`() =
        runTest {
            val vm = vm()
            stalled(vm)
            steps.next = ApiResult.Success(generating())
            jobs(JobStatus.Queued)
            vm.retry()
            // The card keeps what it says until the answer is there.
            assertEquals(GenerationJob.Stalled, vm.state.value.generation)
            runCurrent()
            assertEquals(GenerationJob.Active, vm.state.value.generation)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a retry from stalled that finds no job reads once and stays stalled`() =
        runTest {
            val vm = vm()
            stalled(vm)
            val gets = steps.gets
            vm.retry()
            runCurrent()
            advanceTimeBy(60_000)
            runCurrent()
            assertEquals(gets + 1, steps.gets)
            assertEquals(GenerationJob.Stalled, vm.state.value.generation)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a failed job retried elsewhere and running again goes back to active`() =
        runTest {
            steps.next = ApiResult.Success(generating())
            jobs(JobStatus.Failed)
            val vm = vm()
            ready(vm)
            assertEquals(GenerationJob.Failed, vm.state.value.generation)
            jobs(JobStatus.Running)
            vm.refresh()
            runCurrent()
            assertEquals(GenerationJob.Active, vm.state.value.generation)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a failed job stays failed when the jobs cannot be read`() =
        runTest {
            steps.next = ApiResult.Success(generating())
            jobs(JobStatus.Failed)
            val vm = vm()
            ready(vm)
            lessons.jobs = ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout))
            vm.refresh()
            runCurrent()
            assertEquals(GenerationJob.Failed, vm.state.value.generation)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a job that appears after stalled is active even when the jobs cannot be read`() =
        runTest {
            val vm = vm()
            stalled(vm)
            steps.next = ApiResult.Success(generating())
            lessons.jobs = ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout))
            vm.retry()
            runCurrent()
            assertEquals(GenerationJob.Active, vm.state.value.generation)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a topic-level event reads the step with no tab involved and the proposal replaces generating`() =
        runTest {
            steps.next = ApiResult.Success(generating())
            jobs(JobStatus.Running)
            val vm = vm()
            ready(vm)
            steps.next = ApiResult.Success(toConfirm())
            jobs(JobStatus.Succeeded)
            vm.onEvent(ChatEvent.JobUpdated(job("skill_decomposition", JobStatus.Succeeded, id = "J1")))
            runCurrent()
            assertEquals(PathStep.Proposed, pathStepOf(true, vm.state.value))
            assertEquals(NextStepEffect.ProposalReady, vm.effects.first())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a proposal found on a cold open is not announced, a second one for the same job neither`() =
        runTest {
            steps.next = ApiResult.Success(toConfirm())
            val vm = vm()
            ready(vm)
            vm.refresh()
            runCurrent()
            assertEquals(PathStep.Proposed, pathStepOf(true, vm.state.value))

            // A live generating -> proposed is announced once for its job.
            steps.next = ApiResult.Success(generating())
            vm.refresh()
            runCurrent()
            steps.next = ApiResult.Success(toConfirm())
            vm.refresh()
            runCurrent()
            assertEquals(NextStepEffect.ProposalReady, vm.effects.first())
            steps.next = ApiResult.Success(generating())
            vm.refresh()
            runCurrent()
            steps.next = ApiResult.Success(toConfirm())
            vm.refresh()
            runCurrent()
            assertNoMoreEffects(vm)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `two generations without a job id are announced each, not mistaken for one`() =
        runTest {
            val vm = vm()
            steps.next = ApiResult.Success(generating(jobId = null))
            ready(vm)
            steps.next = ApiResult.Success(toConfirm())
            vm.refresh()
            runCurrent()
            assertEquals(NextStepEffect.ProposalReady, vm.effects.first())
            steps.next = ApiResult.Success(generating(jobId = null))
            vm.refresh()
            runCurrent()
            steps.next = ApiResult.Success(toConfirm())
            vm.refresh()
            runCurrent()
            assertEquals(NextStepEffect.ProposalReady, vm.effects.first())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `two generations with different job ids are announced each`() =
        runTest {
            val vm = vm()
            jobs(JobStatus.Running)
            steps.next = ApiResult.Success(generating(jobId = "J1"))
            ready(vm)
            steps.next = ApiResult.Success(toConfirm())
            vm.refresh()
            runCurrent()
            assertEquals(NextStepEffect.ProposalReady, vm.effects.first())
            steps.next = ApiResult.Success(generating(jobId = "J2"))
            vm.refresh()
            runCurrent()
            steps.next = ApiResult.Success(toConfirm())
            vm.refresh()
            runCurrent()
            assertEquals(NextStepEffect.ProposalReady, vm.effects.first())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a retried decomposition never shows the old failure for its new job`() =
        runTest {
            val vm = vm()
            steps.next = ApiResult.Success(generating(jobId = "J1"))
            jobs(JobStatus.Failed)
            ready(vm)
            assertEquals(GenerationJob.Failed, vm.state.value.generation)
            val seen = mutableListOf<Pair<String?, GenerationJob>>()
            backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
                vm.state.collect { seen += it.step?.jobId to it.generation }
            }
            steps.next = ApiResult.Success(generating(jobId = "J2"))
            lessons.jobs = ApiResult.Success(listOf(job("skill_decomposition", JobStatus.Running, id = "J2")))
            vm.refresh()
            runCurrent()
            assertEquals(GenerationJob.Active, vm.state.value.generation)
            assertTrue(seen.none { it.first == "J2" && it.second == GenerationJob.Failed })
            vm.viewModelScope.cancel()
        }

    private suspend fun assertNoMoreEffects(vm: NextStepViewModel) {
        val next = kotlinx.coroutines.withTimeoutOrNull(1) { vm.effects.first() }
        assertNull(next)
    }

    @Test
    fun `the pointer exists only for a ready socratic topic and for the two steps of the path`() {
        val proposed = NextStepUiState(step = toConfirm())
        assertEquals(PathStep.Proposed, pathStepOf(true, proposed))
        assertNull(pathStepOf(false, proposed))
        assertNull(pathStepOf(true, NextStepUiState()))
        assertNull(pathStepOf(true, NextStepUiState(step = diagnostic())))
        assertNull(
            pathStepOf(true, NextStepUiState(step = step(NextStepKind.Wait, NextStepReason.LessonGenerating))),
        )
        assertEquals(
            PathStep.Stalled,
            pathStepOf(true, NextStepUiState(step = generating(null), generation = GenerationJob.Stalled)),
        )
    }

    @Test
    fun `after the confirmation the old step goes away until the new one is read`() =
        runTest {
            steps.next = ApiResult.Success(toConfirm())
            val vm = vm()
            ready(vm)
            assertEquals(
                NextStepKind.ConfirmSkills,
                vm.state.value.step
                    ?.kind,
            )
            steps.next = ApiResult.Success(diagnostic())
            vm.onMapConfirmed()
            // Before the answer: the skeleton, never the previous step.
            assertNull(vm.state.value.step)
            assertEquals(NextStepLoad.Loading, vm.state.value.load)
            runCurrent()
            assertEquals(
                NextStepKind.Diagnostic,
                vm.state.value.step
                    ?.kind,
            )
            assertTrue(vm.state.value.load == NextStepLoad.Ready)
            vm.viewModelScope.cancel()
        }
}
