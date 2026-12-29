package com.teachme.core.model

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import kotlin.time.Duration.Companion.milliseconds

/** Caret or selection of the field, in characters (start can be greater than end: the order is not meaningful). */
data class DictationSelection(
    val start: Int,
    val end: Int,
)

/** Why dictation ended without text (dictation.md section 7). Never the learner's fault: the UI says so calmly. */
enum class DictationErrorKind {
    /** Silence, a recording shorter than 1 s, or an empty transcript. */
    NothingRecognised,
    Network,
    Timeout,

    /** The server answered `stt_unavailable` (or 5xx) but still reports dictation as available. */
    EngineUnavailable,
    Other,

    /** The server now reports dictation as unavailable: the microphone goes away. */
    NoLongerAvailable,

    /** The microphone is used by another app, or the recorder could not start. */
    MicBusy,

    /** The learner left the screen while recording: the audio was discarded. */
    LeftScreen,
}

/**
 * What the dictation UI draws. Every state names the field it belongs to ([fieldId]): other fields only need
 * [DictationController.isBusy] to disable their microphone.
 */
sealed interface DictationState {
    data object Idle : DictationState

    /** The system permission dialog (or the explanations before it) is on screen. */
    data class RequestingPermission(
        val fieldId: String,
    ) : DictationState

    /**
     * [level] is 0..1 for the meter; [silent] is true after 6 s of silence (hint "I hear nothing"); [remainingSeconds] is
     * non-null from 1:45 on ("Restano 15 s").
     */
    data class Recording(
        val fieldId: String,
        val elapsedMs: Long,
        val level: Float,
        val silent: Boolean,
        val remainingSeconds: Int?,
    ) : DictationState

    /** [slow] after 8 s ("Ci sta mettendo piu del solito"). */
    data class Transcribing(
        val fieldId: String,
        val slow: Boolean,
        /** The recording ended by itself at the 2-minute limit (a double haptic tick, dictation.md section 3). */
        val reachedLimit: Boolean = false,
    ) : DictationState

    /**
     * The text to put in the field, to insert at [selection] (the one captured when the recording stopped). The field
     * inserts it and calls [DictationController.acknowledgeInserted]. [reachedLimit] asks for the info line about the
     * 2-minute limit.
     */
    data class Inserted(
        val fieldId: String,
        val text: String,
        val selection: DictationSelection,
        val reachedLimit: Boolean,
    ) : DictationState

    /**
     * Shown as a notice under the field; the microphone is enabled again. With [canRetry] the audio is kept in memory:
     * [DictationController.retry] uploads it again, [DictationController.dismissError] drops it.
     */
    data class Error(
        val fieldId: String?,
        val kind: DictationErrorKind,
        val canRetry: Boolean,
    ) : DictationState
}

/**
 * The one dictation of the app: owns the recorder, the state machine and the audio kept for a retry (dictation.md
 * section 12). Fields stay stateless: they call [start] / [stop] / [cancel] and apply [DictationState.Inserted].
 *
 * idle -> recording -> transcribing -> inserted (or error, with the audio kept) -> idle.
 *
 * Must be created once per app and live longer than any screen (the recorder survives rotations). [scope] runs on the
 * main thread; [nowMs] is a monotonic clock in milliseconds.
 */
