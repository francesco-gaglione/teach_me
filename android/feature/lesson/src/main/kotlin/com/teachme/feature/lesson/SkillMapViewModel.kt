package com.teachme.feature.lesson

import androidx.compose.runtime.Composable
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.ChatEvent
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LessonRepository
import com.teachme.core.model.LoadError
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.SkillsRepository
import com.teachme.core.model.TopicJob
import com.teachme.core.model.toLoadError
import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.seconds

private const val JOB_KIND_SKILL_DECOMPOSITION = "skill_decomposition"
private const val JOB_KIND_SKILL_BACKFILL = "skill_backfill"

/** skill-map.md section 11: "MapReloadWhileGeneratingNull". */
private val RELOAD_WHILE_NO_JOB = 3.seconds
private const val MAX_RELOADS_WITHOUT_JOB = 2

/** While a decomposition runs, the map is read again this often in case a `job_updated` was missed (bounded). */
private val SLOW_POLL = 12.seconds
private const val MAX_SLOW_POLLS = 50

data class SkillMapUiState(
    val map: SkillMap? = null,
    val loading: Boolean = true,
    /** The first load failed: the error screen. */
    val error: LoadError? = null,
    /** A refresh failed while [map] is on screen: a banner with "Riprova". */
    val refreshFailed: Boolean = false,
    /** The map is being prepared and no job showed up after the reloads of section 3.2: "Non riesco a preparare la mappa." */
    val gaveUp: Boolean = false,
    /** The decomposition job read through `job_id` while the map is generating. */
    val job: TopicJob? = null,
    val retryingJob: Boolean = false,
    /** Branches the learner opened or closed by hand (kept for the session); the rest follows [initialOpenBranches]. */
    val toggled: Map<String, Boolean> = emptyMap(),
    /** The confirmation of the proposal is in flight: the button is "Confermo…" and a second tap is ignored. */
    val confirming: Boolean = false,
    /** The last confirmation failed for a reason other than a changed proposal (skill-map.md section 3.3). */
    val confirmError: LoadError? = null,
) {
    /** Decomposition running or about to start: the screen of section 3.2, not a map. */
    val generating: Boolean
        get() = map?.status == SkillMapStatus.Generating || map?.status == SkillMapStatus.Unknown

    fun isOpen(
        branchKey: String,
        default: Set<String>,
    ): Boolean = toggled[branchKey] ?: (branchKey in default)
}

/** One-off notices of the proposal screen, shown as toasts by the host (skill-map.md section 3.3). */
sealed interface SkillMapEffect {
    /**
     * `200`. [stillOnMap] is whether the map was on screen when the answer arrived: only then the app takes the learner to
     * the Lessons tab by itself (socratic-flow.md 4); otherwise a toast offers it.
     */
    data class Confirmed(
        val stillOnMap: Boolean,
    ) : SkillMapEffect

    /** `409` on confirm: the list was read again and is still a proposal. */
    data object ProposalChanged : SkillMapEffect

    /** `409` on confirm: the list was read again and is already confirmed (another device). */
    data object AlreadyConfirmed : SkillMapEffect
}

/**
 * The skill map of one Topic (docs/design/screens/skill-map.md, contract skills.md section 3). The first read happens only
 * when the host says the Topic is ready: the `GET` has a side effect (it starts `skill_backfill`). Read again on opening
 * the tab, on return to the foreground, and when a decomposition job of the Topic changes.
 */
