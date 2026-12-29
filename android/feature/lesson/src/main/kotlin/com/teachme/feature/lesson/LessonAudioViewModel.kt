package com.teachme.feature.lesson

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AudioManifest
import com.teachme.core.model.AudioPreferences
import com.teachme.core.model.AudioRepository
import com.teachme.core.model.AudioStatus
import com.teachme.core.model.BlockAudio
import com.teachme.core.model.ClipPlayer
import com.teachme.core.model.ClipPlayerFactory
import com.teachme.core.model.PlaybackEnd
import com.teachme.core.model.PlaybackSpeed
import com.teachme.core.model.ReadAloudCoordinator
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import javax.inject.Inject

/** Intervals of the manifest refresh and the give-up of a requested block (audio.md sections 3 and 6). Tests shorten them. */
open class AudioTimings
    @Inject
    constructor() {
        open val manifestPollMs: Long = MANIFEST_POLL_MS

        /** Interval while a block the app requested is `pending` (audio.md section 6). */
        open val requestedPollMs: Long = REQUESTED_POLL_MS

        /** After this long without an answer the app gives up on a requested block (audio.md section 6). */
        open val requestGiveUpMs: Long = REQUEST_GIVE_UP_MS

        /** A wait between two blocks of the continuous reading is announced once only if it lasts longer than this. */
        open val waitAnnounceMs: Long = WAIT_ANNOUNCE_MS
    }

private const val MANIFEST_POLL_MS = 15_000L
private const val REQUESTED_POLL_MS = 2_000L
private const val REQUEST_GIVE_UP_MS = 60_000L
private const val WAIT_ANNOUNCE_MS = 1_500L
private const val AHEAD_WINDOW = 3
private const val FIXTURE_PREFIX = "fixture/"
private const val EVENT_BUFFER = 8
private const val MILLIS_PER_SECOND = 1_000L

/** The "Ascolta" control of one block (audio.md section 6). A block outside the manifest has none. */
sealed interface BlockListenState {
    /** A clip can be played (its own voice's, or another voice's as a fallback). [playing]: it is being read now. */
    data class Playable(
        val clipUrl: String,
        val playing: Boolean,
    ) : BlockListenState

    /** Active, drawn like a resting [Playable]: a tap asks the server for this block (`on_request`, or asked and cancelled). */
    data object Requestable : BlockListenState

    /** "In generazione": the app asked and waits; a tap cancels the wait. [announce]: TalkBack says it once (nothing else is playing). */
    data class Requesting(
        val announce: Boolean,
    ) : BlockListenState

    /** Disabled, "In preparazione". */
    data object Preparing : BlockListenState

    /** Disabled, "Audio non disponibile". */
    data object Unavailable : BlockListenState
}

/** Pure mapping of one manifest entry (audio.md section 6). */
fun BlockAudio.listenState(
    playing: Boolean = false,
    requested: Boolean = false,
    waiting: Boolean = false,
    announce: Boolean = true,
): BlockListenState {
    val playable = clip
    val unanswered = status == AudioStatus.Pending || status == AudioStatus.OnRequest
    return when {
        playable != null && playing -> BlockListenState.Playable(playable.url, true)
        waiting && unanswered -> BlockListenState.Requesting(announce)
        status == AudioStatus.OnRequest -> BlockListenState.Requestable
        // Asked, then cancelled: the clip of another voice waits for the answer, a tap asks again.
        requested && status == AudioStatus.Pending -> BlockListenState.Requestable
        playable != null -> BlockListenState.Playable(playable.url, playing)
        status == AudioStatus.Failed -> BlockListenState.Unavailable
        else -> BlockListenState.Preparing
    }
}

/** The continuous reading waits for a requested block (lesson-audio.md section 3). [first]: nothing was read yet; [announce]: the wait lasted over 1.5 s. */
data class ReadingWait(
    val first: Boolean,
    val announce: Boolean = false,
)

