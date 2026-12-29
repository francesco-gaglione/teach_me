package com.teachme.feature.lesson.call

import android.util.Log
import com.teachme.core.model.RecorderStartException
import com.teachme.core.model.SettingsRepository
import com.teachme.core.model.normalizedBaseUrl
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

private const val TAG = "CallConnection"

/** The backend numbers turns from 1: the first one is the teacher's opening. */
private const val OPENING_TURN = 1
private const val HTTP_UNAUTHORIZED = 401

/** What the backend, or the connection itself, asks of the call session. */
sealed interface CallEvent {
    /** A teacher tool to run; answer with [CallConnection.sendToolResult]. */
    data class ToolCall(
        val id: String,
        val name: String,
        val arguments: JsonObject,
    ) : CallEvent

    /** The backend ended the call; the teacher's last words have played. Nothing follows. */
    data class Ended(
        val reason: CallEndedBy,
    ) : CallEvent

    /** The connection dropped, or the microphone died, without an `end` event. Nothing follows. */
    data object Failed : CallEvent
}

/** The connection could not be opened; [httpStatus] is set when the backend refused it. */
class CallConnectException(
    message: String,
    val httpStatus: Int? = null,
    cause: Throwable? = null,
) : RuntimeException(message, cause)

/**
 * The app side of one call: the WebSocket, the microphone and the teacher's speech. One instance per call.
 *
 * Every method must be called on the thread of [scope]'s dispatcher (the main thread in the app, as the player
 * requires), which must be single-threaded: all the state is confined to it.
 */
