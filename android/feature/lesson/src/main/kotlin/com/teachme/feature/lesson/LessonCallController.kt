package com.teachme.feature.lesson

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.CallAvailability
import com.teachme.core.model.CallEnd
import com.teachme.core.model.CallProviders
import com.teachme.core.model.CallStart
import com.teachme.core.model.CallsApi
import com.teachme.core.model.ReadAloudCoordinator
import com.teachme.core.model.UnreachableReason
import com.teachme.feature.lesson.call.CallBlockInfo
import com.teachme.feature.lesson.call.CallLessonHost
import com.teachme.feature.lesson.call.CallPhase
import com.teachme.feature.lesson.call.CallPresence
import com.teachme.feature.lesson.call.CallProvidersSource
import com.teachme.feature.lesson.call.CallSession
import com.teachme.feature.lesson.call.CallSessionState
import com.teachme.feature.lesson.call.CallVoiceFactory
import com.teachme.feature.lesson.call.NoCallPresence
import com.teachme.feature.lesson.call.NoCallProviders
import com.teachme.feature.lesson.call.canTakeNewAttempt
import com.teachme.feature.lesson.call.finalOutcome
import com.teachme.feature.lesson.call.formatExerciseResult
import com.teachme.feature.lesson.call.pausedResult
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.LessonProgress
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
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** A `CallsApi` that is not there (tests, previews): every request fails as if the server were unreachable. */
internal object NoCallsApi : CallsApi {
    override suspend fun availability(): ApiResult<CallAvailability> = ApiResult.Success(CallAvailability.Unavailable)

    override suspend fun startCall(lessonId: String): ApiResult<CallStart> =
        ApiResult.Failure(ApiFailure.Network(UnreachableReason.ConnectionRefused))

