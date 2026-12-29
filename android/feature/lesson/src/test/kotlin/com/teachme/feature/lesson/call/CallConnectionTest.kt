package com.teachme.feature.lesson.call

import com.teachme.core.model.BackendSettings
import com.teachme.core.model.RecorderStartException
import com.teachme.core.model.SettingsRepository
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import okhttp3.HttpUrl
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class CallConnectionTest {
    internal class FakeSettings : SettingsRepository {
        override val settings: Flow<BackendSettings> = MutableStateFlow(BackendSettings("http://host:8080", "tok", "u"))

        override suspend fun current() = BackendSettings("http://host:8080", "tok", "u")

        override suspend fun update(settings: BackendSettings) = Unit
    }

    internal class FakeSocket :
        CallSocketFactory,
        CallSocket {
        lateinit var listener: CallSocketListener
        var url = ""
        var token = ""
        val texts = mutableListOf<String>()
        val binaries = mutableListOf<ByteArray>()
        var closed = false
        var rejectToken = false

        override fun open(
            url: HttpUrl,
            token: String,
            listener: CallSocketListener,
        ): CallSocket {
            require(!rejectToken) { "Unexpected char in header" }
            this.url = url.toString()
            this.token = token
            this.listener = listener
            return this
        }

        override fun sendText(text: String) {
            texts += text
        }

        override fun sendBinary(bytes: ByteArray) {
            binaries += bytes
        }

        override fun close() {
            closed = true
        }
    }

    internal class FakeMicrophone : CallMicrophone {
        var onAudio: ((ByteArray, Int) -> Unit)? = null
        var onFailure: () -> Unit = {}
        var broken = false

        override fun start(
            onAudio: (pcm: ByteArray, length: Int) -> Unit,
            onFailure: () -> Unit,
        ) {
            if (broken) throw RecorderStartException("busy")
            this.onAudio = onAudio
            this.onFailure = onFailure
        }

        override fun stop() {
            onAudio = null
        }
    }

    internal class FakePlayer : TeacherPlayer {
        val played = mutableListOf<Int>()
        private var onEnded: ((Boolean) -> Unit)? = null
        var released = false

        override fun play(
            clip: ByteArray,
            onEnded: (played: Boolean) -> Unit,
        ) {
            check(this.onEnded == null) { "Sentences overlap" }
            played += clip.single().toInt()
            this.onEnded = onEnded
        }

        fun finish(ok: Boolean = true) {
            val callback = checkNotNull(onEnded)
            onEnded = null
            callback(ok)
        }

        override fun stop() {
            onEnded = null
        }

        override fun release() {
            released = true
        }
    }

    internal class Call(
        scope: TestScope,
    ) {
        val socket = FakeSocket()
        val microphone = FakeMicrophone()
        val player = FakePlayer()
        val events = mutableListOf<CallEvent>()
        val connection =
            CallConnection(
                FakeSettings(),
                socket,
                microphone,
                player,
                SilenceEndOfUtteranceDetector(),
                scope,
                log = {},
            )

        fun text(text: String) = socket.listener.onText(text)

        fun sentence(
            turn: Int,
            id: Int,
        ) {
            text("""{"type":"teacher_audio","turn":$turn,"seq":$id,"duration_ms":100}""")
            socket.listener.onBinary(byteArrayOf(id.toByte()))
        }

        fun turnEnd(turn: Int) = text("""{"type":"turn_end","turn":$turn}""")

        fun speak() {
            val loud = ByteArray(16_000) { if (it % 2 == 1) 0x20 else 0 }
            microphone.onAudio?.invoke(loud, loud.size)
            val silence = ByteArray(32_000)
            microphone.onAudio?.invoke(silence, silence.size)
        }
    }

    private fun call(test: suspend TestScope.(Call) -> Unit) =
        runTest(UnconfinedTestDispatcher()) {
            val call = Call(this)
            val connecting = async { call.connection.connect("c1") }
            call.socket.listener.onOpen()
            connecting.await()
            val collecting =
                call.connection.events
                    .onEach { call.events += it }
                    .launchIn(backgroundScope)
            test(call)
            call.connection.close()
            collecting.cancel()
        }

    private fun finished(turn: Int) = """{"type":"playback_finished","turn":$turn}"""

    @Test
    fun opensWithTheTokenAndStartsListening() =
        call { call ->
            assertEquals("http://host:8080/api/v1/calls/c1/ws", call.socket.url)
            assertEquals("tok", call.socket.token)
            assertTrue(call.microphone.onAudio != null)
        }

    @Test
    fun sendsAWholeUtteranceAsOneBinaryFrame() =
        call { call ->
            call.turnEnd(1)
            call.speak()
            runCurrent()
            assertEquals(1, call.socket.binaries.size)
            val utterance = call.socket.binaries.single()
            assertTrue(utterance.size > 16_000)
            assertFalse(call.connection.learnerSpeaking.value)
        }

    @Test
    fun learnerAudioIsIgnoredUntilTheOpeningTurnHasPlayed() =
        call { call ->
            call.speak()
            call.sentence(1, 1)
            call.turnEnd(1)
            call.speak()
            runCurrent()
            assertTrue(call.socket.binaries.isEmpty())
            call.player.finish()
            call.speak()
            runCurrent()
            assertEquals(1, call.socket.binaries.size)
        }

    @Test
    fun anEmptyOpeningTurnOpensTheMicrophone() =
        call { call ->
            call.speak()
            runCurrent()
            assertTrue(call.socket.binaries.isEmpty())
            call.turnEnd(1)
            call.speak()
            runCurrent()
            assertEquals(1, call.socket.binaries.size)
            assertTrue(call.socket.texts.isEmpty())
        }

    @Test
    fun theMicrophoneReopensAfterATeacherTurn() =
        call { call ->
            call.turnEnd(1)
            call.sentence(2, 1)
            call.player.finish()
            call.turnEnd(2)
            call.speak()
            runCurrent()
            assertEquals(1, call.socket.binaries.size)
        }

    @Test
    fun aMutedOrDiscardedUtteranceIsNotSent() =
        call { call ->
            call.turnEnd(1)
            val loud = ByteArray(16_000) { if (it % 2 == 1) 0x20 else 0 }
            call.microphone.onAudio?.invoke(loud, loud.size)
            runCurrent()
            assertTrue(call.connection.learnerSpeaking.value)
            call.sentence(2, 1)
            runCurrent()
            assertFalse(call.connection.learnerSpeaking.value)
            call.speak()
            call.player.finish()
            call.turnEnd(2)
            call.connection.setMicMuted(true)
            call.speak()
            runCurrent()
            assertTrue(call.socket.binaries.isEmpty())
        }

    @Test
    fun playsSentencesInOrderAndReportsAfterTurnEndAndPlayback() =
        call { call ->
            call.sentence(1, 1)
            call.sentence(1, 2)
            runCurrent()
            assertEquals(listOf(1), call.player.played)
            assertTrue(call.connection.teacherSpeaking.value)
            call.player.finish()
            call.player.finish()
            runCurrent()
            // The queue is empty but the turn is not over.
            assertTrue(call.socket.texts.isEmpty())
            assertTrue(call.connection.teacherSpeaking.value)
            call.turnEnd(1)
            runCurrent()
            assertEquals(listOf(finished(1)), call.socket.texts)
            assertFalse(call.connection.teacherSpeaking.value)
        }

    @Test
    fun turnEndBeforePlaybackWaitsForTheLastSentenceEvenIfItFails() =
        call { call ->
            call.sentence(1, 1)
            call.turnEnd(1)
            call.sentence(2, 2)
            runCurrent()
            assertTrue(call.socket.texts.isEmpty())
            call.player.finish(ok = false)
            runCurrent()
            assertEquals(listOf(finished(1)), call.socket.texts)
            assertTrue(call.connection.teacherSpeaking.value)
            call.turnEnd(2)
            call.player.finish()
            runCurrent()
            assertEquals(listOf(finished(1), finished(2)), call.socket.texts)
        }

    @Test
    fun aTurnWithoutAudioSendsNothing() =
        call { call ->
            call.turnEnd(1)
            runCurrent()
            assertTrue(call.socket.texts.isEmpty())
            assertFalse(call.connection.teacherSpeaking.value)
        }

    @Test
    fun ignoresUnknownTypesAndUnpairedBinaries() =
        call { call ->
            call.text("""{"type":"stop_speaking"}""")
            call.socket.listener.onBinary(byteArrayOf(9))
            call.text("""{"type":"teacher_audio","turn":1,"seq":1,"duration_ms":1}""")
            call.text("""{"type":"partial_text"}""")
            call.socket.listener.onBinary(byteArrayOf(9))
            runCurrent()
            assertTrue(call.player.played.isEmpty())
            assertTrue(call.events.isEmpty())
        }

    @Test
    fun forwardsToolCallsAndSendsResultsAndMessages() =
        call { call ->
            call.text("""{"type":"tool_call","id":"a","name":"end_call","arguments":{}}""")
            runCurrent()
            val tool = call.events.single() as CallEvent.ToolCall
            assertEquals("end_call", tool.name)
            call.connection.sendToolResult("a", "ok")
            call.connection.sendAppMessage("[pause_check]")
            assertEquals(
                listOf(ClientFrames.toolResult("a", "ok"), ClientFrames.appMessage("[pause_check]")),
                call.socket.texts,
            )
        }

    @Test
    fun endFromTheTeacherLetsTheSpeechFinish() =
        call { call ->
            call.sentence(1, 1)
            call.sentence(1, 2)
            call.text("""{"type":"end","reason":"teacher"}""")
            call.socket.listener.onClosed()
            runCurrent()
            assertTrue(call.events.isEmpty())
            assertTrue(call.microphone.onAudio == null)
            call.player.finish()
            call.player.finish()
            runCurrent()
            assertEquals(listOf<CallEvent>(CallEvent.Ended(CallEndedBy.Teacher)), call.events)
            assertEquals(listOf(1, 2), call.player.played)
            assertTrue(call.player.released)
            assertTrue(call.socket.texts.isEmpty())
        }

    @Test
    fun endOnErrorStopsAtOnce() =
        call { call ->
            call.sentence(1, 1)
            call.text("""{"type":"end","reason":"error"}""")
            runCurrent()
            assertEquals(listOf<CallEvent>(CallEvent.Ended(CallEndedBy.Error)), call.events)
            assertTrue(call.player.released)
            assertTrue(call.socket.closed)
        }

    @Test
    fun endFromTheAppIsSentOnceAndStopsEverything() =
        call { call ->
            call.sentence(1, 1)
            runCurrent()
            call.connection.close()
            call.connection.close()
            assertEquals(listOf(ClientFrames.end()), call.socket.texts)
            assertTrue(call.socket.closed)
            assertTrue(call.player.released)
            assertTrue(call.microphone.onAudio == null)
        }

    @Test
    fun aDropWithoutEndFails() =
        call { call ->
            call.socket.listener.onClosed()
            runCurrent()
            assertEquals(listOf<CallEvent>(CallEvent.Failed), call.events)
            assertTrue(call.microphone.onAudio == null)
        }

    @Test
    fun aDeadMicrophoneFails() =
        call { call ->
            call.microphone.onFailure()
            runCurrent()
            assertEquals(listOf<CallEvent>(CallEvent.Failed), call.events)
        }

    @Test
    fun aRefusedConnectionThrowsWithItsStatus() =
        runTest(UnconfinedTestDispatcher()) {
            val call = Call(this)
            val connecting = async { runCatching { call.connection.connect("c1") } }
            call.socket.listener.onClosed(409)
            val error = connecting.await().exceptionOrNull() as CallConnectException
            assertEquals(409, error.httpStatus)
            assertTrue(call.microphone.onAudio == null)
        }

    @Test
    fun aRefusedTokenIsReportedToTheSessionHandling() =
        runTest(UnconfinedTestDispatcher()) {
            val socket = FakeSocket()
            val refused = mutableListOf<String>()
            val connection =
                CallConnection(
                    FakeSettings(),
                    socket,
                    FakeMicrophone(),
                    FakePlayer(),
                    SilenceEndOfUtteranceDetector(),
                    this,
                    log = {},
                    onUnauthorized = { refused += it },
                )
            val connecting = async { runCatching { connection.connect("c1") } }
            socket.listener.onClosed(401)
            connecting.await()
            assertEquals(listOf("tok"), refused)
        }

    @Test
    fun closingWhileConnectingDoesNotHangNorStartTheMicrophone() =
        runTest(UnconfinedTestDispatcher()) {
            val call = Call(this)
            val connecting = async { runCatching { call.connection.connect("c1") } }
            call.connection.close()
            assertTrue(connecting.await().exceptionOrNull() is CallConnectException)
            assertTrue(call.microphone.onAudio == null)
            assertTrue(call.socket.texts.isEmpty())
        }

    @Test
    fun aTokenThatCannotBeSentThrowsAsAConnectFailure() =
        runTest(UnconfinedTestDispatcher()) {
            val call = Call(this)
            call.socket.rejectToken = true
            val error = runCatching { call.connection.connect("c1") }.exceptionOrNull()
            assertTrue(error is CallConnectException)
        }

    @Test
    fun aMicrophoneThatCannotOpenClosesTheConnection() =
        runTest(UnconfinedTestDispatcher()) {
            val call = Call(this)
            call.microphone.broken = true
            val connecting = async { runCatching { call.connection.connect("c1") } }
            call.socket.listener.onOpen()
            assertTrue(connecting.await().exceptionOrNull() is CallConnectException)
            assertTrue(call.socket.closed)
        }
}