data class LessonAudioUiState(
    /** False when the feature is off or unknown: no listening control is shown. */
    val available: Boolean = false,
    val blocks: Map<String, BlockAudio> = emptyMap(),
    /** Id of the block being read, or null. */
    val playingBlockId: String? = null,
    /** True while "Ascolta la lezione" runs: the audio strip is shown. A single block reading leaves it false. */
    val continuous: Boolean = false,
    val speed: PlaybackSpeed = PlaybackSpeed.Default,
    /** Blocks the app asked the server for and has not seen `ready` or `failed` yet (nor given up on). */
    val requestedIds: Set<String> = emptySet(),
    /** The block the learner waits for: it plays when ready, unless the wait is cancelled. */
    val waitingBlockId: String? = null,
    /** Non-null while the continuous reading waits between two blocks: the strip shows "Preparo il prossimo…". */
    val readingWait: ReadingWait? = null,
) {
    /** "Ascolta la lezione" is active when a block is playable: `ready`, `on_request`, or any block with a clip (lesson-audio.md section 3). */
    val canListenToLesson: Boolean
        get() =
            available &&
                blocks.values.any {
                    it.status == AudioStatus.Ready ||
                        it.status == AudioStatus.OnRequest ||
                        it.clip != null
                }

    /** What to draw under [blockId], or null for no control at all. */
    fun listenState(blockId: String): BlockListenState? =
        if (!available) {
            null
        } else {
            blocks[blockId]?.listenState(
                playing = blockId == playingBlockId,
                requested = blockId in requestedIds,
                waiting = blockId == waitingBlockId,
                announce = playingBlockId == null && readingWait == null,
            )
        }
}

/** What the screen has to do for the continuous reading (the view model knows nothing of the list). */
sealed interface LessonAudioEvent {
    /** A block of the continuous reading starts: bring it into view if it is not fully visible. */
    data class Reading(
        val blockId: String,
    ) : LessonAudioEvent

    /** The reading stopped before a required exercise nobody answered: scroll to it and say why. */
    data class StoppedAtExercise(
        val blockId: String,
    ) : LessonAudioEvent

    /** The last revealed block was read: the page goes to "Continua" if it is not in view. */
    data object Finished : LessonAudioEvent

    /** A clip could not be played (single block or continuous reading): the screen shows a toast. */
    data object PlaybackFailed : LessonAudioEvent

    /** The block the learner waited for ended `failed` with no clip to play: toast "Audio non disponibile per questo blocco." */
    data object BlockUnavailable : LessonAudioEvent

    /** 60 s without an answer: toast "L'audio non è ancora pronto. Riprova tra poco." */
    data object NotReady : LessonAudioEvent

    /** The continuous reading gave up on a block and nothing is left to read: toast "Non sono riuscito a preparare l'audio. Riprova." */
    data object PreparationFailed : LessonAudioEvent
}

/**
 * Audio of the open lesson: the manifest (refreshed every 15 s while a block is pending), the single player and the
 * stop rules (leaving the lesson, another block, app in background). Lives as long as the lesson screen's back stack
 * entry; the player is created on the first play and released in [onCleared].
 */
