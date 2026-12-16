package com.teachme.feature.lesson

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.CallEnd
import com.teachme.core.model.CallStart
import com.teachme.core.model.CallsApi
import com.teachme.core.model.UnreachableReason
import com.teachme.feature.lesson.call.CallBlockInfo
import com.teachme.feature.lesson.call.CallLessonHost
import com.teachme.feature.lesson.call.CallPhase
import com.teachme.feature.lesson.call.CallSession
import com.teachme.feature.lesson.call.CallSessionState
import com.teachme.feature.lesson.call.CallVoiceFactory
import com.teachme.sdui.logic.Outcome
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** A `CallsApi` that is not there (tests, previews): every request fails as if the server were unreachable. */
internal object NoCallsApi : CallsApi {
    override suspend fun startCall(lessonId: String): ApiResult<CallStart> =
        ApiResult.Failure(ApiFailure.Network(UnreachableReason.ConnectionRefused))

    override suspend fun endCall(
        callId: String,
        conversationId: String?,
    ): ApiResult<CallEnd> = ApiResult.Failure(ApiFailure.Network(UnreachableReason.ConnectionRefused))
}

/** Where the open lesson has to scroll for the call: the lesson screen collects these (one-shot). */
internal data class CallScrollRequest(
    val blockId: String,
)

/**
 * The voice call of the open lesson: holds the [CallSession] and is its [CallLessonHost] (`show_block`, `start_exercise`).
 * The session runs on its own scope: it must outlive the screen, because the end request is sent after the learner leaves.
 */
@OptIn(ExperimentalCoroutinesApi::class)
internal class LessonCallController(
    private val host: LessonStateHost,
    private val api: CallsApi,
    private val voice: CallVoiceFactory?,
    // The session's own work is light (suspending requests and timers): Main keeps tool calls and state in one order.
    private val sessionScope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main),
) : CallLessonHost {
    private val session = MutableStateFlow<CallSession?>(null)
    private var startJob: Job? = null
    private val scrollChannel = Channel<CallScrollRequest>(Channel.BUFFERED)

    /** The state of the current call; `Idle` while there is none. */
    val state: StateFlow<CallSessionState> =
        session
            .flatMapLatest { it?.state ?: flowOf(CallSessionState()) }
            .stateIn(host.scope, SharingStarted.Eagerly, CallSessionState())

    /** Scroll commands for the screen, in order. */
    val scrollRequests: Flow<CallScrollRequest> = scrollChannel.receiveAsFlow()

    /** Starts a call unless one is running. A sample lesson has no backend: no call. No-op without a voice binding. */
    fun startCall() {
        val factory = voice ?: return
        val ready = host.state.value as? LessonUiState.Ready ?: return
        if (ready.lesson == null) return
        val current = session.value
        if (current != null && current.state.value.phase !in FinishedPhases) return
        val next = CallSession(api, factory.create(), sessionScope)
        next.attachHost(this)
        session.value = next
        startJob = sessionScope.launch { next.start(host.key) }
    }

    fun endCall() {
        session.value?.end()
    }

    /** The screen is gone: hang up, and close the scope once the end request is done (or given up). */
    fun release() {
        val current = session.value
        if (current == null) {
            sessionScope.cancel()
            return
        }
        current.end()
        sessionScope.launch {
            withTimeoutOrNull(RELEASE_TIMEOUT_MS) {
                startJob?.join()
                current.awaitEnd()
            }
            sessionScope.cancel()
        }
    }

    override val lessonCompleted: Boolean
        get() = (host.state.value as? LessonUiState.Ready)?.readOnly ?: false

    override fun block(blockId: String): CallBlockInfo? {
        val ready = host.state.value as? LessonUiState.Ready ?: return null
        return callBlockInfo(ready, blockId)
    }

    override fun bringIntoView(blockId: String) {
        val ready = host.state.value as? LessonUiState.Ready ?: return
        val section = sectionIndexOf(ready, blockId) ?: return
        if (section >= ready.saved.revealedCount) {
            // The block lives in a step not shown yet: reveal up to it, as "Continua" would (lesson.md section 4).
            host.mutate {
                it.copy(
                    saved = it.saved.copy(revealedCount = section + 1),
                    justRevealed = section,
                )
            }
        }
        scrollChannel.trySend(CallScrollRequest(blockId))
    }

    private companion object {
        val FinishedPhases = setOf(CallPhase.Ended, CallPhase.Error)
        const val RELEASE_TIMEOUT_MS = 120_000L
    }
}

/** Index of the section of block [blockId] (revealed or not), or null when the lesson has no such block. */
internal fun sectionIndexOf(
    ready: LessonUiState.Ready,
    blockId: String,
): Int? =
    ready.sections.sections
        .firstOrNull { s -> s.items.any { it.id == blockId } }
        ?.index

/** What the call knows about a block: its type, and the outcome of the learner's last check on it. */
internal fun callBlockInfo(
    ready: LessonUiState.Ready,
    blockId: String,
): CallBlockInfo? {
    if (blockId.isEmpty()) return null
    val block =
        ready.sections.sections.firstNotNullOfOrNull { s -> s.items.firstOrNull { it.id == blockId } } ?: return null
    val outcome =
        when (ready.exercise(blockId).outcome) {
            Outcome.Correct -> AttemptOutcome.Correct
            Outcome.Partial -> AttemptOutcome.Partial
            Outcome.Incorrect -> AttemptOutcome.Incorrect
            null -> null
        }
    return CallBlockInfo(block.type, outcome)
}
