package com.teachme.core.model

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

private fun sttFailure(error: SttError): ApiFailure =
    ApiFailure.Unexpected(if (error == SttError.Unavailable) 503 else 400, ApiError(error.code))

private class FakeAudioRecorder : AudioRecorder {
    override val level = MutableStateFlow(0.5f)
    var audio: RecordedAudio? = RecordedAudio(byteArrayOf(1, 2, 3), 5_000)
    var startError: RecorderStartException? = null
    var starts = 0
    var stops = 0
    var cancels = 0
    var maxMs = 0L
    var interrupt: (RecorderInterruption) -> Unit = {}

    override fun start(
        maxDurationMs: Long,
        onInterrupted: (RecorderInterruption) -> Unit,
    ) {
        startError?.let { throw it }
        starts++
        maxMs = maxDurationMs
        interrupt = onInterrupted
    }

    override fun stop(): RecordedAudio? {
        stops++
        return audio
    }

    override fun cancel() {
        cancels++
    }
}

private class FakeSttRepository : SttRepository {
    override val capability: MutableStateFlow<SttCapability?> = MutableStateFlow(SttCapability(true))
    var capabilityAfterRefresh: SttCapability? = SttCapability(true)
    var refreshes = 0
    val uploads = mutableListOf<Pair<ByteArray, String?>>()
    val engines = mutableListOf<String?>()
    var answer: suspend () -> ApiResult<SttTranscript> = { ApiResult.Success(SttTranscript("ciao", "it")) }

    override suspend fun refreshCapability(): ApiResult<SttCapability> {
        refreshes++
        capability.value = capabilityAfterRefresh
        return ApiResult.Success(capabilityAfterRefresh ?: SttCapability(false))
    }

    override suspend fun transcribe(
        wav: ByteArray,
        language: String?,
        engine: String?,
    ): ApiResult<SttTranscript> {
        uploads += wav to language
        engines += engine
        return answer()
    }
}

private class FakeDictationPrefs : DictationPreferences {
    val enabledState = MutableStateFlow(true)
    val languageState = MutableStateFlow(DictationLanguage.Automatic)
    override val enabled: StateFlow<Boolean> = enabledState
    override val language: StateFlow<DictationLanguage> = languageState
    val engineState = MutableStateFlow<String?>(null)
    override val engine: StateFlow<String?> = engineState
    override val introSeen = MutableStateFlow(false)
    override val permissionRequested = MutableStateFlow(false)
    override val callIntroSeen = MutableStateFlow(false)

    override suspend fun setCallIntroSeen() {
        callIntroSeen.value = true
    }

    override suspend fun setEnabled(enabled: Boolean) {
        enabledState.value = enabled
    }

    override suspend fun setLanguage(language: DictationLanguage) {
        languageState.value = language
    }

    override suspend fun setEngine(id: String?) {
        engineState.value = id
    }

    override suspend fun setIntroSeen() {
        introSeen.value = true
    }