    override suspend fun endCall(callId: String): ApiResult<CallEnd> =
        ApiResult.Failure(ApiFailure.Network(UnreachableReason.ConnectionRefused))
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
    /** The foreground service and its ongoing notification while the call is on (`lesson-call.md` section 14). */
    private val presence: CallPresence = NoCallPresence,
    // The session's own work is light (suspending requests and timers): Main keeps tool calls and state in one order.
    private val sessionScope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main),
    private val providersSource: CallProvidersSource = NoCallProviders,
    /** Holds the audio while a call runs: read-aloud stops and dictation is disabled. */
    private val readAloud: ReadAloudCoordinator = ReadAloudCoordinator(),
) : CallLessonHost {
    private val session = MutableStateFlow<CallSession?>(null)
    private var startJob: Job? = null

    /** The latest session, kept after the bar is dismissed: [release] still has to wait for its end request. */
    private var latest: CallSession? = null
    private val _availability = MutableStateFlow(CallAvailability.Unavailable)

    /**
     * Whether the call is offered (`calls.md` section 7.1), loaded once when the lesson opens. Not available until the
     * answer arrives, and when it fails or there is no voice binding.
     */
    val availability: StateFlow<CallAvailability> = _availability.asStateFlow()

    private val _providers = MutableStateFlow(CallProviders())

    /** Who receives the call's data, for the first-call dialog; loaded before the call is offered. */
    val providers: StateFlow<CallProviders> = _providers.asStateFlow()

    init {
        if (voice != null) {
            host.scope.launch {
                // A sample lesson has no backend: only a lesson from the server can have a call.
                host.state.first { it is LessonUiState.Ready && it.lesson != null }
                val result = api.availability()
                if (result is ApiResult.Success) {
                    if (result.value.available) _providers.value = providersSource.load()
                    _availability.value = result.value
                }
            }
        }
    }

    /** The exercise the call is paused on, and how it stood when the pause began (`calls.md` section 6.1). */
    private class PauseWatch(
        val blockId: String,
        val type: String,
        val baseline: ExerciseState,
    ) {
        /** A flashcard's rating was seen open ("Cambia") during this pause. */
        var ratingReopened = baseline.ratingOpen
    }

    @Volatile private var pauseWatch: PauseWatch? = null

    override fun onPauseStarted(blockId: String) {
        val ready = host.state.value as? LessonUiState.Ready ?: return
        val type = callBlockInfo(ready, blockId)?.type ?: return
        // Replaces any watch left from an earlier pause; it is read only while the call is paused on this block.
        pauseWatch = PauseWatch(blockId, type, ready.exercise(blockId))
    }

    init {
        // Watching the lesson state (rather than a callback from the attempt code) covers every way an attempt lands:
        // local correction, the Grader's answer, a reconciled turn.
        host.scope.launch {
            combine(session.flatMapLatest { it?.state ?: flowOf(CallSessionState()) }, host.state) { call, lesson ->
                call to lesson
            }.collect { (call, lesson) -> watchPause(call, lesson) }
        }
    }

    private fun watchPause(
        call: CallSessionState,
        lesson: LessonUiState,
    ) {
        val ready = lesson as? LessonUiState.Ready
        val blockId = call.focusedBlockId
        if (call.phase != CallPhase.Paused || blockId == null || ready == null) {
            return
        }
        val watch = pauseWatch
        // Normally set by [onPauseStarted]; captured here only when the pause began without it.
        if (watch == null || watch.blockId != blockId) {
            val type = callBlockInfo(ready, blockId)?.type ?: return
            pauseWatch = PauseWatch(blockId, type, ready.exercise(blockId))
            return
        }
        val exercise = ready.exercise(blockId)
        if (exercise.ratingOpen) watch.ratingReopened = true
        val result = pausedResult(watch.type, watch.baseline, exercise, watch.ratingReopened) ?: return
        pauseWatch = null
        val current = session.value ?: return
        sessionScope.launch { current.resumeFromPause(formatExerciseResult(blockId, result), result.outcome) }
    }

    private val scrollChannel = Channel<CallScrollRequest>(Channel.BUFFERED)

    /** The state of the current call; `Idle` while there is none. */
    val state: StateFlow<CallSessionState> =
        session
            .flatMapLatest { it?.state ?: flowOf(CallSessionState()) }
            .stateIn(host.scope, SharingStarted.Eagerly, CallSessionState())

    init {
        // The notification follows the phase, not the screen: it stays while the app is in the background.
        host.scope.launch {
            state.map { it.phase }.distinctUntilChanged().collect { phase ->
                val title = ((host.state.value as? LessonUiState.Ready)?.lesson)?.title
                // The controller is the owner, not this coroutine: [release] must match it.
                val owner = this@LessonCallController
                presence.onPhase(owner, phase, title) { endCall() }
            }
        }
    }

    /** True from the tap on a call until its audio is over: read-aloud and dictation are refused. */
    val holdsAudio: StateFlow<Boolean> get() = readAloud.callActive

    /** Scroll commands for the screen, in order. */
    val scrollRequests: Flow<CallScrollRequest> = scrollChannel.receiveAsFlow()

    /** Starts a call unless one is running. A sample lesson has no backend: no call. No-op without a voice binding. */
    fun startCall() {
        val factory = voice ?: return
        val ready = host.state.value as? LessonUiState.Ready ?: return
        if (ready.lesson == null) return
        val current = session.value
        if (current != null && current.state.value.phase !in FinishedPhases) return
        // «Richiama» while the previous teacher is still saying goodbye: the two must not overlap.
        latest?.hangUp()
        val next = CallSession(api, factory.create(), sessionScope)
        next.attachHost(this)
        latest = next
        session.value = next
        // Before the session starts: the read-aloud is silent before the call connects.
        readAloud.holdForCall(this)
        // Given back when the conversation has closed, not at Ended: the goodbye may still be playing.
        host.scope.launch {
            next.audioClosed.first { it }
            // «Richiama» meanwhile: the newer call keeps the hold.
            if (latest === next) readAloud.releaseFromCall(this@LessonCallController)
        }
        startJob = sessionScope.launch { next.start(host.key) }
    }

    fun endCall() {
        session.value?.end()
    }

    /** The learner's mic switch. No-op without a call. */
    fun setMicMuted(muted: Boolean) {
        session.value?.setMicMuted(muted)
    }

    /** Output level of the teacher's audio, 0..1; 0 without a call. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val teacherLevel: StateFlow<Float> =
        session
            .flatMapLatest { it?.teacherLevel ?: flowOf(0f) }
            .stateIn(host.scope, SharingStarted.Eagerly, 0f)

    /** Voice activity of the learner, 0..1; 0 without a call. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val learnerLevel: StateFlow<Float> =
        session
            .flatMapLatest { it?.learnerLevel ?: flowOf(0f) }
            .stateIn(host.scope, SharingStarted.Eagerly, 0f)

    /**
     * «Chiudi» on the Ended/Error strip: the bar goes back to Idle. Only a finished call can be dismissed. The session
     * stays referenced so [release] still waits for its end request. «Riprova» and «Richiama» are [startCall].
     */
    fun dismiss() {
        val current = session.value ?: return
        if (current.state.value.phase in FinishedPhases) session.value = null
    }

    /** The screen is gone: hang up, and close the scope once the end request is done (or given up). */
    fun release() {
        presence.release(this)
        readAloud.releaseFromCall(this)
        val current = latest
        if (current == null) {
            sessionScope.cancel()
            return
        }
        current.end()
        current.hangUp()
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

/** What the call knows about a block: its type, the final result on it and whether it takes a new attempt. */
internal fun callBlockInfo(
    ready: LessonUiState.Ready,
    blockId: String,
): CallBlockInfo? {
    if (blockId.isEmpty()) return null
    val section = ready.sections.sections.firstOrNull { s -> s.items.any { it.id == blockId } } ?: return null
    val block = section.items.first { it.id == blockId }
    val state = ready.exercise(blockId)
    val locked = LessonProgress.isLocked(section.index, ready.saved.revealedCount)
    return CallBlockInfo(block.type, finalOutcome(block.type, state), canTakeNewAttempt(block, state, locked))
}
