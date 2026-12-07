package com.teachme.feature.folder

import app.cash.turbine.test
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.LibraryStateRepository
import com.teachme.core.model.Topic
import com.teachme.core.model.TopicLanguage
import com.teachme.core.model.TopicRepository
import com.teachme.core.model.TopicState
import com.teachme.core.model.TutoringMode
import com.teachme.core.model.UnreachableReason
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class TopicSettingsViewModelTest {
    private fun topic(
        mode: TutoringMode = TutoringMode.Socratic,
        target: Int = 4,
    ) = Topic(
        "t1",
        "f1",
        "Rust",
        TopicState.Ready,
        Instant.EPOCH,
        Instant.EPOCH,
        tutoringMode = mode,
        targetLevel = target,
    )

    private class Patch(
        val mode: TutoringMode?,
        val target: Int?,
        val title: String?,
    )

    private class FakeTopics : TopicRepository {
        val patches = mutableListOf<Patch>()
        var result: (Patch) -> ApiResult<Topic> = { error("unset") }

        override suspend fun listTopics(folderId: String) = error("unused")

        override suspend fun getTopic(id: String) = error("unused")

        override suspend fun createTopic(
            folderId: String,
            title: String,
            language: TopicLanguage,
        ) = error("unused")

        override suspend fun updateTopic(
            id: String,
            title: String?,
            folderId: String?,
            tutoringMode: TutoringMode?,
            targetLevel: Int?,
        ): ApiResult<Topic> {
            val patch = Patch(tutoringMode, targetLevel, title)
            patches += patch
            return result(patch)
        }

        override suspend fun deleteTopic(id: String) = error("unused")
    }

    private class FakeLibrary(
        var seen: Boolean = false,
    ) : LibraryStateRepository {
        override suspend fun lastFolderId(): String? = null

        override suspend fun setLastFolderId(id: String?) = Unit

        override suspend fun methodIntroSeen(topicId: String) = seen

        override suspend fun markMethodIntroSeen(topicId: String) {
            seen = true
        }
    }

    private val topics = FakeTopics()
    private val library = FakeLibrary()

    @Before
    fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun vm(saved: Topic = topic()) = TopicSettingsViewModel("t1", topics, library).also { it.open(saved) }

    @Test
    fun `the draft starts equal to the saved topic and is not dirty`() {
        val vm = vm(topic(TutoringMode.Standard, 5))
        assertEquals(TutoringMode.Standard, vm.state.value.mode)
        assertEquals(5, vm.state.value.target)
        assertFalse(vm.state.value.dirty)
    }

    @Test
    fun `save sends only the changed fields`() =
        runTest {
            topics.result = { ApiResult.Success(topic(TutoringMode.Standard, 4)) }
            val vm = vm(topic(TutoringMode.Socratic, 4))
            vm.selectMode(TutoringMode.Standard)
            vm.save()
            advanceUntilIdle()
            assertEquals(TutoringMode.Standard, topics.patches.single().mode)
            assertNull(topics.patches.single().target)
            assertNull(topics.patches.single().title)
        }

    @Test
    fun `a target change alone sends only the target, and both sends both`() =
        runTest {
            topics.result = { ApiResult.Success(topic(TutoringMode.Standard, 5)) }
            val vm = vm(topic(TutoringMode.Socratic, 4))
            vm.selectTarget(5)
            vm.save()
            advanceUntilIdle()
            assertNull(topics.patches[0].mode)
            assertEquals(5, topics.patches[0].target)
            vm.open(topic(TutoringMode.Socratic, 4))
            vm.selectTarget(5)
            vm.selectMode(TutoringMode.Standard)
            vm.save()
            advanceUntilIdle()
            assertEquals(TutoringMode.Standard, topics.patches[1].mode)
            assertEquals(5, topics.patches[1].target)
        }

    @Test
    fun `save does nothing while the draft equals the saved values`() =
        runTest {
            val vm = vm()
            vm.save()
            advanceUntilIdle()
            assertTrue(topics.patches.isEmpty())
        }

    @Test
    fun `a saved topic is announced with what changed`() =
        runTest {
            val updated = topic(TutoringMode.Standard, 4)
            topics.result = { ApiResult.Success(updated) }
            val vm = vm()
            vm.selectMode(TutoringMode.Standard)
            vm.effects.test {
                vm.save()
                advanceUntilIdle()
                assertEquals(TopicSettingsEffect.Saved(updated, modeChanged = true, targetChanged = false), awaitItem())
            }
            assertFalse(vm.state.value.saving)
        }

    @Test
    fun `a network error keeps the draft and shows the network message, any other error the generic one`() =
        runTest {
            val vm = vm()
            vm.selectTarget(5)
            topics.result = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Other)) }
            vm.save()
            advanceUntilIdle()
            assertEquals(SettingsSaveError.Network, vm.state.value.error)
            assertEquals(5, vm.state.value.target)
            topics.result = { ApiResult.Failure(ApiFailure.Unauthorized) }
            vm.save()
            advanceUntilIdle()
            assertEquals(SettingsSaveError.Generic, vm.state.value.error)
            assertTrue(vm.state.value.dirty)
            topics.result = { ApiResult.Failure(ApiFailure.Unexpected(500)) }
            vm.save()
            advanceUntilIdle()
            assertEquals(SettingsSaveError.Network, vm.state.value.error)
            topics.result = { ApiResult.Failure(ApiFailure.Unavailable) }
            vm.save()
            advanceUntilIdle()
            assertEquals(SettingsSaveError.Network, vm.state.value.error)
        }

    @Test
    fun `a topic that no longer exists ends the page`() =
        runTest {
            topics.result = { ApiResult.Failure(ApiFailure.NotFound) }
            val vm = vm()
            vm.selectTarget(5)
            vm.effects.test {
                vm.save()
                advanceUntilIdle()
                assertEquals(TopicSettingsEffect.Gone, awaitItem())
            }
        }

    @Test
    fun `the fallback opens the introduction by itself once, in socratic mode only`() =
        runTest {
            val vm = vm()
            vm.effects.test {
                vm.onMethodIntroCardDue(topic(TutoringMode.Standard))
                advanceUntilIdle()
                expectNoEvents()
                vm.onMethodIntroCardDue(topic(TutoringMode.Socratic))
                advanceUntilIdle()
                assertEquals(TopicSettingsEffect.OpenIntro, awaitItem())
                vm.onMethodIntroCardDue(topic(TutoringMode.Socratic))
                advanceUntilIdle()
                expectNoEvents()
            }
            assertFalse("the stored flag waits for the sheet to open", library.seen)
            vm.onIntroOpened()
            advanceUntilIdle()
            assertTrue(library.seen)
        }

    @Test
    fun `after the confirmation the sheet is claimed once and the fallback finds it taken`() =
        runTest {
            val vm = vm()
            assertTrue(vm.claimMethodIntroAfterConfirm(topic(TutoringMode.Socratic)))
            assertFalse(library.seen)
            vm.effects.test {
                vm.onMethodIntroCardDue(topic(TutoringMode.Socratic))
                advanceUntilIdle()
                expectNoEvents()
            }
            // A second confirmation (another device, a retry) never opens it again.
            assertFalse(vm.claimMethodIntroAfterConfirm(topic(TutoringMode.Socratic)))
        }

    @Test
    fun `a Topic left before the sheet opened offers it again, one left after opening does not`() =
        runTest {
            // Held and parked, then the route is popped: the view model dies with the flag still unset.
            val gone = vm()
            assertTrue(gone.claimMethodIntroAfterConfirm(topic(TutoringMode.Socratic)))
            assertFalse(library.seen)
            val back = vm()
            assertTrue(back.claimMethodIntroAfterConfirm(topic(TutoringMode.Socratic)))
            back.onIntroOpened()
            advanceUntilIdle()
            assertTrue(library.seen)
            // A fresh view model reads the stored flag too.
            assertFalse(vm().claimMethodIntroAfterConfirm(topic(TutoringMode.Socratic)))
        }

    @Test
    fun `two triggers racing for the sheet open it once`() =
        runTest {
            val vm = vm()
            vm.effects.test {
                val results = (1..4).map { async { vm.claimMethodIntroAfterConfirm(topic(TutoringMode.Socratic)) } }
                vm.onMethodIntroCardDue(topic(TutoringMode.Socratic))
                advanceUntilIdle()
                val confirmed = results.awaitAll().count { it }
                val fallback = cancelAndConsumeRemainingEvents().count { it is app.cash.turbine.Event.Item }
                assertEquals(1, confirmed + fallback)
            }
        }

    @Test
    fun `after the confirmation a seen sheet or a standard topic opens nothing`() =
        runTest {
            val seen = TopicSettingsViewModel("t1", topics, FakeLibrary(seen = true)).also { it.open(topic()) }
            assertFalse(seen.claimMethodIntroAfterConfirm(topic(TutoringMode.Socratic)))
            val vm = vm()
            assertFalse(vm.claimMethodIntroAfterConfirm(topic(TutoringMode.Standard)))
            assertFalse(vm.claimMethodIntroAfterConfirm(null))
            assertFalse("a standard topic never burns the flag", library.seen)
        }

    @Test
    fun `the fallback right before the confirmation takes the flag and the confirmation opens nothing second`() =
        runTest {
            val vm = vm()
            vm.effects.test {
                vm.onMethodIntroCardDue(topic(TutoringMode.Socratic))
                advanceUntilIdle()
                assertEquals(TopicSettingsEffect.OpenIntro, awaitItem())
            }
            assertFalse(vm.claimMethodIntroAfterConfirm(topic(TutoringMode.Socratic)))
        }

    @Test
    fun `opening the introduction sets the flag at once`() =
        runTest {
            val vm = vm()
            vm.onIntroOpened()
            advanceUntilIdle()
            assertTrue(library.seen)
        }

    @Test
    fun `going back to standard from the introduction patches only the mode`() =
        runTest {
            val standard = topic(TutoringMode.Standard)
            topics.result = { ApiResult.Success(standard) }
            val vm = vm()
            vm.effects.test {
                vm.revertToStandard()
                advanceUntilIdle()
                assertEquals(TopicSettingsEffect.Reverted(standard), awaitItem())
            }
            assertEquals(TutoringMode.Standard, topics.patches.single().mode)
            assertNull(topics.patches.single().target)
        }
}
