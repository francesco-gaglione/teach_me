package com.teachme.feature.lesson

import androidx.lifecycle.SavedStateHandle
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AudioClip
import com.teachme.core.model.AudioManifest
import com.teachme.core.model.AudioPreferences
import com.teachme.core.model.AudioRepository
import com.teachme.core.model.AudioStatus
import com.teachme.core.model.BlockAudio
import com.teachme.core.model.ClipPlayer
import com.teachme.core.model.PlaybackEnd
import com.teachme.core.model.PlaybackSpeed
import com.teachme.core.model.ReadAloudCoordinator
import com.teachme.core.model.TtsVoices
import com.teachme.core.model.UnreachableReason
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class LessonAudioViewModelTest {
    @Before
    fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private class FakeAudio(
        var available: Boolean = true,
        manifests: List<AudioManifest>,
    ) : AudioRepository {
        private val queue = manifests.toMutableList()
        var manifestCalls = 0
        var voicesCalls = 0

        /** Failures answered first, one per call, before the normal answers. */
        val manifestFailures = ArrayDeque<ApiFailure>()
        val voicesFailures = ArrayDeque<ApiFailure>()

        /** The block ids of every `POST .../audio/requests`, and the answers to give (the first manifest when empty). */
        val requests = mutableListOf<List<String>>()
        val requestAnswers = ArrayDeque<ApiResult<AudioManifest>>()

        /** Virtual time each request takes, one per call (0 when empty). */
        val requestDelays = ArrayDeque<Long>()

        override suspend fun requestAudio(
            lessonId: String,
            blockIds: List<String>,
        ): ApiResult<AudioManifest> {
            requests += blockIds
            val answer = requestAnswers.removeFirstOrNull() ?: ApiResult.Success(queue.first())
            delay(requestDelays.removeFirstOrNull() ?: 0L)
            return answer
        }

        override suspend fun getManifest(lessonId: String): ApiResult<AudioManifest> {
            manifestCalls++
            manifestFailures.removeFirstOrNull()?.let { return ApiResult.Failure(it) }
            return ApiResult.Success(if (queue.size > 1) queue.removeAt(0) else queue.first())
        }

        override suspend fun getVoices(): ApiResult<TtsVoices> {
            voicesCalls++
            voicesFailures.removeFirstOrNull()?.let { return ApiResult.Failure(it) }
            return ApiResult.Success(TtsVoices(available, "vivian", emptyList()))
        }
    }

    private class FakePlayer : ClipPlayer {
        val played = mutableListOf<String>()
        var stops = 0
        var released = false
        var onEnded: ((PlaybackEnd) -> Unit)? = null
        val speeds = mutableListOf<Float>()

        override fun setSpeed(factor: Float) {
            speeds += factor
        }

        override fun play(
            clipUrl: String,
            onEnded: (PlaybackEnd) -> Unit,
        ) {
            played += clipUrl
            this.onEnded = onEnded
        }

        override fun stop() {
            stops++
        }

        override fun release() {
            released = true
        }
    }

    private class FakePrefs(
        initial: PlaybackSpeed = PlaybackSpeed.Default,
    ) : AudioPreferences {
        val stored = MutableStateFlow(initial)
        override val speed: Flow<PlaybackSpeed> = stored

        var saveDelayMs = 0L

        override suspend fun setSpeed(speed: PlaybackSpeed) {
            if (saveDelayMs > 0) delay(saveDelayMs)
            stored.value = speed
        }
    }

    private val created = mutableListOf<LessonAudioViewModel>()

    /** A pending lesson polls forever: close every model before [runTest] drains the scheduler. */
    private fun audioTest(block: suspend TestScope.() -> Unit) =
        runTest {
            try {
                block()
            } finally {
                created.forEach { it.clearForTest() }
            }
        }

    private fun clip(
        id: String,
        voice: String = "vivian",
    ) = AudioClip("/audio/clips/$id", voice, 1000)

    private fun manifest(vararg blocks: BlockAudio) = AudioManifest("vivian", blocks.toList())

    private val ready = BlockAudio("p1", AudioStatus.Ready, clip("a"))
    private val ready2 = BlockAudio("p2", AudioStatus.Ready, clip("b"))
    private val pending = BlockAudio("p3", AudioStatus.Pending, null)
    private val failed = BlockAudio("d1", AudioStatus.Failed, null)
    private val fallback = BlockAudio("c1", AudioStatus.Pending, clip("c", voice = "serena"))

    private fun TestScope.vm(
        audio: AudioRepository,
        player: FakePlayer = FakePlayer(),
        key: String = "L1",
        prefs: AudioPreferences = FakePrefs(),
        readAloud: ReadAloudCoordinator = ReadAloudCoordinator(),
    ): LessonAudioViewModel {
        val model =
            LessonAudioViewModel(
                SavedStateHandle(mapOf("key" to key)),
                audio,
                { player },
                object : AudioTimings() {
                    override val manifestPollMs = 15_000L
                    override val requestedPollMs = 2_000L
                    override val requestGiveUpMs = 60_000L
                },
                prefs,
                readAloud,
            )
        created += model
        runCurrent()
        return model
    }

    @Test
    fun buttonStatesFollowTheManifest() =
        audioTest {
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, pending, failed, fallback))))
            val s = model.state.value
            assertEquals(BlockListenState.Playable("/audio/clips/a", false), s.listenState("p1"))
            assertEquals(BlockListenState.Preparing, s.listenState("p3"))
            assertEquals(BlockListenState.Unavailable, s.listenState("d1"))
            // Another voice's clip is played while the new one is not ready.
            assertEquals(BlockListenState.Playable("/audio/clips/c", false), s.listenState("c1"))
            // Not in the manifest: no control.
            assertNull(s.listenState("img"))
        }

    @Test
    fun featureOffHidesEverythingAndNeverAsksTheManifest() =
        audioTest {
            val audio = FakeAudio(available = false, manifests = listOf(manifest(ready)))
            val model = vm(audio)
            advanceTimeBy(60_000)
            assertFalse(model.state.value.available)
            assertNull(model.state.value.listenState("p1"))
            assertEquals(0, audio.manifestCalls)
        }

    @Test
    fun pollsEvery15sWhileAnyBlockIsPendingThenStops() =
        audioTest {
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(ready, pending),
                            manifest(ready, pending),
                            manifest(ready, BlockAudio("p3", AudioStatus.Ready, clip("z"))),
                        ),
                )
            val model = vm(audio)
            assertEquals(1, audio.manifestCalls)
            advanceTimeBy(14_999)
            assertEquals(1, audio.manifestCalls)
            advanceTimeBy(1)
            runCurrent()
            assertEquals(2, audio.manifestCalls)
            advanceTimeBy(15_000)
            runCurrent()
            assertEquals(3, audio.manifestCalls)
            assertEquals(BlockListenState.Playable("/audio/clips/z", false), model.state.value.listenState("p3"))
            advanceTimeBy(120_000)
            assertEquals(3, audio.manifestCalls)
        }

    @Test
    fun pollingStopsWhenTheLessonCloses() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(pending)))
            val model = vm(audio)
            advanceTimeBy(15_000)
            runCurrent()
            val calls = audio.manifestCalls
            assertTrue(calls >= 2)
            model.clearForTest()
            advanceTimeBy(60_000)
            assertEquals(calls, audio.manifestCalls)
        }

    @Test
    fun sampleLessonsAreSkipped() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(ready)))
            vm(audio, key = "fixture/x")
            advanceTimeBy(20_000)
            assertEquals(0, audio.manifestCalls)
        }

    @Test
    fun toggleStartsMarksPlayingAndStopsOnSecondTap() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2))), player)
            model.toggle("p1")
            assertEquals(listOf("/audio/clips/a"), player.played)
            assertEquals("p1", model.state.value.playingBlockId)
            assertEquals(BlockListenState.Playable("/audio/clips/a", true), model.state.value.listenState("p1"))
            model.toggle("p1")
            assertNull(model.state.value.playingBlockId)
            assertEquals(1, player.stops)
        }

    @Test
    fun startingAnotherBlockReplacesTheFirst() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2))), player)
            model.toggle("p1")
            model.toggle("p2")
            assertEquals(listOf("/audio/clips/a", "/audio/clips/b"), player.played)
            assertEquals("p2", model.state.value.playingBlockId)
        }

    @Test
    fun disabledButtonsDoNothing() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(pending, failed))), player)
            model.toggle("p3")
            model.toggle("d1")
            assertTrue(player.played.isEmpty())
            assertNull(model.state.value.playingBlockId)
        }

    @Test
    fun clipEndClearsTheNowPlayingMark() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), player)
            model.toggle("p1")
            player.onEnded?.invoke(PlaybackEnd.Completed)
            assertNull(model.state.value.playingBlockId)
        }

    @Test
    fun backgroundStopsReading() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), player)
            model.toggle("p1")
            model.stop()
            assertNull(model.state.value.playingBlockId)
            assertEquals(1, player.stops)
        }

    @Test
    fun aDictationStartingStopsReadingAndNeverResumesIt() =
        audioTest {
            val player = FakePlayer()
            val readAloud = ReadAloudCoordinator()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), player, readAloud = readAloud)
            model.toggle("p1")
            readAloud.stopReadAloud()
            runCurrent()
            assertNull(model.state.value.playingBlockId)
            assertEquals(1, player.stops)
        }

    @Test
    fun aCallStopsReadingAndNothingStartsUntilItEnds() =
        audioTest {
            val player = FakePlayer()
            val readAloud = ReadAloudCoordinator()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), player, readAloud = readAloud)
            model.toggle("p1")
            val owner = Any()
            readAloud.holdForCall(owner)
            runCurrent()
            assertNull(model.state.value.playingBlockId)
            assertEquals(1, player.stops)
            model.toggle("p1")
            assertNull(model.state.value.playingBlockId)
            readAloud.releaseFromCall(owner)
            model.toggle("p1")
            assertEquals("p1", model.state.value.playingBlockId)
        }

    @Test
    fun leavingTheLessonReleasesThePlayer() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), player)
            model.toggle("p1")
            model.clearForTest()
            assertTrue(player.released)
        }

    // ---- On-request blocks (audio.md section 3.1) ----

    private val onRequest = BlockAudio("p4", AudioStatus.OnRequest, null)
    private val requestedPending = BlockAudio("p4", AudioStatus.Pending, null)
    private val requestedReady = BlockAudio("p4", AudioStatus.Ready, clip("r"))
    private val requestedFailed = BlockAudio("p4", AudioStatus.Failed, null)
    private val requestedFailedWithClip = BlockAudio("p4", AudioStatus.Failed, clip("o", voice = "serena"))

    private fun answer(vararg blocks: BlockAudio) = ApiResult.Success(manifest(*blocks))

    @Test
    fun anOnRequestBlockIsActiveAndDoesNotKeepPollingAlive() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest)))
            val model = vm(audio)
            assertEquals(BlockListenState.Requestable, model.state.value.listenState("p4"))
            advanceTimeBy(120_000)
            assertEquals(1, audio.manifestCalls)
        }

    @Test
    fun tapRequestsOnlyThatBlockAndShowsGeneratingThenPlaysWhenReady() =
        audioTest {
            val player = FakePlayer()
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest), manifest(ready, requestedReady)))
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio, player)
            model.toggle("p4")
            assertEquals(BlockListenState.Requesting(announce = true), model.state.value.listenState("p4"))
            runCurrent()
            assertEquals(listOf(listOf("p4")), audio.requests)
            assertEquals(BlockListenState.Requesting(announce = true), model.state.value.listenState("p4"))
            assertTrue(player.played.isEmpty())
            advanceTimeBy(1_999)
            assertEquals(1, audio.manifestCalls)
            advanceTimeBy(1)
            runCurrent()
            assertEquals(listOf("/audio/clips/r"), player.played)
            assertEquals("p4", model.state.value.playingBlockId)
            assertNull(model.state.value.waitingBlockId)
            assertTrue(
                model.state.value.requestedIds
                    .isEmpty(),
            )
        }

    @Test
    fun pollsEvery2sWhileARequestedBlockIsPendingThenBackTo15s() =
        audioTest {
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(ready, onRequest),
                            manifest(ready, requestedPending),
                            manifest(ready, requestedPending),
                            manifest(ready, pending.copy(blockId = "p9"), requestedReady),
                        ),
                )
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio)
            model.toggle("p4")
            runCurrent()
            advanceTimeBy(2_000)
            runCurrent()
            assertEquals(2, audio.manifestCalls)
            advanceTimeBy(2_000)
            runCurrent()
            assertEquals(3, audio.manifestCalls)
            advanceTimeBy(2_000)
            runCurrent()
            // The requested block is ready, an unrequested one is still pending: 15 s now.
            assertEquals(4, audio.manifestCalls)
            advanceTimeBy(14_999)
            assertEquals(4, audio.manifestCalls)
            advanceTimeBy(1)
            runCurrent()
            assertEquals(5, audio.manifestCalls)
        }

    @Test
    fun aSecondTapCancelsTheWaitAndTheClipNeverStartsByItself() =
        audioTest {
            val player = FakePlayer()
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest), manifest(ready, requestedReady)))
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio, player)
            model.toggle("p4")
            runCurrent()
            model.toggle("p4")
            assertNull(model.state.value.waitingBlockId)
            assertEquals(BlockListenState.Requestable, model.state.value.listenState("p4"))
            advanceTimeBy(2_000)
            runCurrent()
            assertTrue(player.played.isEmpty())
            assertEquals(BlockListenState.Playable("/audio/clips/r", false), model.state.value.listenState("p4"))
            assertEquals(1, audio.requests.size)
        }

    @Test
    fun startingAnotherBlockCancelsTheWait() =
        audioTest {
            val player = FakePlayer()
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest), manifest(ready, requestedReady)))
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio, player)
            model.toggle("p4")
            runCurrent()
            model.toggle("p1")
            assertNull(model.state.value.waitingBlockId)
            advanceTimeBy(2_000)
            runCurrent()
            // Only the block the learner started plays.
            assertEquals(listOf("/audio/clips/a"), player.played)
        }

    @Test
    fun aRequestedBlockBackToOnRequestIsRequestedAgain() =
        audioTest {
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(ready, onRequest),
                            manifest(ready, requestedPending),
                            manifest(ready, onRequest),
                        ),
                )
            audio.requestAnswers += answer(ready, requestedPending)
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio)
            model.toggle("p4")
            runCurrent()
            advanceTimeBy(2_000)
            runCurrent()
            advanceTimeBy(2_000)
            runCurrent()
            assertEquals(listOf(listOf("p4"), listOf("p4")), audio.requests)
            assertEquals(BlockListenState.Requesting(announce = true), model.state.value.listenState("p4"))
        }

    @Test
    fun aFailedBlockPlaysAnotherVoicesClipIfThereIsOne() =
        audioTest {
            val player = FakePlayer()
            val audio =
                FakeAudio(manifests = listOf(manifest(ready, onRequest), manifest(ready, requestedFailedWithClip)))
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio, player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            model.toggle("p4")
            runCurrent()
            advanceTimeBy(2_000)
            runCurrent()
            assertEquals(listOf("/audio/clips/o"), player.played)
            assertTrue(events.isEmpty())
            job.cancel()
        }

    @Test
    fun aFailedBlockWithoutAClipIsUnavailableWithAToastEvent() =
        audioTest {
            val player = FakePlayer()
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest), manifest(ready, requestedFailed)))
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio, player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.toggle("p4")
            runCurrent()
            advanceTimeBy(2_000)
            runCurrent()
            assertTrue(player.played.isEmpty())
            assertEquals(BlockListenState.Unavailable, model.state.value.listenState("p4"))
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.BlockUnavailable), events)
            job.cancel()
        }

    @Test
    fun after60sWithoutAnAnswerTheAppGivesUpWithAToastAndTheBlockIsPreparing() =
        audioTest {
            val player = FakePlayer()
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest), manifest(ready, requestedPending)))
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio, player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.toggle("p4")
            runCurrent()
            advanceTimeBy(59_999)
            runCurrent()
            assertTrue(events.isEmpty())
            assertEquals(BlockListenState.Requesting(announce = true), model.state.value.listenState("p4"))
            advanceTimeBy(1)
            runCurrent()
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.NotReady), events)
            assertEquals(BlockListenState.Preparing, model.state.value.listenState("p4"))
            assertTrue(
                model.state.value.requestedIds
                    .isEmpty(),
            )
            job.cancel()
        }

    @Test
    fun aFailedRequestCallEndsTheWaitWithAToastEvent() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest)))
            audio.requestAnswers += ApiResult.Failure(ApiFailure.Unauthorized)
            val model = vm(audio)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.toggle("p4")
            runCurrent()
            assertNull(model.state.value.waitingBlockId)
            assertEquals(BlockListenState.Requestable, model.state.value.listenState("p4"))
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.PlaybackFailed), events)
            job.cancel()
        }

    @Test
    fun tappingABlockToGenerateStopsTheOneThatPlays() =
        audioTest {
            val player = FakePlayer()
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest)))
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio, player)
            model.toggle("p1")
            model.toggle("p4")
            assertNull(model.state.value.playingBlockId)
            assertEquals(1, player.stops)
            assertEquals("p4", model.state.value.waitingBlockId)
            runCurrent()
            assertEquals(BlockListenState.Requesting(announce = true), model.state.value.listenState("p4"))
        }

    // ---- Continuous reading ("Ascolta la lezione") ----

    private val p3 = BlockAudio("p3", AudioStatus.Ready, clip("c"))
    private val p4 = BlockAudio("p4", AudioStatus.Ready, clip("d"))

    private fun slots(vararg slot: ReadingSlot): () -> List<ReadingSlot> = { slot.toList() }

    private fun read(vararg ids: String) = ids.map { ReadingSlot.Read(it) }.toTypedArray()

    private fun FakePlayer.finishClip() = onEnded?.invoke(PlaybackEnd.Completed)

    @Test
    fun continuousReadingFollowsDocumentOrderAndSkipsBlocksWithoutClip() =
        audioTest {
            val player = FakePlayer()
            // p2 is in the manifest without a clip, "img" is not in the manifest at all.
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, failed.copy(blockId = "p2"), p3))), player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch(Dispatchers.Unconfined) { model.events.toList(events) }
            model.listenToLesson("p1", slots(*read("p1", "p2", "img", "p3")))
            assertTrue(model.state.value.continuous)
            assertEquals(listOf("/audio/clips/a"), player.played)
            player.finishClip()
            assertEquals(listOf("/audio/clips/a", "/audio/clips/c"), player.played)
            assertEquals("p3", model.state.value.playingBlockId)
            player.finishClip()
            // Last block read: the reading ends by itself.
            assertFalse(model.state.value.continuous)
            assertNull(model.state.value.playingBlockId)
            assertEquals(
                listOf(
                    LessonAudioEvent.Reading("p1"),
                    LessonAudioEvent.Reading("p3"),
                    LessonAudioEvent.Finished,
                ),
                events,
            )
            job.cancel()
        }

    @Test
    fun readingStartsFromTheGivenBlockNotFromTheTop() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2, p3))), player)
            model.listenToLesson("p2", slots(*read("p1", "p2", "p3")))
            assertEquals(listOf("/audio/clips/b"), player.played)
        }

    @Test
    fun readingStopsBeforeARequiredUnsolvedExerciseAndNeverReadsIt() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2, p3))), player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch(Dispatchers.Unconfined) { model.events.toList(events) }
            model.listenToLesson(
                "p1",
                slots(ReadingSlot.Read("p1"), ReadingSlot.Read("p2"), ReadingSlot.Gate("q1"), ReadingSlot.Read("p3")),
            )
            player.finishClip()
            assertEquals(listOf("/audio/clips/a", "/audio/clips/b"), player.played)
            // The audio of p2 ends: it does not start the exercise, nor what follows it.
            player.finishClip()
            assertEquals(2, player.played.size)
            assertFalse(model.state.value.continuous)
            assertNull(model.state.value.playingBlockId)
            assertEquals(LessonAudioEvent.StoppedAtExercise("q1"), events.last())
            assertFalse(events.contains(LessonAudioEvent.Finished))
            job.cancel()
        }

    @Test
    fun answeringAnExerciseWhileReadingLetsTheReadingGoOn() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, p3))), player)
            var answered = false
            model.listenToLesson("p1") {
                listOf(
                    ReadingSlot.Read("p1"),
                    if (answered) ReadingSlot.Read("q1") else ReadingSlot.Gate("q1"),
                    ReadingSlot.Read("p3"),
                )
            }
            answered = true
            player.finishClip()
            assertEquals(listOf("/audio/clips/a", "/audio/clips/c"), player.played)
        }

    @Test
    fun startingRightBeforeAGateStopsAtOnce() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch(Dispatchers.Unconfined) { model.events.toList(events) }
            model.listenToLesson("q1", slots(ReadingSlot.Gate("q1"), ReadingSlot.Read("p1")))
            assertTrue(player.played.isEmpty())
            assertFalse(model.state.value.continuous)
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.StoppedAtExercise("q1")), events)
            job.cancel()
        }

    @Test
    fun aFailingClipEndsTheContinuousReading() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2))), player)
            model.listenToLesson("p1", slots(*read("p1", "p2")))
            player.onEnded?.invoke(PlaybackEnd.Error)
            assertEquals(1, player.played.size)
            assertNull(model.state.value.playingBlockId)
            assertFalse(model.state.value.continuous)
        }

    @Test
    fun theLessonControlIsDisabledUntilABlockIsReady() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(pending, failed))), player)
            assertTrue(model.state.value.available)
            assertFalse(model.state.value.canListenToLesson)
            model.listenToLesson("p3", slots(*read("p3")))
            assertTrue(player.played.isEmpty())
            assertFalse(model.state.value.continuous)
            val ok = vm(FakeAudio(manifests = listOf(manifest(pending, ready))), player)
            assertTrue(ok.state.value.canListenToLesson)
        }

    @Test
    fun startingABlockOrStoppingEndsTheContinuousReading() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2, p3))), player)
            model.listenToLesson("p1", slots(*read("p1", "p2", "p3")))
            // Another block: the continuous reading is replaced and does not move on afterwards.
            model.toggle("p3")
            assertFalse(model.state.value.continuous)
            assertEquals("p3", model.state.value.playingBlockId)
            player.finishClip()
            assertEquals(listOf("/audio/clips/a", "/audio/clips/c"), player.played)
            assertNull(model.state.value.playingBlockId)

            model.listenToLesson("p1", slots(*read("p1", "p2")))
            model.stop()
            assertFalse(model.state.value.continuous)
            assertNull(model.state.value.playingBlockId)
            // The old callback must not restart anything.
            player.finishClip()
            assertEquals(3, player.played.size)
        }

    @Test
    fun startingTheLessonReplacesABlockInProgress() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2))), player)
            model.toggle("p1")
            model.listenToLesson("p2", slots(*read("p1", "p2")))
            assertEquals("p2", model.state.value.playingBlockId)
            assertTrue(model.state.value.continuous)
        }

    @Test
    fun backgroundAndLeavingStillStopTheContinuousReading() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2))), player)
            model.listenToLesson("p1", slots(*read("p1", "p2")))
            model.stop()
            assertFalse(model.state.value.continuous)
            assertEquals(1, player.stops)
            model.listenToLesson("p1", slots(*read("p1", "p2")))
            model.clearForTest()
            assertTrue(player.released)
        }

    // ---- Speed ----

    @Test
    fun speedStartsFromTheStoredValue() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), player, prefs = FakePrefs(PlaybackSpeed.X15))
            assertEquals(PlaybackSpeed.X15, model.state.value.speed)
            // The player is created with it.
            model.toggle("p1")
            assertEquals(1.5f, player.speeds.last(), 0f)
        }

    @Test
    fun theSpeedChipCyclesAndTheValueIsStored() =
        audioTest {
            val prefs = FakePrefs()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), prefs = prefs)
            val seen = mutableListOf<PlaybackSpeed>()
            repeat(5) {
                model.cycleSpeed()
                runCurrent()
                seen += model.state.value.speed
                assertEquals(model.state.value.speed, prefs.stored.value)
            }
            assertEquals(
                listOf(PlaybackSpeed.X125, PlaybackSpeed.X15, PlaybackSpeed.X075, PlaybackSpeed.X1, PlaybackSpeed.X125),
                seen,
            )
        }

    @Test
    fun changingTheSpeedWhilePlayingReachesThePlayerAtOnce() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2))), player)
            model.listenToLesson("p1", slots(*read("p1", "p2")))
            model.cycleSpeed()
            assertEquals(1.25f, player.speeds.last(), 0f)
            // The next clip keeps the new speed (it is a property of the player).
            player.finishClip()
            model.cycleSpeed()
            assertEquals(1.5f, player.speeds.last(), 0f)
            runCurrent()
            assertEquals(PlaybackSpeed.X15, model.state.value.speed)
        }

    private val httpError = ApiFailure.Unexpected(500)

    @Test
    fun aServerErrorOrRateLimitDuringThePollDoesNotStopIt() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(ready, pending)))
            val model = vm(audio)
            assertEquals(1, audio.manifestCalls)
            audio.manifestFailures += httpError
            audio.manifestFailures += ApiFailure.RateLimited(40)
            advanceTimeBy(15_000)
            runCurrent()
            assertEquals(2, audio.manifestCalls)
            // The 500 waits the normal interval, the 429 waits Retry-After (40 s) when it is longer.
            advanceTimeBy(15_000)
            runCurrent()
            assertEquals(3, audio.manifestCalls)
            advanceTimeBy(39_999)
            runCurrent()
            assertEquals(3, audio.manifestCalls)
            advanceTimeBy(1)
            runCurrent()
            assertEquals(4, audio.manifestCalls)
            assertEquals(BlockListenState.Preparing, model.state.value.listenState("p3"))
        }

    @Test
    fun aShortRetryAfterStillWaitsAtLeast15Seconds() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(ready, pending)))
            vm(audio)
            audio.manifestFailures += ApiFailure.RateLimited(1)
            advanceTimeBy(15_000)
            runCurrent()
            assertEquals(2, audio.manifestCalls)
            advanceTimeBy(14_999)
            runCurrent()
            assertEquals(2, audio.manifestCalls)
            advanceTimeBy(1)
            runCurrent()
            assertEquals(3, audio.manifestCalls)
        }

    @Test
    fun theVoicesCallIsRetriedOnServerErrorAndRateLimit() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(ready)))
            audio.voicesFailures += httpError
            audio.voicesFailures += ApiFailure.RateLimited(null)
            audio.voicesFailures += ApiFailure.Network(UnreachableReason.Timeout)
            val model = vm(audio)
            assertEquals(1, audio.voicesCalls)
            advanceTimeBy(15_000)
            runCurrent()
            assertEquals(2, audio.voicesCalls)
            advanceTimeBy(15_000)
            runCurrent()
            advanceTimeBy(15_000)
            runCurrent()
            assertEquals(4, audio.voicesCalls)
            assertEquals(1, audio.manifestCalls)
            assertTrue(model.state.value.available)
        }

    @Test
    fun failuresARetryCannotFixStopThePolling() =
        audioTest {
            for (failure in listOf(ApiFailure.Unauthorized, ApiFailure.NotFound, ApiFailure.InvalidId)) {
                val audio = FakeAudio(manifests = listOf(manifest(pending)))
                audio.manifestFailures += failure
                vm(audio)
                advanceTimeBy(120_000)
                assertEquals(failure.toString(), 1, audio.manifestCalls)
                val voices = FakeAudio(manifests = listOf(manifest(pending)))
                voices.voicesFailures += failure
                vm(voices)
                advanceTimeBy(120_000)
                assertEquals(failure.toString(), 1, voices.voicesCalls)
            }
        }

    @Test
    fun pollingStopsOnStopAndResumesOnStart() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(pending)))
            val model = vm(audio)
            model.onStopped()
            val calls = audio.manifestCalls
            advanceTimeBy(120_000)
            runCurrent()
            assertEquals(calls, audio.manifestCalls)
            model.onStarted()
            runCurrent()
            assertEquals(calls + 1, audio.manifestCalls)
            advanceTimeBy(15_000)
            runCurrent()
            assertEquals(calls + 2, audio.manifestCalls)
            // A second start while polling does not duplicate the loop.
            model.onStarted()
            runCurrent()
            assertEquals(calls + 2, audio.manifestCalls)
        }

    @Test
    fun fastSpeedTapsDoNotFlickerWhenTheStoredValueArrivesLate() =
        audioTest {
            val prefs = FakePrefs().apply { saveDelayMs = 100 }
            val model = vm(FakeAudio(manifests = listOf(manifest(ready))), prefs = prefs)
            val seen = mutableListOf<PlaybackSpeed>()
            val job = launch { model.state.collect { seen += it.speed } }
            runCurrent()
            model.cycleSpeed()
            advanceTimeBy(50)
            model.cycleSpeed()
            advanceTimeBy(50)
            model.cycleSpeed()
            advanceTimeBy(500)
            runCurrent()
            assertEquals(PlaybackSpeed.X075, model.state.value.speed)
            assertEquals(PlaybackSpeed.X075, prefs.stored.value)
            assertEquals(listOf(PlaybackSpeed.X1, PlaybackSpeed.X125, PlaybackSpeed.X15, PlaybackSpeed.X075), seen)
            job.cancel()
        }

    @Test
    fun aPlaybackErrorShowsAToastEventForASingleClipAndForTheContinuousReading() =
        audioTest {
            val player = FakePlayer()
            val model = vm(FakeAudio(manifests = listOf(manifest(ready, ready2))), player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.toggle("p1")
            player.onEnded?.invoke(PlaybackEnd.Error)
            runCurrent()
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.PlaybackFailed), events)
            events.clear()
            model.listenToLesson("p1", slots(*read("p1", "p2")))
            runCurrent()
            events.clear()
            player.onEnded?.invoke(PlaybackEnd.Error)
            runCurrent()
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.PlaybackFailed), events)
            job.cancel()
        }

    // ---- Continuous reading with on-demand clips (audio.md section 6, stage B) ----

    private fun blk(
        id: String,
        status: AudioStatus,
        clip: AudioClip? = null,
    ) = BlockAudio(id, status, clip)

    private fun ready(id: String) = blk(id, AudioStatus.Ready, clip(id))

    @Test
    fun listeningToTheLessonIsAvailableForAnyPlayableBlock() =
        audioTest {
            fun can(vararg blocks: BlockAudio) =
                vm(FakeAudio(manifests = listOf(manifest(*blocks)))).state.value.canListenToLesson
            assertTrue(can(ready("a")))
            assertTrue(can(blk("a", AudioStatus.OnRequest)))
            assertTrue(can(blk("a", AudioStatus.Pending, clip("a", voice = "serena"))))
            assertTrue(can(blk("a", AudioStatus.Failed, clip("a", voice = "serena"))))
            assertFalse(can(blk("a", AudioStatus.Pending)))
            assertFalse(can(blk("a", AudioStatus.Failed)))
        }

    private fun pendingOf(vararg ids: String) = manifest(*ids.map { blk(it, AudioStatus.Pending) }.toTypedArray())

    @Test
    fun startAsksForTheCurrentBlockAndTheNextTwoInOneCall() =
        audioTest {
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(
                                ready("r1"),
                                blk("o1", AudioStatus.OnRequest),
                                blk("o2", AudioStatus.OnRequest),
                                blk("o3", AudioStatus.OnRequest),
                            ),
                            pendingOf("o1", "o2", "o3"),
                        ),
                )
            val model = vm(audio, FakePlayer())
            runCurrent()
            model.listenToLesson("r1", slots(*read("r1", "o1", "o2", "o3")))
            runCurrent()
            // The window is the current block and the next two: r1 is ready, so o1 and o2 only.
            assertEquals(listOf(listOf("o1", "o2")), audio.requests)
        }

    @Test
    fun startAsksAtMostThreeNeverFailedAndNeverPastAGate() =
        audioTest {
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(
                                blk("f1", AudioStatus.Failed),
                                blk("o1", AudioStatus.OnRequest),
                                blk("o2", AudioStatus.Pending),
                                blk("o3", AudioStatus.OnRequest),
                                blk("o4", AudioStatus.OnRequest),
                            ),
                            pendingOf("o1", "o2", "o3", "o4"),
                        ),
                )
            val model = vm(audio, FakePlayer())
            runCurrent()
            model.listenToLesson("f1", slots(*read("f1", "o1", "o2", "o3", "o4")))
            runCurrent()
            assertEquals(listOf(listOf("o1", "o2", "o3")), audio.requests)

            val gated =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(blk("o1", AudioStatus.OnRequest), blk("o2", AudioStatus.OnRequest)),
                            pendingOf("o1", "o2"),
                        ),
                )
            val other = vm(gated, FakePlayer())
            runCurrent()
            other.listenToLesson("o1", slots(ReadingSlot.Read("o1"), ReadingSlot.Gate("q1"), ReadingSlot.Read("o2")))
            runCurrent()
            assertEquals(listOf(listOf("o1")), gated.requests)
        }

    @Test
    fun aRequestedBlockStillPendingIsNotAskedAgainAtTheNextStep() =
        audioTest {
            val player = FakePlayer()
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(
                                ready("r1"),
                                ready("r2"),
                                blk("o1", AudioStatus.OnRequest),
                                blk("o2", AudioStatus.OnRequest),
                            ),
                            manifest(
                                ready("r1"),
                                ready("r2"),
                                blk("o1", AudioStatus.Pending),
                                blk("o2", AudioStatus.Pending),
                            ),
                        ),
                )
            audio.requestAnswers +=
                answer(ready("r1"), ready("r2"), blk("o1", AudioStatus.Pending), blk("o2", AudioStatus.Pending))
            val model = vm(audio, player)
            runCurrent()
            model.listenToLesson("r1", slots(*read("r1", "r2", "o1", "o2")))
            runCurrent()
            assertEquals(listOf(listOf("o1")), audio.requests)
            player.finishClip()
            runCurrent()
            // r2's step slides the window to o2 only: o1 is already asked and pending.
            assertEquals(listOf(listOf("o1"), listOf("o2")), audio.requests)
        }

    @Test
    fun theReadingWaitsForARequestedBlockAndPlaysItWhenReady() =
        audioTest {
            val player = FakePlayer()
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(ready("r1"), blk("o1", AudioStatus.OnRequest)),
                            manifest(ready("r1"), blk("o1", AudioStatus.Pending)),
                            manifest(ready("r1"), ready("o1")),
                        ),
                )
            audio.requestAnswers += answer(ready("r1"), blk("o1", AudioStatus.Pending))
            val model = vm(audio, player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.listenToLesson("r1", slots(*read("r1", "o1")))
            runCurrent()
            player.finishClip()
            runCurrent()
            val s = model.state.value
            assertTrue(s.continuous)
            // The block just read keeps its mark and the autoscroll is not asked to move.
            assertEquals("r1", s.playingBlockId)
            assertEquals("o1", s.waitingBlockId)
            assertEquals(ReadingWait(first = false, announce = false), s.readingWait)
            assertEquals(listOf(LessonAudioEvent.Reading("r1")), events)
            advanceTimeBy(1_499)
            assertFalse(
                model.state.value.readingWait!!
                    .announce,
            )
            advanceTimeBy(1)
            runCurrent()
            assertTrue(
                model.state.value.readingWait!!
                    .announce,
            )
            advanceTimeBy(2_500)
            runCurrent()
            assertEquals(listOf("/audio/clips/r1", "/audio/clips/o1"), player.played)
            assertEquals("o1", model.state.value.playingBlockId)
            assertNull(model.state.value.readingWait)
            assertEquals(listOf(LessonAudioEvent.Reading("r1"), LessonAudioEvent.Reading("o1")), events)
            job.cancel()
        }

    @Test
    fun aRequestedBlockWithAnotherVoicesClipIsWaitedForNotPlayed() =
        audioTest {
            val player = FakePlayer()
            val old = clip("old", voice = "serena")
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(blk("o1", AudioStatus.Pending, old)),
                            manifest(blk("o1", AudioStatus.Pending, old)),
                            manifest(ready("o1")),
                        ),
                )
            val model = vm(audio, player)
            runCurrent()
            model.listenToLesson("o1", slots(*read("o1")))
            runCurrent()
            assertTrue(player.played.isEmpty())
            assertEquals(ReadingWait(first = true), model.state.value.readingWait)
            advanceTimeBy(4_000)
            runCurrent()
            assertEquals(listOf("/audio/clips/o1"), player.played)
        }

    @Test
    fun aRequestedBlockThatFailsPlaysAnotherVoicesClipOrIsSkipped() =
        audioTest {
            val player = FakePlayer()
            val old = clip("old", voice = "serena")
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(blk("o1", AudioStatus.OnRequest), blk("o2", AudioStatus.OnRequest), ready("r3")),
                            manifest(blk("o1", AudioStatus.Failed, old), blk("o2", AudioStatus.Failed), ready("r3")),
                        ),
                )
            audio.requestAnswers +=
                answer(blk("o1", AudioStatus.Pending, old), blk("o2", AudioStatus.Pending), ready("r3"))
            val model = vm(audio, player)
            runCurrent()
            model.listenToLesson("o1", slots(*read("o1", "o2", "r3")))
            runCurrent()
            advanceTimeBy(2_000)
            runCurrent()
            assertEquals(listOf("/audio/clips/old"), player.played)
            player.finishClip()
            runCurrent()
            // o2 failed without a clip: skipped.
            assertEquals(listOf("/audio/clips/old", "/audio/clips/r3"), player.played)
        }

    @Test
    fun after60sTheContinuousReadingSkipsTheBlockSilentlyAndGoesOn() =
        audioTest {
            val player = FakePlayer()
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(blk("o1", AudioStatus.OnRequest), ready("r2")),
                            manifest(blk("o1", AudioStatus.Pending), ready("r2")),
                        ),
                )
            audio.requestAnswers += answer(blk("o1", AudioStatus.Pending), ready("r2"))
            val model = vm(audio, player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.listenToLesson("o1", slots(*read("o1", "r2")))
            runCurrent()
            advanceTimeBy(59_999)
            assertTrue(player.played.isEmpty())
            advanceTimeBy(1)
            runCurrent()
            assertEquals(listOf("/audio/clips/r2"), player.played)
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.Reading("r2")), events)
            // The skipped block is not asked again in this reading.
            assertEquals(1, audio.requests.size)
            job.cancel()
        }

    @Test
    fun ifNothingIsLeftAfterTheGiveUpTheReadingStopsWithTheToastEvent() =
        audioTest {
            val player = FakePlayer()
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(ready("r1"), blk("o1", AudioStatus.OnRequest)),
                            manifest(ready("r1"), blk("o1", AudioStatus.Pending)),
                        ),
                )
            audio.requestAnswers += answer(ready("r1"), blk("o1", AudioStatus.Pending))
            val model = vm(audio, player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.listenToLesson("r1", slots(*read("r1", "o1")))
            runCurrent()
            player.finishClip()
            advanceTimeBy(60_000)
            runCurrent()
            assertFalse(model.state.value.continuous)
            assertNull(model.state.value.readingWait)
            assertEquals(listOf(LessonAudioEvent.Reading("r1"), LessonAudioEvent.PreparationFailed), events)
            job.cancel()
        }

    @Test
    fun stoppingDuringTheWaitEndsTheReadingForGood() =
        audioTest {
            val player = FakePlayer()
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(blk("o1", AudioStatus.OnRequest)),
                            manifest(blk("o1", AudioStatus.Pending)),
                            manifest(ready("o1")),
                        ),
                )
            audio.requestAnswers += answer(blk("o1", AudioStatus.Pending))
            val model = vm(audio, player)
            runCurrent()
            model.listenToLesson("o1", slots(*read("o1")))
            runCurrent()
            model.stop()
            assertFalse(model.state.value.continuous)
            assertNull(model.state.value.readingWait)
            assertNull(model.state.value.waitingBlockId)
            advanceTimeBy(70_000)
            runCurrent()
            assertTrue(player.played.isEmpty())
        }

    @Test
    fun anotherBlockDuringTheWaitReplacesItAndTheAwaitedOneNeverAutoplays() =
        audioTest {
            val player = FakePlayer()
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(blk("o1", AudioStatus.OnRequest), ready("r2")),
                            manifest(blk("o1", AudioStatus.Pending), ready("r2")),
                            manifest(ready("o1"), ready("r2")),
                        ),
                )
            audio.requestAnswers += answer(blk("o1", AudioStatus.Pending), ready("r2"))
            val model = vm(audio, player)
            runCurrent()
            model.listenToLesson("o1", slots(*read("o1", "r2")))
            runCurrent()
            model.toggle("r2")
            assertEquals(listOf("/audio/clips/r2"), player.played)
            assertFalse(model.state.value.continuous)
            advanceTimeBy(10_000)
            runCurrent()
            assertEquals(listOf("/audio/clips/r2"), player.played)
        }

    // ---- Review fixes (issue 75) ----

    @Test
    fun aStaleFailedRequestNeverUndoesANewerWait() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest), manifest(ready, requestedPending)))
            audio.requestAnswers += ApiResult.Failure(ApiFailure.Unauthorized)
            audio.requestAnswers += answer(ready, requestedPending)
            audio.requestDelays += 5_000L
            val model = vm(audio)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            // Tap (request A, slow), tap to cancel, tap again (request B).
            model.toggle("p4")
            runCurrent()
            model.toggle("p4")
            model.toggle("p4")
            runCurrent()
            assertEquals(2, audio.requests.size)
            assertEquals("p4", model.state.value.waitingBlockId)
            // A fails late: B's wait, state and give-up stay.
            advanceTimeBy(5_000)
            runCurrent()
            assertEquals("p4", model.state.value.waitingBlockId)
            assertEquals(setOf("p4"), model.state.value.requestedIds)
            assertTrue(events.isEmpty())
            advanceTimeBy(55_000)
            runCurrent()
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.NotReady), events)
            job.cancel()
        }

    @Test
    fun stoppingTheScreenCancelsTheGiveUpsAndThePollingAndStartingResumes() =
        audioTest {
            val audio = FakeAudio(manifests = listOf(manifest(ready, onRequest), manifest(ready, requestedPending)))
            audio.requestAnswers += answer(ready, requestedPending)
            val model = vm(audio)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.toggle("p4")
            runCurrent()
            model.onStopped()
            val calls = audio.manifestCalls
            assertTrue(
                model.state.value.requestedIds
                    .isEmpty(),
            )
            assertNull(model.state.value.waitingBlockId)
            advanceTimeBy(180_000)
            runCurrent()
            assertEquals(calls, audio.manifestCalls)
            assertTrue(events.isEmpty())
            // The first poll after the start gives the state back as the server has it; the requested block is not forgotten
            // by the server, so it keeps being polled (15 s: this device no longer waits for it).
            model.onStarted()
            runCurrent()
            assertEquals(calls + 1, audio.manifestCalls)
            advanceTimeBy(15_000)
            runCurrent()
            assertEquals(calls + 2, audio.manifestCalls)
            job.cancel()
        }

    @Test
    fun aFailedRequestForTheAwaitedBlockIsGivenUpAndTheReadingGoesOn() =
        audioTest {
            val player = FakePlayer()
            val audio = FakeAudio(manifests = listOf(manifest(blk("o1", AudioStatus.OnRequest), ready("r2"))))
            audio.requestAnswers += ApiResult.Failure(ApiFailure.Unauthorized)
            val model = vm(audio, player)
            val events = mutableListOf<LessonAudioEvent>()
            val job = launch { model.events.collect { events += it } }
            runCurrent()
            model.listenToLesson("o1", slots(*read("o1", "r2")))
            runCurrent()
            assertEquals(listOf("/audio/clips/r2"), player.played)
            assertEquals(listOf<LessonAudioEvent>(LessonAudioEvent.Reading("r2")), events)
            // Given up: not asked again in this reading.
            assertEquals(1, audio.requests.size)
            job.cancel()
        }

    @Test
    fun aFailedPrefetchIsAskedAgainAtTheNextStep() =
        audioTest {
            val player = FakePlayer()
            val audio = FakeAudio(manifests = listOf(manifest(ready("r1"), blk("o2", AudioStatus.OnRequest))))
            audio.requestAnswers += ApiResult.Failure(ApiFailure.Unauthorized)
            val model = vm(audio, player)
            runCurrent()
            model.listenToLesson("r1", slots(*read("r1", "o2")))
            runCurrent()
            assertEquals(listOf(listOf("o2")), audio.requests)
            assertEquals("r1", model.state.value.playingBlockId)
            assertTrue(
                model.state.value.requestedIds
                    .isEmpty(),
            )
            player.finishClip()
            runCurrent()
            assertEquals(listOf(listOf("o2"), listOf("o2")), audio.requests)
            assertEquals("o2", model.state.value.waitingBlockId)
            assertTrue(model.state.value.readingWait != null)
        }

    @Test
    fun aBlockBeyondTheWindowIsAskedAndWaitedForAfterConsecutiveGiveUps() =
        audioTest {
            val player = FakePlayer()
            val audio =
                FakeAudio(
                    manifests =
                        listOf(
                            manifest(
                                blk("o1", AudioStatus.OnRequest),
                                blk("o2", AudioStatus.OnRequest),
                                blk("o3", AudioStatus.OnRequest),
                                blk("o4", AudioStatus.OnRequest),
                                ready("r5"),
                            ),
                        ),
                )
            val model = vm(audio, player)
            runCurrent()
            model.listenToLesson("o1", slots(*read("o1", "o2", "o3", "o4", "r5")))
            runCurrent()
            assertEquals(listOf(listOf("o1", "o2", "o3")), audio.requests)
            advanceTimeBy(60_000)
            runCurrent()
            // o1..o3 gave up one after the other: o4 was asked and is waited for, r5 not played yet.
            assertTrue(audio.requests.flatten().contains("o4"))
            assertEquals("o4", model.state.value.waitingBlockId)
            assertTrue(player.played.isEmpty())
            advanceTimeBy(60_000)
            runCurrent()
            assertEquals(listOf("/audio/clips/r5"), player.played)
        }
}
