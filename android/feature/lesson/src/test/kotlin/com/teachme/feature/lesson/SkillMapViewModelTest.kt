package com.teachme.feature.lesson

import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.ChatEvent
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LoadError
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.SkillsRepository
import com.teachme.core.model.UnreachableReason
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class SkillMapViewModelTest {
    private class FakeSkills : SkillsRepository {
        var result: ApiResult<SkillMap> = ApiResult.Success(sampleTreeMap())
        var calls = 0
        var confirmResult: ApiResult<SkillMap> = ApiResult.Success(sampleMap(emptyList()))
        val confirmed = mutableListOf<Int>()

        override suspend fun getSkillMap(topicId: String): ApiResult<SkillMap> {
            calls++
            return result
        }

        override suspend fun confirm(
            topicId: String,
            version: Int,
        ): ApiResult<SkillMap> {
            confirmed += version
            return confirmResult
        }
    }

    private val skills = FakeSkills()
    private val lessons = FakeLessons()

    @Before
    fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun vm() = SkillMapViewModel("T1", skills, lessons)

    @Test
    fun `a confirmed map is shown with the percentages the backend served`() =
        runTest {
            val vm = vm()
            assertTrue(vm.state.value.loading)
            vm.refresh()
            runCurrent()
            val s = vm.state.value
            assertFalse(s.loading)
            assertEquals(62, s.map?.averagePercent)
            assertFalse(s.generating)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a first failure is the error screen, a later one keeps the map and flags the refresh`() =
        runTest {
            skills.result = ApiResult.Failure(ApiFailure.Unexpected(500))
            val vm = vm()
            vm.refresh()
            runCurrent()
            assertEquals(LoadError.Server, vm.state.value.error)
            assertNull(vm.state.value.map)
            skills.result = ApiResult.Success(sampleTreeMap())
            vm.retry()
            runCurrent()
            assertNotNull(vm.state.value.map)
            skills.result = ApiResult.Failure(ApiFailure.Unexpected(500))
            vm.refresh()
            runCurrent()
            assertTrue(vm.state.value.refreshFailed)
            assertNotNull(vm.state.value.map)
            assertNull(vm.state.value.error)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a generating map reads its failed job so that the screen can offer to retry it`() =
        runTest {
            skills.result =
                ApiResult.Success(
                    sampleMap(emptyList(), status = SkillMapStatus.Generating, version = null, jobId = "J9"),
                )
            lessons.jobs = ApiResult.Success(listOf(job("skill_decomposition", JobStatus.Failed, id = "J9")))
            val vm = vm()
            vm.refresh()
            runCurrent()
            assertTrue(vm.state.value.generating)
            assertEquals(
                JobStatus.Failed,
                vm.state.value.job
                    ?.status,
            )
            vm.retryJob()
            runCurrent()
            assertEquals(1, lessons.retryCalls)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `with no job the map is read again after 3 seconds twice, then the screen gives up`() =
        runTest {
            skills.result =
                ApiResult.Success(sampleMap(emptyList(), status = SkillMapStatus.Generating, version = null))
            val vm = vm()
            vm.refresh()
            runCurrent()
            assertEquals(1, skills.calls)
            advanceTimeBy(3_001)
            runCurrent()
            assertEquals(2, skills.calls)
            advanceTimeBy(3_001)
            runCurrent()
            assertEquals(3, skills.calls)
            assertTrue(vm.state.value.gaveUp)
            advanceTimeBy(10_000)
            runCurrent()
            assertEquals(3, skills.calls)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `only a finished decomposition job of this topic reads the map again`() =
        runTest {
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.onEvent(ChatEvent.JobUpdated(job("skill_decomposition", JobStatus.Running)))
            vm.onEvent(ChatEvent.JobUpdated(job("lesson_generation", JobStatus.Succeeded)))
            runCurrent()
            assertEquals(1, skills.calls)
            vm.onEvent(ChatEvent.JobUpdated(job("skill_decomposition", JobStatus.Succeeded)))
            runCurrent()
            assertEquals(2, skills.calls)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a branch the learner toggles keeps that choice`() =
        runTest {
            val vm = vm()
            val defaults = setOf("fundamentals")
            assertTrue(vm.state.value.isOpen("fundamentals", defaults))
            vm.toggleBranch("fundamentals", false)
            vm.toggleBranch("types", true)
            assertFalse(vm.state.value.isOpen("fundamentals", defaults))
            assertTrue(vm.state.value.isOpen("types", defaults))
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a finished job is ignored while the map is not visible`() =
        runTest {
            val vm = vm()
            vm.onEvent(ChatEvent.JobUpdated(job("skill_decomposition", JobStatus.Succeeded)))
            runCurrent()
            assertEquals(0, skills.calls)
            vm.setVisible(true)
            runCurrent()
            assertEquals(1, skills.calls)
            vm.setVisible(false)
            vm.onEvent(ChatEvent.JobUpdated(job("skill_decomposition", JobStatus.Succeeded)))
            runCurrent()
            assertEquals(1, skills.calls)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a generating map whose job already succeeded is read again, bounded`() =
        runTest {
            skills.result =
                ApiResult.Success(
                    sampleMap(emptyList(), status = SkillMapStatus.Generating, version = null, jobId = "J9"),
                )
            lessons.jobs = ApiResult.Success(listOf(job("skill_decomposition", JobStatus.Succeeded, id = "J9")))
            val vm = vm()
            vm.refresh()
            runCurrent()
            advanceTimeBy(3_001)
            runCurrent()
            advanceTimeBy(3_001)
            runCurrent()
            assertEquals(3, skills.calls)
            assertTrue(vm.state.value.gaveUp)
            advanceTimeBy(20_000)
            runCurrent()
            assertEquals(3, skills.calls)
            // The map becomes ready on the second read: the loop ends.
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a running job is followed by a slow poll that stops when the map leaves the screen`() =
        runTest {
            skills.result =
                ApiResult.Success(
                    sampleMap(emptyList(), status = SkillMapStatus.Generating, version = null, jobId = "J9"),
                )
            lessons.jobs = ApiResult.Success(listOf(job("skill_decomposition", JobStatus.Running, id = "J9")))
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            assertEquals(1, skills.calls)
            advanceTimeBy(12_001)
            runCurrent()
            assertEquals(2, skills.calls)
            vm.setVisible(false)
            advanceTimeBy(60_000)
            runCurrent()
            assertEquals(2, skills.calls)
            vm.viewModelScope.cancel()
        }

    private fun proposed(version: Int = 7) = sampleProposal().copy(version = version)

    @Test
    fun `confirm sends the version on screen once and the map comes back confirmed`() =
        runTest {
            skills.result = ApiResult.Success(proposed())
            val confirmedMap = sampleTreeMap().copy(version = 8)
            skills.confirmResult = ApiResult.Success(confirmedMap)
            val vm = vm()
            vm.refresh()
            runCurrent()
            vm.toggleBranch("types", true)
            // A double tap before the answer is one request.
            vm.confirm()
            vm.confirm()
            assertTrue(vm.state.value.confirming)
            runCurrent()
            assertEquals(listOf(7), skills.confirmed)
            val s = vm.state.value
            assertFalse(s.confirming)
            assertEquals(SkillMapStatus.Confirmed, s.map?.status)
            assertTrue(s.toggled.isEmpty())
            // The map was not on screen (only read, never made visible): no automatic switch (socratic-flow.md 4).
            assertEquals(SkillMapEffect.Confirmed(stillOnMap = false), vm.effects.first())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `confirm with the map on screen asks for the switch to Lezioni, after leaving it does not`() =
        runTest {
            skills.result = ApiResult.Success(proposed())
            skills.confirmResult = ApiResult.Success(sampleTreeMap().copy(version = 8))
            val vm = vm()
            vm.setVisible(true)
            runCurrent()
            vm.confirm()
            runCurrent()
            assertEquals(SkillMapEffect.Confirmed(stillOnMap = true), vm.effects.first())

            // The learner leaves the map tab before the answer arrives: the answer finds it hidden.
            skills.result = ApiResult.Success(proposed(9))
            vm.refresh()
            runCurrent()
            vm.confirm()
            vm.setVisible(false)
            runCurrent()
            assertEquals(SkillMapEffect.Confirmed(stillOnMap = false), vm.effects.first())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `confirm does nothing for a map that is not a proposal or has no version`() =
        runTest {
            val vm = vm()
            vm.confirm()
            vm.refresh()
            runCurrent()
            vm.confirm()
            skills.result = ApiResult.Success(proposed().copy(version = null))
            vm.refresh()
            runCurrent()
            vm.confirm()
            runCurrent()
            assertTrue(skills.confirmed.isEmpty())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a conflict reads the map again and says the proposal changed`() =
        runTest {
            skills.result = ApiResult.Success(proposed(7))
            val vm = vm()
            vm.refresh()
            runCurrent()
            val before = skills.calls
            skills.confirmResult = ApiResult.Failure(ApiFailure.Conflict)
            skills.result = ApiResult.Success(proposed(9))
            vm.confirm()
            runCurrent()
            assertEquals(before + 1, skills.calls)
            assertEquals(
                9,
                vm.state.value.map
                    ?.version,
            )
            assertFalse(vm.state.value.confirming)
            assertNull(vm.state.value.confirmError)
            assertEquals(SkillMapEffect.ProposalChanged, vm.effects.first())
            // The button works again with the new version.
            skills.confirmResult = ApiResult.Success(sampleTreeMap())
            vm.confirm()
            runCurrent()
            assertEquals(listOf(7, 9), skills.confirmed)
            vm.viewModelScope.cancel()
        }

    @Test
    fun `a conflict that finds the map already confirmed says so`() =
        runTest {
            skills.result = ApiResult.Success(proposed())
            val vm = vm()
            vm.refresh()
            runCurrent()
            skills.confirmResult = ApiResult.Failure(ApiFailure.Conflict)
            skills.result = ApiResult.Success(sampleTreeMap())
            vm.confirm()
            runCurrent()
            assertEquals(
                SkillMapStatus.Confirmed,
                vm.state.value.map
                    ?.status,
            )
            assertEquals(SkillMapEffect.AlreadyConfirmed, vm.effects.first())
            vm.viewModelScope.cancel()
        }

    @Test
    fun `another failure keeps the proposal, flags the error and allows a new try`() =
        runTest {
            skills.result = ApiResult.Success(proposed())
            val vm = vm()
            vm.refresh()
            runCurrent()
            val before = skills.calls
            skills.confirmResult = ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout))
            vm.confirm()
            runCurrent()
            val s = vm.state.value
            assertEquals(LoadError.Network, s.confirmError)
            assertFalse(s.confirming)
            assertEquals(SkillMapStatus.Proposed, s.map?.status)
            assertEquals(before, skills.calls)
            skills.confirmResult = ApiResult.Success(sampleTreeMap())
            vm.confirm()
            assertNull(vm.state.value.confirmError)
            runCurrent()
            assertEquals(listOf(7, 7), skills.confirmed)
            vm.viewModelScope.cancel()
        }
}