    override suspend fun setPermissionRequested() {
        permissionRequested.value = true
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class DictationControllerTest {
    private val recorder = FakeAudioRecorder()
    private val stt = FakeSttRepository()
    private val prefs = FakeDictationPrefs()
    private var readAloudStops = 0
    private val callActive = MutableStateFlow(false)

    private fun TestScope.controller() =
        DictationController(
            recorder,
            stt,
            prefs,
            { readAloudStops++ },
            // Not backgroundScope: advanceUntilIdle does not run background tasks.
            CoroutineScope(StandardTestDispatcher(testScheduler)),
            { testScheduler.currentTime },
            callActive,
        ).also { runCurrent() }

    private fun DictationController.startField(
        id: String = "chat",
        selection: () -> DictationSelection = { DictationSelection(0, 0) },
    ) = start(id, selection)

    @Test
    fun `a recording goes idle, recording, transcribing, inserted and back to idle`() =
        runTest {
            val c = controller()
            assertEquals(DictationState.Idle, c.state.value)
            c.startField()
            assertTrue(c.state.value is DictationState.Recording)
            assertTrue(c.isBusy)
            advanceTimeBy(3_150)
            assertEquals(3_100L, (c.state.value as DictationState.Recording).elapsedMs)
            c.stop()
            assertEquals(DictationState.Transcribing("chat", slow = false), c.state.value)
            advanceUntilIdle()
            assertEquals(DictationState.Inserted("chat", "ciao", DictationSelection(0, 0), false), c.state.value)
            assertFalse(c.isBusy)
            c.acknowledgeInserted()
            assertEquals(DictationState.Idle, c.state.value)
            assertEquals(1, recorder.stops)
        }

    @Test
    fun `a call ends a recording, keeps what was said and disables dictation until it is over`() =
        runTest {
            val c = controller()
            c.startField()
            advanceTimeBy(2_000)
            callActive.value = true
            advanceUntilIdle()
            assertEquals(1, recorder.stops)
            assertTrue(c.state.value is DictationState.Inserted)
            c.acknowledgeInserted()
            c.startField()
            assertEquals(DictationState.Idle, c.state.value)
            callActive.value = false
            runCurrent()
            c.startField()
            assertTrue(c.state.value is DictationState.Recording)
            c.cancel()
        }

    @Test
    fun `starting stops the read aloud and asks the recorder for 120 seconds`() =
        runTest {
            val c = controller()
            c.startField()
            assertEquals(1, readAloudStops)
            assertEquals(120_000L, recorder.maxMs)
        }

    @Test
    fun `the insertion point is the selection at the moment of the stop`() =
        runTest {
            val c = controller()
            var selection = DictationSelection(2, 2)
            c.startField(selection = { selection })
            advanceTimeBy(2_000)
            selection = DictationSelection(5, 9)
            c.stop()
            advanceUntilIdle()
            assertEquals(DictationSelection(5, 9), (c.state.value as DictationState.Inserted).selection)
        }

    @Test
    fun `the fixed language is sent and automatic sends none`() =
        runTest {
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertNull(stt.uploads.single().second)
            c.acknowledgeInserted()
            prefs.languageState.value = DictationLanguage.Italian
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals("it", stt.uploads.last().second)
        }

    @Test
    fun `the clock stops the recording at 120 seconds and flags the limit`() =
        runTest {
            recorder.audio = RecordedAudio(byteArrayOf(9), 120_000)
            val c = controller()
            c.startField()
            advanceTimeBy(119_000)
            assertTrue(c.state.value is DictationState.Recording)
            advanceTimeBy(1_500)
            val inserted = c.state.value
            assertTrue("was $inserted", inserted is DictationState.Inserted && inserted.reachedLimit)
            assertEquals(1, recorder.stops)
        }

    @Test
    fun `the recorder hitting its own limit ends the recording the same way`() =
        runTest {
            recorder.audio = RecordedAudio(byteArrayOf(9), 120_000)
            val c = controller()
            c.startField()
            advanceTimeBy(10_000)
            recorder.interrupt(RecorderInterruption.LimitReached)
            advanceUntilIdle()
            assertTrue((c.state.value as DictationState.Inserted).reachedLimit)
        }

    @Test
    fun `an interruption such as a call keeps what was recorded and is not a limit`() =
        runTest {
            val c = controller()
            c.startField()
            advanceTimeBy(4_000)
            recorder.interrupt(RecorderInterruption.FocusLost)
            advanceUntilIdle()
            val inserted = c.state.value as DictationState.Inserted
            assertFalse(inserted.reachedLimit)
            assertEquals(1, stt.uploads.size)
        }

    @Test
    fun `the remaining seconds show from 1 45 on`() =
        runTest {
            val c = controller()
            c.startField()
            advanceTimeBy(104_000)
            assertNull((c.state.value as DictationState.Recording).remainingSeconds)
            advanceTimeBy(1_500)
            assertEquals(15, (c.state.value as DictationState.Recording).remainingSeconds)
        }

    @Test
    fun `six seconds of silence raise the hint and sound clears it`() =
        runTest {
            val c = controller()
            recorder.level.value = 0f
            c.startField()
            advanceTimeBy(5_000)
            assertFalse((c.state.value as DictationState.Recording).silent)
            advanceTimeBy(1_500)
            assertTrue((c.state.value as DictationState.Recording).silent)
            recorder.level.value = 0.4f
            advanceTimeBy(300)
            assertFalse((c.state.value as DictationState.Recording).silent)
        }

    @Test
    fun `a recording under one second is not uploaded`() =
        runTest {
            recorder.audio = RecordedAudio(byteArrayOf(1), 600)
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(
                DictationState.Error("chat", DictationErrorKind.NothingRecognised, canRetry = false),
                c.state.value,
            )
            assertTrue(stt.uploads.isEmpty())
        }

    @Test
    fun `an empty transcript says nothing was recognised and keeps no audio`() =
        runTest {
            stt.answer = { ApiResult.Success(SttTranscript("  ", null)) }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(
                DictationState.Error("chat", DictationErrorKind.NothingRecognised, canRetry = false),
                c.state.value,
            )
        }

    @Test
    fun `the transcript is trimmed`() =
        runTest {
            stt.answer = { ApiResult.Success(SttTranscript("  ciao mondo \n", "it")) }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals("ciao mondo", (c.state.value as DictationState.Inserted).text)
        }

    @Test
    fun `a network error keeps the audio and retry uploads the same bytes`() =
        runTest {
            stt.answer = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.ConnectionRefused)) }
            val c = controller()
            c.startField(selection = { DictationSelection(4, 4) })
            c.stop()
            advanceUntilIdle()
            assertEquals(DictationState.Error("chat", DictationErrorKind.Network, canRetry = true), c.state.value)
            assertFalse(c.isBusy)
            stt.answer = { ApiResult.Success(SttTranscript("ok", null)) }
            c.retry()
            assertTrue(c.state.value is DictationState.Transcribing)
            advanceUntilIdle()
            assertEquals(2, stt.uploads.size)
            assertSame(stt.uploads[0].first, stt.uploads[1].first)
            assertEquals(
                DictationState.Inserted("chat", "ok", DictationSelection(4, 4), false),
                c.state.value,
            )
            assertEquals(1, recorder.stops) // the retry did not record again
        }

    @Test
    fun `a request that never answers times out after 150 seconds`() =
        runTest {
            stt.answer = { awaitCancellation() }
            val c = controller()
            c.startField()
            c.stop()
            advanceTimeBy(149_000)
            assertTrue(c.state.value is DictationState.Transcribing)
            advanceTimeBy(2_000)
            assertEquals(DictationState.Error("chat", DictationErrorKind.Timeout, canRetry = true), c.state.value)
        }

    @Test
    fun `a transport timeout is a timeout notice too`() =
        runTest {
            stt.answer = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(DictationErrorKind.Timeout, (c.state.value as DictationState.Error).kind)
        }

    @Test
    fun `after 8 seconds the transcription is flagged slow`() =
        runTest {
            stt.answer = { awaitCancellation() }
            val c = controller()
            c.startField()
            c.stop()
            advanceTimeBy(7_000)
            assertEquals(DictationState.Transcribing("chat", slow = false), c.state.value)
            advanceTimeBy(1_500)
            assertEquals(DictationState.Transcribing("chat", slow = true), c.state.value)
        }

    @Test
    fun `engine unavailable with dictation still on is a retryable warning`() =
        runTest {
            stt.answer = { ApiResult.Failure(sttFailure(SttError.Unavailable)) }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(
                DictationState.Error("chat", DictationErrorKind.EngineUnavailable, canRetry = true),
                c.state.value,
            )
            assertEquals(1, stt.refreshes)
        }

    @Test
    fun `engine unavailable then the server reports it off hides the microphone`() =
        runTest {
            stt.answer = { ApiResult.Failure(sttFailure(SttError.Unavailable)) }
            stt.capabilityAfterRefresh = SttCapability(false)
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(
                DictationState.Error("chat", DictationErrorKind.NoLongerAvailable, canRetry = false),
                c.state.value,
            )
            assertFalse(c.micAvailable.value)
            c.retry() // nothing kept
            assertEquals(1, stt.uploads.size)
        }

    @Test
    fun `a too large recording is a generic warning that is not retried`() =
        runTest {
            stt.answer = { ApiResult.Failure(sttFailure(SttError.PayloadTooLarge)) }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(DictationState.Error("chat", DictationErrorKind.Other, canRetry = false), c.state.value)
            assertEquals(0, stt.refreshes)
        }

    @Test
    fun `a ended session is silent`() =
        runTest {
            stt.answer = { ApiResult.Failure(ApiFailure.Unauthorized) }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(DictationState.Idle, c.state.value)
        }

    @Test
    fun `cancel while recording drops the audio and uploads nothing`() =
        runTest {
            val c = controller()
            c.startField()
            advanceTimeBy(2_000)
            c.cancel()
            advanceUntilIdle()
            assertEquals(DictationState.Idle, c.state.value)
            assertEquals(1, recorder.cancels)
            assertEquals(0, recorder.stops)
            assertTrue(stt.uploads.isEmpty())
        }

    @Test
    fun `cancel while transcribing aborts the request and inserts nothing`() =
        runTest {
            val gate = CompletableDeferred<ApiResult<SttTranscript>>()
            stt.answer = { gate.await() }
            val c = controller()
            c.startField()
            c.stop()
            runCurrent()
            c.cancel()
            assertEquals(DictationState.Idle, c.state.value)
            gate.complete(ApiResult.Success(SttTranscript("late", null)))
            advanceUntilIdle()
            assertEquals(DictationState.Idle, c.state.value)
        }

    @Test
    fun `a recorder that cannot start is a mic busy notice`() =
        runTest {
            recorder.startError = RecorderStartException("busy")
            val c = controller()
            c.startField()
            assertEquals(DictationState.Error("chat", DictationErrorKind.MicBusy, canRetry = false), c.state.value)
            assertFalse(c.isBusy)
        }

    @Test
    fun `leaving the screen discards the recording and leaves a notice`() =
        runTest {
            val c = controller()
            c.startField()
            advanceTimeBy(2_000)
            c.onLeftScreen()
            assertEquals(DictationState.Error("chat", DictationErrorKind.LeftScreen, canRetry = false), c.state.value)
            assertEquals(1, recorder.cancels)
            advanceTimeBy(5_000)
            assertTrue(stt.uploads.isEmpty())
        }

    @Test
    fun `leaving the screen while transcribing aborts silently`() =
        runTest {
            stt.answer = { awaitCancellation() }
            val c = controller()
            c.startField()
            c.stop()
            runCurrent()
            c.onLeftScreen()
            assertEquals(DictationState.Idle, c.state.value)
        }

    @Test
    fun `a second field cannot start while one is busy`() =
        runTest {
            val c = controller()
            c.startField("a")
            c.startField("b")
            assertEquals("a", (c.state.value as DictationState.Recording).fieldId)
            assertEquals(1, recorder.starts)
            c.stop()
            c.startField("b")
            assertEquals(1, recorder.starts) // transcribing still blocks it
        }

    @Test
    fun `turning dictation off discards a recording in progress`() =
        runTest {
            val c = controller()
            c.startField()
            advanceTimeBy(1_000)
            prefs.enabledState.value = false
            runCurrent()
            assertEquals(DictationState.Idle, c.state.value)
            assertEquals(1, recorder.cancels)
            assertFalse(c.micAvailable.value)
            c.startField()
            assertEquals(1, recorder.starts)
        }

    @Test
    fun `the microphone shows only when the server offers dictation`() =
        runTest {
            stt.capability.value = null
            val c = controller()
            assertFalse(c.micAvailable.value)
            stt.capability.value = SttCapability(true)
            runCurrent()
            assertTrue(c.micAvailable.value)
            stt.capability.value = SttCapability(false)
            runCurrent()
            assertFalse(c.micAvailable.value)
        }

    @Test
    fun `dismissing the notice drops the kept audio and a new recording replaces it`() =
        runTest {
            stt.answer = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Other)) }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            c.dismissError()
            assertEquals(DictationState.Idle, c.state.value)
            c.retry()
            assertEquals(DictationState.Idle, c.state.value)
            assertEquals(1, stt.uploads.size)
        }

    @Test
    fun `permission flow marks the field and returns to idle when refused`() =
        runTest {
            val c = controller()
            c.beginPermissionRequest("chat")
            assertEquals(DictationState.RequestingPermission("chat"), c.state.value)
            assertTrue(c.isBusy)
            c.permissionDenied()
            assertEquals(DictationState.Idle, c.state.value)
        }

    @Test
    fun `the wav of a recording is passed through untouched`() =
        runTest {
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertArrayEquals(byteArrayOf(1, 2, 3), stt.uploads.single().first)
        }

    @Test
    fun `a slow CPU transcription of 100 seconds still succeeds`() =
        runTest {
            stt.answer = {
                kotlinx.coroutines.delay(100_000)
                ApiResult.Success(SttTranscript("lungo", "it"))
            }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertTrue(c.state.value is DictationState.Inserted)
        }

    @Test
    fun `invalid audio and invalid language cannot be retried`() =
        runTest {
            for (error in listOf(SttError.InvalidAudio, SttError.InvalidLanguage)) {
                stt.answer = { ApiResult.Failure(sttFailure(error)) }
                val c = controller()
                c.startField()
                c.stop()
                advanceUntilIdle()
                assertEquals(DictationState.Error("chat", DictationErrorKind.Other, canRetry = false), c.state.value)
                c.retry()
                assertEquals(DictationErrorKind.Other, (c.state.value as DictationState.Error).kind)
            }
        }

    @Test
    fun `a field leaving while recording drops the recording`() =
        runTest {
            val c = controller()
            c.startField()
            c.fieldLeft("chat")
            assertEquals(DictationState.Idle, c.state.value)
            assertEquals(1, recorder.cancels)
        }

    @Test
    fun `another field leaving changes nothing`() =
        runTest {
            val c = controller()
            c.startField()
            c.fieldLeft("other")
            assertTrue(c.state.value is DictationState.Recording)
        }

    @Test
    fun `a transcription survives its field leaving and is applied when the field returns`() =
        runTest {
            val gate = CompletableDeferred<Unit>()
            stt.answer = {
                gate.await()
                ApiResult.Success(SttTranscript("ciao", "it"))
            }
            val c = controller()
            c.startField()
            c.stop()
            runCurrent()
            c.fieldLeft("chat")
            assertTrue(c.state.value is DictationState.Transcribing)
            c.rebind("chat") { DictationSelection(0, 0) }
            gate.complete(Unit)
            advanceUntilIdle()
            assertEquals(DictationState.Inserted("chat", "ciao", DictationSelection(0, 0), false), c.state.value)
        }

    private fun TestScope.detachedResult(
        c: DictationController,
        gate: CompletableDeferred<Unit>,
    ) {
        c.startField()
        c.stop()
        runCurrent()
        c.fieldLeft("chat")
        gate.complete(Unit)
        advanceUntilIdle()
    }

    private fun gatedAnswer(): CompletableDeferred<Unit> {
        val gate = CompletableDeferred<Unit>()
        stt.answer = {
            gate.await()
            ApiResult.Success(SttTranscript("ciao", "it"))
        }
        return gate
    }

    @Test
    fun `a result arriving while the field is away stays pending and is applied when it returns`() =
        runTest {
            val gate = gatedAnswer()
            val c = controller()
            detachedResult(c, gate)
            val pending = DictationState.Inserted("chat", "ciao", DictationSelection(0, 0), false)
            assertEquals(pending, c.state.value)
            assertFalse(c.isBusy)
            c.fieldLeft("chat") // a pending result survives another leave
            c.rebind("chat") { DictationSelection(0, 0) }
            assertEquals(pending, c.state.value)
        }

    @Test
    fun `leaving the screen discards a pending result of a detached field`() =
        runTest {
            val gate = gatedAnswer()
            val c = controller()
            detachedResult(c, gate)
            c.onLeftScreen()
            assertEquals(DictationState.Idle, c.state.value)
        }

    @Test
    fun `starting on another field discards a pending result of a detached field`() =
        runTest {
            val gate = gatedAnswer()
            val c = controller()
            detachedResult(c, gate)
            c.startField("other")
            assertEquals("other", (c.state.value as DictationState.Recording).fieldId)
        }

    private fun twoEngines() =
        SttCapability(true, 120, listOf(SttEngine("local", false), SttEngine("elevenlabs", true)), "elevenlabs")

    @Test
    fun `no engine is sent without an explicit choice`() =
        runTest {
            stt.capability.value = twoEngines()
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(listOf<String?>(null), stt.engines)
        }

    @Test
    fun `a valid choice is sent and a stale one is not`() =
        runTest {
            stt.capability.value = twoEngines()
            prefs.engineState.value = "local"
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            prefs.engineState.value = "gone"
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(listOf<String?>("local", null), stt.engines)
        }

    @Test
    fun `invalid_engine refreshes the capability and allows a retry`() =
        runTest {
            stt.capability.value = twoEngines()
            prefs.engineState.value = "local"
            stt.answer = {
                ApiResult.Failure(
                    ApiFailure.Unexpected(400, ApiError("invalid_engine", "x")),
                )
            }
            val c = controller()
            c.startField()
            c.stop()
            advanceUntilIdle()
            assertEquals(1, stt.refreshes)
            assertEquals(DictationState.Error("chat", DictationErrorKind.Other, canRetry = true), c.state.value)
        }

    @Test
    fun `a stored choice is sent even when the capability is unknown`() =
        runTest {
            prefs.engineState.value = "local"
            val c = controller()
            c.startField()
            // The capability becomes unknown while recording (e.g. a failed refresh): the stored id is still sent.
            stt.capability.value = null
            c.stop()
            advanceUntilIdle()
            assertEquals(listOf<String?>("local"), stt.engines)
        }
}