@HiltViewModel(assistedFactory = SkillMapViewModel.Factory::class)
class SkillMapViewModel
    @AssistedInject
    constructor(
        @Assisted private val topicId: String,
        private val skills: SkillsRepository,
        private val lessons: LessonRepository,
    ) : ViewModel() {
        @AssistedFactory
        interface Factory {
            fun create(topicId: String): SkillMapViewModel
        }

        private val _state = MutableStateFlow(SkillMapUiState())
        val state: StateFlow<SkillMapUiState> = _state.asStateFlow()

        private val effectChannel = Channel<SkillMapEffect>(Channel.BUFFERED)
        val effects: Flow<SkillMapEffect> = effectChannel.receiveAsFlow()

        private var loadJob: Job? = null
        private var reloadsWithoutJob = 0
        private var slowPolls = 0
        private var visible = false

        /**
         * Whether the map is on screen (Cosa sai, voice Mappa, Topic ready). Only then is the map read: the `GET` has a side
         * effect. Becoming visible reads it; going away stops any pending reload or poll.
         */
        fun setVisible(value: Boolean) {
            if (value == visible) return
            visible = value
            if (value) {
                slowPolls = 0
                refresh()
            } else {
                loadJob?.cancel()
            }
        }

        /** Reads the map. A failure keeps what is on screen. */
        fun refresh() {
            loadJob?.cancel()
            loadJob = viewModelScope.launch { load() }
        }

        fun retry() {
            reloadsWithoutJob = 0
            slowPolls = 0
            _state.update { it.copy(loading = it.map == null, error = null, refreshFailed = false, gaveUp = false) }
            refresh()
        }

        fun toggleBranch(
            key: String,
            open: Boolean,
        ) = _state.update { it.copy(toggled = it.toggled + (key to open)) }

        /**
         * Confirms the proposed decomposition of the version on screen. One request at a time. Success: the map comes back
         * confirmed. `409`: the map is read again and the learner is told what changed. Anything else: [SkillMapUiState.confirmError].
         */
        fun confirm() {
            val s = _state.value
            val map = s.map ?: return
            val version = map.version
            if (s.confirming || map.status != SkillMapStatus.Proposed || version == null) return
            _state.update { it.copy(confirming = true, confirmError = null) }
            viewModelScope.launch {
                when (val result = skills.confirm(topicId, version)) {
                    is ApiResult.Success -> {
                        loadJob?.cancel()
                        reloadsWithoutJob = 0
                        // Branches open by hand belong to the proposal; the confirmed map starts from its own defaults.
                        _state.update {
                            it.copy(
                                map = result.value,
                                confirming = false,
                                refreshFailed = false,
                                toggled = emptyMap(),
                            )
                        }
                        effectChannel.send(SkillMapEffect.Confirmed(stillOnMap = visible))
                    }
                    is ApiResult.Failure ->
                        if (result.failure == ApiFailure.Conflict) {
                            onProposalChanged()
                        } else {
                            _state.update { it.copy(confirming = false, confirmError = result.failure.toLoadError()) }
                        }
                }
            }
        }

        /** The silent reload of a `409` on confirm; the notice depends on what the reloaded map says. */
        private suspend fun onProposalChanged() {
            loadJob?.cancel()
            val reloaded = skills.getSkillMap(topicId)
            _state.update { it.copy(confirming = false, toggled = emptyMap()) }
            // A reload that failed keeps the proposal on screen with the refresh banner: no notice about a list not seen.
            val map = (reloaded as? ApiResult.Success)?.value
            // Following a regeneration can wait for minutes: it runs as the map's own load, not inside this call.
            loadJob = viewModelScope.launch { applyLoaded(reloaded) }
            when (map?.status) {
                null -> Unit
                SkillMapStatus.Confirmed -> effectChannel.send(SkillMapEffect.AlreadyConfirmed)
                else -> effectChannel.send(SkillMapEffect.ProposalChanged)
            }
        }

        /** "Riprova" of a failed decomposition job (`POST /topics/{id}/jobs/{job_id}/retry`). */
        fun retryJob() {
            val job = _state.value.job ?: return
            if (_state.value.retryingJob) return
            _state.update { it.copy(retryingJob = true) }
            viewModelScope.launch {
                when (val result = lessons.retryJob(topicId, job.id)) {
                    is ApiResult.Success -> _state.update { it.copy(retryingJob = false, job = result.value) }
                    is ApiResult.Failure -> _state.update { it.copy(retryingJob = false) }
                }
                reloadsWithoutJob = 0
                slowPolls = 0
                refresh()
            }
        }

        fun onEvent(event: ChatEvent) {
            if (event !is ChatEvent.JobUpdated) return
            val job = event.job
            if (job.topicId != topicId || job.kind !in SKILL_JOB_KINDS || !visible) return
            if (job.status == JobStatus.Succeeded || job.status == JobStatus.Failed) {
                reloadsWithoutJob = 0
                refresh()
            }
        }

        private suspend fun load() = applyLoaded(skills.getSkillMap(topicId))

        private suspend fun applyLoaded(result: ApiResult<SkillMap>) {
            when (result) {
                is ApiResult.Success -> {
                    val map = result.value
                    _state.update {
                        it.copy(
                            map = map,
                            loading = false,
                            error = null,
                            refreshFailed = false,
                            gaveUp = false,
                            job = if (map.status == SkillMapStatus.Generating) it.job else null,
                        )
                    }
                    if (map.status == SkillMapStatus.Generating || map.status == SkillMapStatus.Unknown) {
                        followGeneration(map)
                    } else {
                        reloadsWithoutJob = 0
                    }
                }
                is ApiResult.Failure ->
                    _state.update {
                        if (it.map != null) {
                            it.copy(loading = false, refreshFailed = true)
                        } else {
                            it.copy(loading = false, error = result.failure.toLoadError())
                        }
                    }
            }
        }

        /**
         * Reads the job of a generating map. Running: a slow poll covers a missed `job_updated`. Failed: nothing more to
         * wait for. Succeeded while the map still says generating (the event was missed): reload after 3 s, bounded.
         * No job yet: reload after 3 s, twice, then give up (section 3.2).
         */
        private suspend fun followGeneration(map: SkillMap) {
            val jobId = map.jobId
            if (jobId != null) {
                val jobs = (lessons.listJobs(topicId) as? ApiResult.Success)?.value.orEmpty()
                val job = jobs.firstOrNull { it.id == jobId }
                _state.update { it.copy(job = job) }
                when (job?.status) {
                    JobStatus.Failed -> return
                    JobStatus.Succeeded -> reloadBounded()
                    else -> {
                        reloadsWithoutJob = 0
                        if (slowPolls >= MAX_SLOW_POLLS) return
                        slowPolls++
                        delay(SLOW_POLL)
                        load()
                    }
                }
                return
            }
            reloadBounded()
        }

        private suspend fun reloadBounded() {
            if (reloadsWithoutJob >= MAX_RELOADS_WITHOUT_JOB) {
                _state.update { it.copy(gaveUp = true) }
                return
            }
            reloadsWithoutJob++
            delay(RELOAD_WHILE_NO_JOB)
            load()
        }
    }

private val SKILL_JOB_KINDS = setOf(JOB_KIND_SKILL_DECOMPOSITION, JOB_KIND_SKILL_BACKFILL)

/** The ViewModel of the skill map of [topicId]; the Topic screen reads it and hands it to "Cosa sai". */
@Composable
fun rememberSkillMapViewModel(topicId: String): SkillMapViewModel =
    hiltViewModel<SkillMapViewModel, SkillMapViewModel.Factory>(key = "skill-map-$topicId") { it.create(topicId) }