@HiltViewModel
class LessonAudioViewModel
    @Inject
    constructor(
        handle: SavedStateHandle,
        private val audio: AudioRepository,
        private val playerFactory: ClipPlayerFactory,
        private val timings: AudioTimings,
        private val preferences: AudioPreferences,
        private val readAloud: ReadAloudCoordinator = ReadAloudCoordinator(),
    ) : ViewModel() {
        private val key: String = handle.get<String>("key").orEmpty()

        private val _state = MutableStateFlow(LessonAudioUiState())
        val state: StateFlow<LessonAudioUiState> = _state.asStateFlow()

        private val _events = MutableSharedFlow<LessonAudioEvent>(extraBufferCapacity = EVENT_BUFFER)
        val events: SharedFlow<LessonAudioEvent> = _events.asSharedFlow()

        private var player: ClipPlayer? = null
        private var polling: Job? = null
        private var started = false

        /** The 60 s give-up of every block the app requested. */
        private val giveUps = mutableMapOf<String, Job>()

        /** Token of the latest POST sent for each block: only its failure may undo the request. */
        private var requestSeq = 0
        private val latestRequest = mutableMapOf<String, Int>()

        /** Saves of the speed not finished yet: while any is in flight the stored flow may still hold older values. */
        private var speedSavesInFlight = 0
        private var chosenSpeed: PlaybackSpeed? = null

        /** The slots of the continuous reading, asked again at every step: answers and revealed sections change. */
        private var slotSource: (() -> List<ReadingSlot>)? = null
        private var playedAny = false

        /** Blocks the continuous reading gave up on (60 s, or the request failed): skipped, never asked again in this reading. */
        private val gaveUp = mutableSetOf<String>()
        private var skippedAfterGiveUp = false
        private var announceJob: Job? = null

        init {
            // A dictation starts: the app must not hear itself, and playback is never resumed (dictation.md section 9).
            viewModelScope.launch { readAloud.stopRequests.collect { stop() } }
            viewModelScope.launch {
                preferences.speed.collect { if (speedSavesInFlight == 0) applySpeed(it) }
            }
            onStarted()
        }

        /** The screen is visible (ON_START): polling runs, if it is not running yet. Sample lessons are not on the backend. */
        fun onStarted() {
            if (key.isEmpty() || key.startsWith(FIXTURE_PREFIX)) return
            started = true
            if (polling?.isActive == true) return
            startPolling()
        }

        /** The screen left the foreground (ON_STOP): no request in the background or while the lesson is in the back stack. */
        fun onStopped() {
            started = false
            polling?.cancel()
            polling = null
            // Nothing runs in the background: the give-ups stop and the requests are forgotten. The first poll after
            // onStarted shows the blocks as the server has them.
            giveUps.values.forEach { it.cancel() }
            giveUps.clear()
            latestRequest.clear()
            if (_state.value.readingWait != null) stop()
            _state.value =
                _state.value.copy(
                    requestedIds = emptySet(),
                    waitingBlockId = null,
                )
        }

        private fun startPolling() {
            polling =
                viewModelScope.launch {
                    // First the feature switch; a feature that is off stops everything.
                    while (true) {
                        val wait =
                            when (val voices = audio.getVoices()) {
                                is ApiResult.Success -> {
                                    if (!voices.value.available) return@launch
                                    break
                                }
                                is ApiResult.Failure -> retryDelay(voices.failure) ?: return@launch
                            }
                        delay(wait)
                    }
                    while (true) {
                        val wait = refreshManifest() ?: return@launch
                        delay(wait)
                    }
                }
        }

        /** Returns the time to wait before the next refresh, or null when polling is over. */
        private suspend fun refreshManifest(): Long? =
            when (val result = audio.getManifest(key)) {
                is ApiResult.Success -> {
                    apply(result.value)
                    settleRequests(result.value, askAgain = true)
                    pollInterval(result.value)
                }
                is ApiResult.Failure -> retryDelay(result.failure)
            }

        /** Every failure is tried again later except the ones a retry cannot fix; a 429 waits for `Retry-After`. */
        private fun retryDelay(failure: ApiFailure): Long? =
            when (failure) {
                ApiFailure.Unauthorized, ApiFailure.NotFound, ApiFailure.InvalidId -> null
                is ApiFailure.RateLimited ->
                    maxOf(timings.manifestPollMs, (failure.retryAfterSecs ?: 0) * MILLIS_PER_SECOND)
                else -> timings.manifestPollMs
            }

        /** 2 s while a requested block is `pending`, else 15 s while any is; `on_request` alone ends the polling. */
        private fun pollInterval(manifest: AudioManifest): Long? {
            val requested = _state.value.requestedIds
            return when {
                manifest.blocks.any {
                    it.blockId in requested && it.status == AudioStatus.Pending
                } -> timings.requestedPollMs
                manifest.hasPending -> timings.manifestPollMs
                else -> null
            }
        }

        /** After a request the polling may have ended or sleep for 15 s: start it again with the right interval. */
        private fun restartPolling(manifest: AudioManifest) {
            if (!started) return
            val first = pollInterval(manifest) ?: return
            polling?.cancel()
            polling =
                viewModelScope.launch {
                    delay(first)
                    while (true) {
                        val wait = refreshManifest() ?: return@launch
                        delay(wait)
                    }
                }
        }

        /**
         * Outcome of every requested block (audio.md section 6): `ready` plays when the learner still waits; `failed` plays
         * another voice's clip if there is one, else says so; a block back to `on_request` is asked again ([askAgain]).
         */
        private fun settleRequests(
            manifest: AudioManifest,
            askAgain: Boolean,
        ) {
            val byId = manifest.blocks.associateBy { it.blockId }
            for (id in _state.value.requestedIds.toList()) {
                val block = byId[id]
                val waited = _state.value.waitingBlockId == id
                val inReading = waited && _state.value.readingWait != null
                when (block?.status) {
                    null -> {
                        forgetRequest(id)
                        if (inReading) resumeReading(id)
                    }
                    AudioStatus.Ready, AudioStatus.Failed -> {
                        forgetRequest(id)
                        if (inReading) {
                            resumeReading(id)
                        } else if (waited) {
                            val clip = block.clip
                            if (clip != null) {
                                slotSource = null
                                play(id, clip.url, continuous = false)
                            } else {
                                _events.tryEmit(LessonAudioEvent.BlockUnavailable)
                            }
                        }
                    }
                    AudioStatus.OnRequest -> if (askAgain) sendRequest(listOf(id))
                    AudioStatus.Pending -> Unit
                }
            }
        }

        private fun forgetRequest(blockId: String) {
            giveUps.remove(blockId)?.cancel()
            val s = _state.value
            _state.value =
                s.copy(
                    requestedIds = s.requestedIds - blockId,
                    waitingBlockId = s.waitingBlockId.takeIf { it != blockId },
                )
        }

        private fun beginRequest(blockId: String) {
            // Silence while the block is generated: whatever plays stops at once.
            stop()
            registerRequests(listOf(blockId))
            _state.value = _state.value.copy(waitingBlockId = blockId)
            sendRequest(listOf(blockId))
        }

        /** Marks [ids] as asked and starts the 60 s give-up of each. */
        private fun registerRequests(ids: List<String>) {
            _state.value = _state.value.let { it.copy(requestedIds = it.requestedIds + ids) }
            for (blockId in ids) {
                giveUps.remove(blockId)?.cancel()
                giveUps[blockId] =
                    viewModelScope.launch {
                        delay(timings.requestGiveUpMs)
                        giveUps.remove(blockId)
                        giveUp(blockId)
                    }
            }
        }

        private fun giveUp(blockId: String) {
            val waited = _state.value.waitingBlockId == blockId
            val inReading = waited && _state.value.readingWait != null
            forgetRequest(blockId)
            if (slotSource != null) gaveUp += blockId
            when {
                // Continuous reading: no notice per block, it goes on with the next one.
                inReading -> resumeReading(blockId)
                waited -> _events.tryEmit(LessonAudioEvent.NotReady)
            }
        }

        private fun sendRequest(blockIds: List<String>) {
            val token = ++requestSeq
            blockIds.forEach { latestRequest[it] = token }
            viewModelScope.launch {
                when (val result = audio.requestAudio(key, blockIds)) {
                    is ApiResult.Success -> {
                        apply(result.value)
                        settleRequests(result.value, askAgain = false)
                        restartPolling(result.value)
                    }
                    is ApiResult.Failure -> {
                        // A newer request for a block (asked again after a cancel) owns its state: a stale failure is ignored.
                        val current = blockIds.filter { latestRequest[it] == token }
                        if (current.isEmpty()) return@launch
                        current.forEach { latestRequest.remove(it) }
                        val waitedId = _state.value.waitingBlockId?.takeIf { it in current }
                        val inReading = waitedId != null && _state.value.readingWait != null
                        current.forEach(::forgetRequest)
                        when {
                            // Only the block being waited for is given up: the others are asked again at the next step.
                            inReading -> {
                                gaveUp += waitedId.orEmpty()
                                resumeReading(waitedId.orEmpty())
                            }
                            waitedId != null -> _events.tryEmit(LessonAudioEvent.PlaybackFailed)
                        }
                    }
                }
            }
        }

        private fun apply(manifest: AudioManifest) {
            _state.value =
                _state.value.copy(
                    available = manifest.blocks.isNotEmpty(),
                    blocks = manifest.blocks.associateBy { it.blockId },
                )
        }

        /** The button of [blockId]: stops it when it is the one being read, otherwise starts it (stopping any other). */
        fun toggle(blockId: String) {
            val current = _state.value
            if (current.playingBlockId == blockId) {
                stop()
                return
            }
            // Nothing is read aloud during a voice call.
            if (readAloud.callActive.value) return
            when (val button = current.listenState(blockId)) {
                // A second tap cancels the wait on this device only: the clip never starts by itself later.
                is BlockListenState.Requesting ->
                    if (current.readingWait != null) stop() else _state.value = current.copy(waitingBlockId = null)
                BlockListenState.Requestable -> beginRequest(blockId)
                is BlockListenState.Playable -> {
                    slotSource = null
                    play(blockId, button.clipUrl, continuous = false)
                }
                else -> Unit
            }
        }

        private fun play(
            blockId: String,
            clipUrl: String,
            continuous: Boolean,
        ) {
            val exo = ensurePlayer()
            // Starting a block cancels any wait for another one.
            announceJob?.cancel()
            _state.value =
                _state.value.copy(
                    playingBlockId = blockId,
                    continuous = continuous,
                    waitingBlockId = null,
                    readingWait = null,
                )
            exo.play(clipUrl) { end ->
                // Only the end of the clip still being read counts.
                val s = _state.value
                when {
                    s.playingBlockId != blockId -> Unit
                    // A clip that fails ends the reading: with the backend unreachable every next one would fail too.
                    s.continuous && slotSource != null ->
                        if (end == PlaybackEnd.Completed) {
                            readAfter(blockId)
                        } else {
                            endReading(finished = false)
                            _events.tryEmit(LessonAudioEvent.PlaybackFailed)
                        }
                    else -> {
                        _state.value = s.copy(playingBlockId = null)
                        if (end == PlaybackEnd.Error) _events.tryEmit(LessonAudioEvent.PlaybackFailed)
                    }
                }
            }
        }

        private fun ensurePlayer(): ClipPlayer =
            player ?: playerFactory.create().also {
                player = it
                it.setSpeed(_state.value.speed.factor)
            }

        /**
         * "Ascolta la lezione": reads from block [startId] to the end of the revealed sections, in document order. [slots] is
         * called at every step. Blocks without a clip are skipped, exercises are never read, and the reading stops before the
         * first required exercise not answered yet. Replaces whatever is playing.
         */
        fun listenToLesson(
            startId: String,
            slots: () -> List<ReadingSlot>,
        ) {
            if (!_state.value.canListenToLesson || readAloud.callActive.value) return
            slotSource = slots
            playedAny = false
            gaveUp.clear()
            skippedAfterGiveUp = false
            val start = slots().indexOfFirst { it.blockId == startId }
            if (start < 0) endReading(finished = false) else readFrom(start)
        }

        private fun readAfter(blockId: String) {
            val slots = slotSource?.invoke().orEmpty()
            val at = slots.indexOfFirst { it.blockId == blockId }
            if (at < 0) endReading(finished = true) else readFrom(at + 1)
        }

        /** The block the reading waited for has an answer (or was given up): goes on from it. */
        private fun resumeReading(blockId: String) {
            if (slotSource == null) return
            announceJob?.cancel()
            _state.value = _state.value.copy(readingWait = null)
            val at = slotSource?.invoke().orEmpty().indexOfFirst { it.blockId == blockId }
            if (at < 0) endReading(finished = false) else readFrom(at)
        }

        private sealed interface Step {
            data class Play(
                val clipUrl: String,
            ) : Step

            data object Wait : Step

            data object Skip : Step
        }

        /** What the continuous reading does with the block [blockId] (audio.md section 6). */
        private fun stepFor(blockId: String): Step {
            val s = _state.value
            val block = s.blocks[blockId] ?: return Step.Skip
            val unanswered = block.status == AudioStatus.Pending || block.status == AudioStatus.OnRequest
            val clip = block.clip
            return when {
                blockId in gaveUp -> {
                    skippedAfterGiveUp = true
                    Step.Skip
                }
                // A requested block is waited for: another voice's clip is played only when it ends `failed`.
                blockId in s.requestedIds && unanswered -> Step.Wait
                clip == null -> Step.Skip
                block.status == AudioStatus.Ready ||
                    block.status == AudioStatus.Failed ||
                    block.status == AudioStatus.Pending ->
                    Step.Play(clip.url)
                else -> Step.Skip
            }
        }

        private fun readFrom(from: Int) {
            val slots = slotSource?.invoke().orEmpty()
            requestAhead(slots, from)
            for (index in from until slots.size) {
                when (val slot = slots[index]) {
                    is ReadingSlot.Gate -> {
                        endReading(finished = false)
                        _events.tryEmit(LessonAudioEvent.StoppedAtExercise(slot.blockId))
                        return
                    }
                    is ReadingSlot.Read ->
                        when (val step = stepFor(slot.blockId)) {
                            // A skipped block may have been the last one of the ask-ahead window: ask the ones after it.
                            Step.Skip -> requestAhead(slots, index + 1)
                            Step.Wait -> {
                                beginReadingWait(slot.blockId)
                                return
                            }
                            is Step.Play -> {
                                playedAny = true
                                skippedAfterGiveUp = false
                                _events.tryEmit(LessonAudioEvent.Reading(slot.blockId))
                                play(slot.blockId, step.clipUrl, continuous = true)
                                return
                            }
                        }
                }
            }
            endReading(finished = true)
        }

        /**
         * Asks for the block at [from] and the next 2 readable ones, within the slots and never past a gate: only the ones
         * `on_request` or `pending`, not asked yet, in one call of at most 3 (audio.md section 6). `failed` blocks are never asked.
         */
        private fun requestAhead(
            slots: List<ReadingSlot>,
            from: Int,
        ) {
            val s = _state.value
            val ids = mutableListOf<String>()
            var window = 0
            for (index in from until slots.size) {
                if (window >= AHEAD_WINDOW) break
                val slot = slots[index] as? ReadingSlot.Read ?: break
                val block = s.blocks[slot.blockId] ?: continue
                if (block.status == AudioStatus.Failed && block.clip == null) continue
                window++
                val askable = block.status == AudioStatus.OnRequest || block.status == AudioStatus.Pending
                if (askable && slot.blockId !in s.requestedIds && slot.blockId !in gaveUp) ids += slot.blockId
            }
            if (ids.isEmpty()) return
            registerRequests(ids)
            sendRequest(ids)
        }

        /** Between two blocks: the strip stays with "Preparo il prossimo…", the previous block keeps its mark. */
        private fun beginReadingWait(blockId: String) {
            player?.stop()
            val first = !playedAny
            _state.value =
                _state.value.copy(
                    // Nothing read yet: a block read on its own before leaves no mark.
                    playingBlockId = _state.value.playingBlockId.takeIf { !first },
                    continuous = true,
                    waitingBlockId = blockId,
                    readingWait = ReadingWait(first = first),
                )
            announceJob?.cancel()
            announceJob =
                viewModelScope.launch {
                    delay(timings.waitAnnounceMs)
                    val s = _state.value
                    s.readingWait?.let { _state.value = s.copy(readingWait = it.copy(announce = true)) }
                }
        }

        /** The continuous reading is over: [finished] when it reached the last revealed block after reading something. */
        private fun endReading(finished: Boolean) {
            val reachedEnd = finished && playedAny
            val gaveUpLast = finished && skippedAfterGiveUp
            reset()
            player?.stop()
            _state.value =
                _state.value.copy(playingBlockId = null, continuous = false, waitingBlockId = null, readingWait = null)
            when {
                gaveUpLast -> _events.tryEmit(LessonAudioEvent.PreparationFailed)
                reachedEnd -> _events.tryEmit(LessonAudioEvent.Finished)
            }
        }

        private fun reset() {
            slotSource = null
            playedAny = false
            skippedAfterGiveUp = false
            gaveUp.clear()
            announceJob?.cancel()
            announceJob = null
        }

        /** The speed chip: next step of 0,75 / 1 / 1,25 / 1,5 (then back), live on the clip in progress, kept on the device. */
        fun cycleSpeed() {
            val next = _state.value.speed.next()
            applySpeed(next)
            chosenSpeed = next
            speedSavesInFlight++
            viewModelScope.launch {
                try {
                    preferences.setSpeed(next)
                } finally {
                    speedSavesInFlight--
                    // The flow was ignored meanwhile: the last tap wins.
                    if (speedSavesInFlight == 0) chosenSpeed?.let(::applySpeed)
                }
            }
        }

        private fun applySpeed(speed: PlaybackSpeed) {
            _state.value = _state.value.copy(speed = speed)
            player?.setSpeed(speed.factor)
        }

        /** Stops reading: the app went to the background, or the lesson is closing, or the user asked. */
        fun stop() {
            reset()
            player?.stop()
            val s = _state.value
            if (s.playingBlockId != null || s.continuous || s.waitingBlockId != null) {
                _state.value =
                    s.copy(playingBlockId = null, continuous = false, waitingBlockId = null, readingWait = null)
            }
        }

        override fun onCleared() {
            player?.release()
            player = null
        }

        /** Test hook: [onCleared] is protected and a plain unit test has no ViewModelStore to clear. */
        internal fun clearForTest() {
            viewModelScope.coroutineContext[Job]?.cancel()
            onCleared()
        }
    }