class CallConnection(
    private val settings: SettingsRepository,
    private val sockets: CallSocketFactory,
    private val microphone: CallMicrophone,
    private val player: TeacherPlayer,
    private val detector: EndOfUtteranceDetector,
    private val scope: CoroutineScope,
    private val log: (String) -> Unit = { Log.w(TAG, it) },
    /** The backend refused the token with a `401`: the app's session handling, as for any other request. */
    private val onUnauthorized: suspend (token: String) -> Unit = {},
) {
    private val eventChannel = Channel<CallEvent>(Channel.UNLIMITED)

    /** In order, buffered until collected; for a single collector. */
    val events: Flow<CallEvent> = eventChannel.receiveAsFlow()

    private val speaking = MutableStateFlow(false)

    /** True from a turn's first sentence until it has played to the end, pauses between sentences included. */
    val teacherSpeaking: StateFlow<Boolean> = speaking.asStateFlow()

    private val learner = MutableStateFlow(false)
    val learnerSpeaking: StateFlow<Boolean> = learner.asStateFlow()

    val learnerLevel: StateFlow<Float> get() = detector.learnerLevel

    /** Level of the teacher's audio being played, 0..1. */
    val teacherLevel: StateFlow<Float> get() = player.level

    private sealed interface Signal {
        data object Open : Signal

        class Text(
            val text: String,
        ) : Signal

        class Binary(
            val bytes: ByteArray,
        ) : Signal

        class Closed(
            val httpStatus: Int?,
        ) : Signal

        data object MicrophoneFailed : Signal
    }

    /** Everything that comes from other threads goes through here, in order. */
    private val signals = Channel<Signal>(Channel.UNLIMITED)

    /** A turn that has sentences and has not finished playing. */
    private class Turn {
        var pendingClips = 0
        var ended = false
    }

    private class Clip(
        val turn: Int,
        val bytes: ByteArray,
    )

    private val turns = LinkedHashMap<Int, Turn>()
    private val queue = ArrayDeque<Clip>()
    private var playing: Clip? = null

    /** The learner is not listened to until the opening turn has played. */
    private var openingPending = true

    /** Turn of the `teacher_audio` header whose binary frame has not arrived yet. */
    private var header: Int? = null

    /** Set by the backend's `end`: the call is over once the speech in progress has played. */
    private var endedBy: CallEndedBy? = null

    private val opened = CompletableDeferred<Unit>()
    private var socket: CallSocket? = null
    private var jobs: List<Job> = emptyList()
    private var closed = false
    private var deaf = false

    /** Opens the connection for [callId] and starts listening. Returns when open; throws [CallConnectException]. */
    suspend fun connect(callId: String) {
        check(socket == null && !closed) { "A CallConnection is used once" }
        val current = settings.current()
        if (closed) throw CallConnectException("Closed while connecting")
        val url =
            callSocketUrl(current.baseUrl.normalizedBaseUrl(), callId)
                ?: throw CallConnectException("Malformed backend address")
        jobs =
            listOf(
                scope.launch { for (signal in signals) handle(signal) },
                scope.launch { detector.events.collect(::onUtterance) },
            )
        // Closed before the socket opens: the opening turn may complete before this function resumes.
        detector.onTeacherPlaybackStarted()
        try {
            socket = sockets.open(url, current.token, listener())
            opened.await()
            if (closed) throw CallConnectException("Closed while connecting")
            microphone.start(
                onAudio = { pcm, length -> detector.onAudio(pcm, length) },
                onFailure = { signals.trySend(Signal.MicrophoneFailed) },
            )
        } catch (e: CallConnectException) {
            shutDown()
            if (e.httpStatus == HTTP_UNAUTHORIZED) onUnauthorized(current.token)
            throw e
        } catch (e: CancellationException) {
            shutDown()
            throw e
        } catch (e: IllegalArgumentException) {
            // A token that cannot go in a header.
            shutDown()
            throw CallConnectException("The call could not start", cause = e)
        } catch (e: RecorderStartException) {
            shutDown()
            throw CallConnectException("The call could not start", cause = e)
        }
    }

    fun setMicMuted(muted: Boolean) = detector.setMicMuted(muted)

    /**
     * The learner is not heard again in this call: the microphone stops and an utterance in progress is dropped.
     * Unlike a mute, nothing can undo it. The connection stays open.
     */
    fun stopListening() {
        if (closed) return
        deaf = true
        microphone.stop()
        // Drops what the detector has collected.
        detector.onTeacherPlaybackStarted()
        learner.value = false
    }

    fun sendToolResult(
        id: String,
        result: String,
    ) = sendText(ClientFrames.toolResult(id, result))

    fun sendAppMessage(text: String) = sendText(ClientFrames.appMessage(text))

    /** Ends the call from the app: tells the backend, stops the audio at once. Safe to repeat. */
    fun close() {
        if (closed) return
        if (opened.isCompleted && endedBy == null) sendText(ClientFrames.end())
        shutDown()
    }

    private fun sendText(text: String) {
        if (!closed && endedBy == null) socket?.sendText(text)
    }

    private fun listener() =
        object : CallSocketListener {
            override fun onOpen() {
                signals.trySend(Signal.Open)
            }

            override fun onText(text: String) {
                signals.trySend(Signal.Text(text))
            }

            override fun onBinary(bytes: ByteArray) {
                signals.trySend(Signal.Binary(bytes))
            }

            override fun onClosed(httpStatus: Int?) {
                signals.trySend(Signal.Closed(httpStatus))
            }
        }

    private fun handle(signal: Signal) {
        if (closed) return
        when (signal) {
            Signal.Open -> opened.complete(Unit)
            // After `end` the backend closes the socket: what is left is only the speech still playing.
            is Signal.Text -> if (endedBy == null) onText(signal.text)
            is Signal.Binary -> if (endedBy == null) onClip(signal.bytes)
            is Signal.Closed -> onSocketClosed(signal.httpStatus)
            Signal.MicrophoneFailed -> fail()
        }
    }

    private fun onSocketClosed(httpStatus: Int?) {
        when {
            endedBy != null -> Unit
            !opened.isCompleted ->
                opened.completeExceptionally(CallConnectException("The connection was not opened", httpStatus))
            else -> fail()
        }
    }

    private fun fail() {
        eventChannel.trySend(CallEvent.Failed)
        shutDown()
    }

    private fun onText(text: String) {
        if (header != null) {
            log("teacher_audio header without its clip")
            header = null
        }
        when (val frame = parseServerFrame(text)) {
            null -> log("Ignored a frame")
            is ServerFrame.TeacherAudio -> {
                turns.getOrPut(frame.turn) { Turn() }
                header = frame.turn
            }
            is ServerFrame.TurnEnd -> {
                // A turn without sentences is not tracked: the backend does not wait for it.
                val turn = turns[frame.turn]
                if (turn != null) {
                    turn.ended = true
                } else if (frame.turn == OPENING_TURN) {
                    openingPending = false
                }
                completeTurns()
            }
            is ServerFrame.ToolCall ->
                eventChannel.trySend(CallEvent.ToolCall(frame.id, frame.name, frame.arguments))
            is ServerFrame.End -> onEnd(frame.reason)
        }
    }

    private fun onClip(bytes: ByteArray) {
        val number = header ?: return log("Ignored a binary frame without header")
        header = null
        val turn = turns[number] ?: return
        turn.pendingClips++
        queue.addLast(Clip(number, bytes))
        if (!speaking.value) {
            speaking.value = true
            detector.onTeacherPlaybackStarted()
        }
        playNext()
    }

    private fun playNext() {
        if (playing != null) return
        val clip = queue.removeFirstOrNull() ?: return
        playing = clip
        player.play(clip.bytes) { played -> onClipEnded(clip, played) }
    }

    private fun onClipEnded(
        clip: Clip,
        played: Boolean,
    ) {
        if (closed || playing !== clip) return
        // A clip that cannot be played counts as played: the backend must not wait for it for ever.
        if (!played) log("A sentence could not be played")
        playing = null
        turns[clip.turn]?.let { it.pendingClips-- }
        playNext()
        completeTurns()
    }

    private fun completeTurns() {
        val done = turns.filterValues { it.ended && it.pendingClips == 0 }.keys.toList()
        done.forEach {
            turns.remove(it)
            if (it == OPENING_TURN) openingPending = false
            sendText(ClientFrames.playbackFinished(it))
        }
        // The detector's own PlaybackFinished event is not needed: the frame above carries the turn number.
        if (turns.isEmpty()) {
            speaking.value = false
            if (!openingPending) detector.onTeacherPlaybackFinished()
        }
    }

    private fun onEnd(reason: CallEndedBy) {
        endedBy = reason
        microphone.stop()
        socket?.close()
        val letSpeechFinish = reason == CallEndedBy.Teacher || reason == CallEndedBy.TimeLimit
        if (!letSpeechFinish || (playing == null && queue.isEmpty())) {
            finishEnded(reason)
            return
        }
        // No more sentences will come, whether or not the turn_end arrived.
        turns.values.forEach { it.ended = true }
        jobs +=
            scope.launch {
                speaking.first { !it }
                if (!closed) finishEnded(reason)
            }
    }

    private fun finishEnded(reason: CallEndedBy) {
        eventChannel.trySend(CallEvent.Ended(reason))
        shutDown()
    }

    private fun onUtterance(event: UtteranceEvent) {
        if (closed || deaf || endedBy != null) return
        when (event) {
            UtteranceEvent.SpeechStarted -> learner.value = true
            UtteranceEvent.UtteranceDiscarded -> learner.value = false
            is UtteranceEvent.UtteranceEnded -> {
                learner.value = false
                socket?.sendBinary(event.pcm)
            }
            UtteranceEvent.PlaybackFinished -> Unit
        }
    }

    private fun shutDown() {
        if (closed) return
        closed = true
        opened.completeExceptionally(CallConnectException("Closed while connecting"))
        microphone.stop()
        player.stop()
        player.release()
        socket?.close()
        queue.clear()
        turns.clear()
        playing = null
        speaking.value = false
        learner.value = false
        signals.close()
        jobs.forEach { it.cancel() }
    }
}

/** `GET /api/v1/calls/{call_id}/ws` on the configured backend; null for an unusable address. */
internal fun callSocketUrl(
    baseUrl: String,
    callId: String,
): HttpUrl? =
    baseUrl
        .trimEnd('/')
        .toHttpUrlOrNull()
        ?.newBuilder()
        ?.addPathSegments("api/v1/calls")
        ?.addPathSegment(callId)
        ?.addPathSegment("ws")
        ?.build()