class DictationController(
    private val recorder: AudioRecorder,
    private val repository: SttRepository,
    private val preferences: DictationPreferences,
    private val readAloud: ReadAloudStopper,
    private val scope: CoroutineScope,
    private val nowMs: () -> Long,
    /** True while a voice call runs: dictation is disabled until it ends. */
    val callActive: StateFlow<Boolean> = MutableStateFlow(false),
) {
    private val mutableState = MutableStateFlow<DictationState>(DictationState.Idle)
    val state: StateFlow<DictationState> = mutableState.asStateFlow()

    /** True while the microphone must be shown: the server offers dictation and the user did not turn it off. */
    val micAvailable: StateFlow<Boolean> =
        combine(repository.capability, preferences.enabled) { capability, enabled ->
            capability?.available == true && enabled
        }.stateIn(scope, SharingStarted.Eagerly, false)

    /** The engine that will transcribe now (the valid choice, else the server default); null while unknown. */
    val effectiveEngine: StateFlow<SttEngine?> =
        combine(repository.capability, preferences.engine) { capability, choice ->
            capability?.effectiveEngine(choice)
        }.stateIn(scope, SharingStarted.Eagerly, null)

    /** True while one field records or transcribes: every other microphone is disabled. */
    val isBusy: Boolean get() = mutableState.value.isBusy

    private var tickJob: Job? = null
    private var transcribeJob: Job? = null
    private var recordingId = 0
    private var activeField: String? = null
    private var selectionProvider: () -> DictationSelection = { DictationSelection(0, 0) }
    private var retained: Retained? = null

    private class Retained(
        val fieldId: String,
        val audio: RecordedAudio,
        val selection: DictationSelection,
        val reachedLimit: Boolean,
    )

    init {
        // Turning dictation off stops a recording in progress and discards it (dictation.md section 11).
        scope.launch {
            preferences.enabled.collect { enabled -> if (!enabled) cancel() }
        }
        // A call takes the microphone: a recording in progress ends and is transcribed, so nothing said is lost.
        scope.launch {
            callActive.collect { active ->
                if (!active) return@collect
                stop()
                permissionDenied()
            }
        }
    }

    /** Asks the server again whether dictation is on (login, app start, Settings). Failures keep the last value. */
    suspend fun refreshCapability() {
        repository.refreshCapability()
    }

    /** The UI is about to show the permission dialogs for [fieldId]; the microphone looks pressed. */
    fun beginPermissionRequest(fieldId: String) {
        if (mutableState.value.isBusy) return
        mutableState.value = DictationState.RequestingPermission(fieldId)
    }

    /** The permission was refused (or the dialog dismissed): back to idle. */
    fun permissionDenied() {
        if (mutableState.value is DictationState.RequestingPermission) mutableState.value = DictationState.Idle
    }

    /**
     * Starts recording for [fieldId] (permission already granted). [selection] is read when the recording stops, to
     * capture the insertion point. Ignored while another dictation runs, or when dictation is off.
     */
    fun start(
        fieldId: String,
        selection: () -> DictationSelection,
    ) {
        val current = mutableState.value
        if (current is DictationState.Recording || current is DictationState.Transcribing) return
        if (!micAvailable.value || callActive.value) {
            mutableState.value = DictationState.Idle
            return
        }
        retained = null // a new recording discards the pending audio
        readAloud.stopReadAloud()
        val id = ++recordingId
        try {
            recorder.start(DictationMaxSeconds * MILLIS) { reason ->
                scope.launch {
                    if (id == recordingId &&
                        mutableState.value is DictationState.Recording
                    ) {
                        finish(reason == RecorderInterruption.LimitReached)
                    }
                }
            }
        } catch (e: RecorderStartException) {
            mutableState.value = DictationState.Error(fieldId, DictationErrorKind.MicBusy, canRetry = false)
            return
        }
        activeField = fieldId
        selectionProvider = selection
        val startedAt = nowMs()
        mutableState.value = recordingState(fieldId, 0L, 0f, silent = false)
        tickJob =
            scope.launch {
                var quietSince: Long? = null
                while (true) {
                    delay(TICK_MS.milliseconds)
                    val elapsed = nowMs() - startedAt
                    val level = recorder.level.value
                    if (level < NOISE_FLOOR) {
                        if (quietSince == null) quietSince = elapsed
                    } else {
                        quietSince = null
                    }
                    val silent = quietSince != null && elapsed - quietSince >= DictationSilenceHint.inWholeMilliseconds
                    if (elapsed >= DictationMaxSeconds * MILLIS) {
                        finish(reachedLimit = true)
                        return@launch
                    }
                    mutableState.value = recordingState(fieldId, elapsed, level, silent)
                }
            }
    }

    /**
     * The field of [fieldId] was composed again (rotation) while it records: the insertion point is read from the new
     * field, not from the one that was destroyed.
     */
    fun rebind(
        fieldId: String,
        selection: () -> DictationSelection,
    ) {
        if (activeField == fieldId && mutableState.value is DictationState.Recording) selectionProvider = selection
    }

    /**
     * The field of [fieldId] left the composition for good (for example scrolled out of a list). A recording of it is
     * dropped; a transcription keeps going and its result stays as a pending [DictationState.Inserted] (it blocks
     * nothing) that the field applies when it is composed again. [start] or [onLeftScreen] discard it.
     */
    fun fieldLeft(fieldId: String) {
        val s = mutableState.value
        if (s is DictationState.Recording && s.fieldId == fieldId) cancel()
    }

    /** Tap on the stop button: the recording goes to transcription. */
    fun stop() {
        if (mutableState.value is DictationState.Recording) finish(reachedLimit = false)
    }

    /** "Annulla": drops the recording or aborts the upload; nothing is inserted. */
    fun cancel() {
        when (mutableState.value) {
            is DictationState.Recording -> {
                recordingId++
                tickJob?.cancel()
                recorder.cancel()
            }
            is DictationState.Transcribing -> transcribeJob?.cancel()
            else -> Unit
        }
        retained = null
        mutableState.value = DictationState.Idle
    }

    /**
     * The learner left the screen (stop, navigation, dialog closed, Back): a recording is dropped at once and a notice
     * is left for when the screen is still alive; a transcription is aborted. The app never records in the background.
     */
    fun onLeftScreen() {
        when (val s = mutableState.value) {
            is DictationState.Recording -> {
                cancel()
                mutableState.value = DictationState.Error(s.fieldId, DictationErrorKind.LeftScreen, canRetry = false)
            }
            is DictationState.Transcribing, is DictationState.Inserted -> cancel()
            else -> Unit
        }
    }

    /** "Riprova": uploads the same audio again with the insertion point captured when it stopped. */
    fun retry() {
        val kept = retained ?: return
        if (mutableState.value !is DictationState.Error) return
        transcribe(kept)
    }

    /** "Scarta", or the next edit of the field: drops the notice and the kept audio. */
    fun dismissError() {
        if (mutableState.value is DictationState.Error) {
            retained = null
            mutableState.value = DictationState.Idle
        }
    }

    /** The field has applied [DictationState.Inserted]. */
    fun acknowledgeInserted() {
        if (mutableState.value is DictationState.Inserted) mutableState.value = DictationState.Idle
    }

    private fun recordingState(
        fieldId: String,
        elapsedMs: Long,
        level: Float,
        silent: Boolean,
    ): DictationState.Recording {
        val elapsedSeconds = (elapsedMs / MILLIS).toInt()
        val remaining =
            if (elapsedSeconds >=
                DictationWarnFromSeconds
            ) {
                (DictationMaxSeconds - elapsedSeconds).coerceAtLeast(0)
            } else {
                null
            }
        return DictationState.Recording(fieldId, elapsedMs, level, silent, remaining)
    }

    private fun finish(reachedLimit: Boolean) {
        val fieldId = activeField ?: return
        if (mutableState.value !is DictationState.Recording) return
        recordingId++
        tickJob?.cancel()
        val selection = selectionProvider()
        val audio = recorder.stop()
        if (audio == null || audio.durationMs < DictationMinSeconds * MILLIS) {
            mutableState.value = DictationState.Error(fieldId, DictationErrorKind.NothingRecognised, canRetry = false)
            return
        }
        transcribe(Retained(fieldId, audio, selection, reachedLimit))
    }

    private fun transcribe(kept: Retained) {
        retained = kept
        mutableState.value = DictationState.Transcribing(kept.fieldId, slow = false, reachedLimit = kept.reachedLimit)
        transcribeJob =
            scope.launch {
                val slow =
                    launch {
                        delay(DictationSlowAfter)
                        mutableState.value =
                            DictationState.Transcribing(kept.fieldId, slow = true, reachedLimit = kept.reachedLimit)
                    }
                val outcome = upload(kept)
                slow.cancel()
                // cancel() may have run while the request was in flight: it already reset the state.
                if (mutableState.value is DictationState.Transcribing) {
                    mutableState.value = outcome
                }
            }
    }

    private suspend fun upload(kept: Retained): DictationState {
        val language = preferences.language.first().code
        // Only an explicit choice is sent. When the capability is known it must still be offered; when unknown the
        // stored id is sent anyway (the server answers invalid_engine if it is stale).
        val choice = preferences.engine.first()
        val capability = repository.capability.value
        val engine = if (capability == null) choice else capability.validChoice(choice)
        val result =
            try {
                withTimeout(DictationTimeout) { repository.transcribe(kept.audio.wav, language, engine) }
            } catch (_: TimeoutCancellationException) {
                return failure(kept, DictationErrorKind.Timeout)
            } catch (e: CancellationException) {
                throw e
            }
        return when (result) {
            is ApiResult.Success -> {
                val text = result.value.text.trim()
                retained = null
                if (text.isEmpty()) {
                    DictationState.Error(kept.fieldId, DictationErrorKind.NothingRecognised, canRetry = false)
                } else {
                    DictationState.Inserted(kept.fieldId, text, kept.selection, kept.reachedLimit)
                }
            }
            is ApiResult.Failure ->
                if (result.failure is ApiFailure.Unauthorized) {
                    // The session ended: the global handler reacts, the screen stays silent.
                    retained = null
                    DictationState.Idle
                } else if (result.failure.sttError == SttError.InvalidEngine) {
                    // The stored choice is stale: read the engines again so that a retry uses a valid one.
                    repository.refreshCapability()
                    DictationState.Error(kept.fieldId, DictationErrorKind.Other, canRetry = true)
                } else if (result.failure.sttError.let {
                        it == SttError.InvalidAudio || it == SttError.InvalidLanguage || it == SttError.PayloadTooLarge
                    }
                ) {
                    // The same audio or language would be refused again: nothing to retry.
                    retained = null
                    DictationState.Error(kept.fieldId, DictationErrorKind.Other, canRetry = false)
                } else {
                    failure(kept, kindOf(result.failure))
                }
        }
    }

    private suspend fun failure(
        kept: Retained,
        kind: DictationErrorKind,
    ): DictationState {
        if (kind == DictationErrorKind.EngineUnavailable) {
            // The app re-reads the capability after any engine error: the server may have switched dictation off.
            repository.refreshCapability()
            if (repository.capability.value?.available == false) {
                retained = null
                return DictationState.Error(kept.fieldId, DictationErrorKind.NoLongerAvailable, canRetry = false)
            }
        }
        return DictationState.Error(kept.fieldId, kind, canRetry = true)
    }

    private fun kindOf(failure: ApiFailure): DictationErrorKind =
        when (failure) {
            is ApiFailure.Network ->
                if (failure.reason ==
                    UnreachableReason.Timeout
                ) {
                    DictationErrorKind.Timeout
                } else {
                    DictationErrorKind.Network
                }
            ApiFailure.Unavailable -> DictationErrorKind.EngineUnavailable
            is ApiFailure.Unexpected ->
                when {
                    failure.sttError == SttError.Unavailable -> DictationErrorKind.EngineUnavailable
                    (failure.httpStatus ?: 0) >= HTTP_SERVER_ERROR -> DictationErrorKind.EngineUnavailable
                    else -> DictationErrorKind.Other
                }
            else -> DictationErrorKind.Other
        }

    private companion object {
        const val MILLIS = 1000L
        const val TICK_MS = 100L
        const val NOISE_FLOOR = 0.02f
        const val HTTP_SERVER_ERROR = 500
    }
}

/** Recording and transcribing: the states in which every other microphone is disabled. */
val DictationState.isBusy: Boolean
    get() =
        this is DictationState.Recording ||
            this is DictationState.Transcribing ||
            this is DictationState.RequestingPermission
