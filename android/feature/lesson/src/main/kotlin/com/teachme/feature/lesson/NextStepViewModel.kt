package com.teachme.feature.lesson

import androidx.compose.runtime.Composable
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AppClock
import com.teachme.core.model.ChatEvent
import com.teachme.core.model.JobStatus
import com.teachme.core.model.KeyNotice
import com.teachme.core.model.KeyNoticeSource
import com.teachme.core.model.LessonRepository
import com.teachme.core.model.LlmKeyMonitor
import com.teachme.core.model.LlmKeyVariant
import com.teachme.core.model.LoadError
import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.NextStepRefusal
import com.teachme.core.model.NextStepRepository
import com.teachme.core.model.NoLlmKeyMonitor
import com.teachme.core.model.SkillStructure
import com.teachme.core.model.SkillsRepository
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia
import com.teachme.core.model.TopicJob
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionStatus
import com.teachme.core.model.budgetResetAt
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
import java.time.Instant
import kotlin.time.Duration.Companion.seconds

/** skill-map.md section 3.2: with no job behind a generating map the step is read again twice, 3 s apart, then it stalls. */
private val RELOAD_WHILE_NO_JOB = 3.seconds
private const val MAX_RELOADS_WITHOUT_JOB = 2

/** What the decomposition job behind a `wait` / `skills_generating` step says (the `PathStepCard` states, socratic-flow.md 3.2). */
enum class GenerationJob {
    /** Not read yet, queued or running: the card says the list is being prepared. */
    Active,

    /** The job failed: the retry lives on the map. */
    Failed,

    /** `job_id` stayed null after the bounded reloads: no model key, no job started. */
    Stalled,
}

sealed interface NextStepLoad {
    data object Loading : NextStepLoad

    data class Failed(
        val error: LoadError,
    ) : NextStepLoad

    data object Ready : NextStepLoad
}

data class NextStepUiState(
    val load: NextStepLoad = NextStepLoad.Loading,
    /** The step the backend computed; kept while a refresh runs or fails, so the imposed path never disappears. */
    val step: NextStep? = null,
    /** The branch the step is about, for the title; null for a flat map or while it is not known. */
    val branchName: String? = null,
    /** The map is flat (one branch, not shown): the sentences that count branches use their flat wording. */
    val flat: Boolean = false,
    /** `409 no_active_skills`: a confirmed Topic with no active skill has no next step. */
    val noActiveSkills: Boolean = false,
    /** The way whose request is in flight: every button of the card is disabled meanwhile. */
    val starting: StepVia? = null,
    /** The way of the last start, for "Riprova" after a failure. */
    val lastVia: StepVia? = null,
    /** The last start could not be sent (network or server). */
    val actionError: LoadError? = null,
    /** The last start was refused for the LLM key (llm-key.md section 5). */
    val keyNotice: KeyNotice? = null,
    /** The last start was refused because the daily budget is used up: when it comes back (llm-key.md 10.1). */
    val budgetResetAt: Instant? = null,
    /** The decomposition job of a `wait` / `skills_generating` step; [GenerationJob.Active] for any other step. */
    val generation: GenerationJob = GenerationJob.Active,
    /**
     * The learner just landed here from "Conferma le abilità": the card, once drawn and once no sheet is over it, takes
     * TalkBack focus and announces "Nuovo passo: {titolo}." (socratic-flow.md 4, point 4).
     */
    val landingPending: Boolean = false,
) {
    /** "Genera lezione" is on the card (Alt+G): a lesson step with nothing to resume, and no request in flight. */
    val canGenerateLesson: Boolean
        get() =
            starting == null &&
                step?.let { it.kind == NextStepKind.Lesson && it.lessonId == null && StepVia.Lesson in it.via } == true
}

/** One-off notices of the card, shown as toasts or navigations by the host (next-step.md section 5). */
sealed interface NextStepEffect {
    /** A lesson of the step already exists (`lesson_id`): open it, no `POST`. */
    data class OpenLesson(
        val lessonId: String,
    ) : NextStepEffect

    /** `409 conflict`: the step already has a job; the lessons are read again so that its panel shows. */
    data object FollowJob : NextStepEffect

    /** `201`: the Tutor [session] is open; the chat tab shows it, handed over as is (no second POST). */
    data class OpenChat(
        val session: TutorSession,
    ) : NextStepEffect

    /** `202`: the lesson job started, to be handed to the lessons state so that the preparing panel shows. */
    data class LessonStarted(
        val job: TopicJob,
    ) : NextStepEffect

    /** `409 not_next_step`: "Il passo è cambiato: ecco il prossimo." */
    data object StepChanged : NextStepEffect

    /** `409 session_active`: "C'è già una conversazione in corso." with "Vai alla chat". */
    data object SessionActive : NextStepEffect

    /** `409 conflict` on a chat recheck start: a Tutor reply is still streaming; "Il Tutor sta ancora rispondendo...". */
    data object TutorBusy : NextStepEffect

    /** `409 attempt_pending`: "Hai una risposta da completare." */
    data object AttemptPending : NextStepEffect

    /** `409 assessment_locked`: "La verifica non è ancora sbloccata." */
    data object AssessmentLocked : NextStepEffect

    /**
     * The decomposition finished while the learner was elsewhere: the step went from `wait` / `skills_generating` to
     * `confirm_skills` on a refresh (never on a cold open). Once per job (socratic-flow.md T3).
     */
    data object ProposalReady : NextStepEffect

    /** The temporary `501 not_implemented`: that way of doing the step is not there yet. */
    data object NotAvailableYet : NextStepEffect
}

/**
 * The next step of one Topic (docs/design/screens/next-step.md, contract skills.md sections 9-10). The backend is the only
 * source: nothing is derived from the map or the lessons. Only read while the Topic is ready and socratic, whatever tab is open
 * (the `GET` has a side effect: it starts `skill_backfill` / `skill_decomposition`, so a learner who stays in the chat after
 * the research must still trigger it; socratic-flow.md 2), and read again on return to the foreground, on
 * `job_updated` / `topic_updated` and whenever the tab comes back.
 */
@HiltViewModel(assistedFactory = NextStepViewModel.Factory::class)
class NextStepViewModel
    @AssistedInject
    constructor(
        @Assisted private val topicId: String,
        private val steps: NextStepRepository,
        private val skills: SkillsRepository,
        private val lessons: LessonRepository,
        private val llmKey: LlmKeyMonitor = NoLlmKeyMonitor,
        private val clock: AppClock = AppClock { System.currentTimeMillis() },
    ) : ViewModel() {
        @AssistedFactory
        interface Factory {
            fun create(topicId: String): NextStepViewModel
        }

        private val _state = MutableStateFlow(NextStepUiState())
        val state: StateFlow<NextStepUiState> = _state.asStateFlow()

        private val effectChannel = Channel<NextStepEffect>(Channel.BUFFERED)
        val effects: Flow<NextStepEffect> = effectChannel.receiveAsFlow()

        private val notices = KeyNoticeSource(llmKey)
        private var loadJob: Job? = null
        private var visible = false
        private var reloadsWithoutJob = 0
        private val announcedProposals = mutableSetOf<String>()

        /** Counts the generations that started without a job id, so that their dedupe keys never collide. */
        private var generationsSeen = 0

        /** A `409 conflict` said the step already has a lesson or a job: after the next read it is opened directly. */
        private var openResumeAfterLoad = false

        /** Whether the card is on screen (Lessons tab, ready Topic, socratic mode). Becoming visible reads the step. */
        fun setVisible(value: Boolean) {
            if (value == visible) return
            visible = value
            if (!value) {
                openResumeAfterLoad = false
                // Nobody will draw the card to announce: the focus must not be stolen when the step is read again later.
                onLandingHandled()
            }
            if (value) refresh() else loadJob?.cancel()
        }

        /** Reads the step. A failure keeps what is on screen; only the first one shows the error. */
        fun refresh() {
            if (!visible) return
            loadJob?.cancel()
            loadJob = viewModelScope.launch { load() }
        }

        /**
         * The learner confirmed the skills (here or on another device): the step shown is the old one, so it goes away and
         * the card shows its skeleton until the `GET` answers (socratic-flow.md 4, point 2). [landing] is true when this
         * device switched to Lessons by itself: the new card is then announced once.
         */
        fun onMapConfirmed(landing: Boolean = false) {
            _state.update {
                it.copy(
                    load = NextStepLoad.Loading,
                    step = null,
                    branchName = null,
                    generation = GenerationJob.Active,
                    landingPending = landing,
                )
            }
            reloadsWithoutJob = 0
            refresh()
        }

        /** The card took focus and said the new step (or has nothing to say: a recheck, a step this app cannot read). */
        fun onLandingHandled() {
            _state.update { if (it.landingPending) it.copy(landingPending = false) else it }
        }

        fun retry() {
            _state.update { if (it.step == null) it.copy(load = NextStepLoad.Loading) else it }
            refresh()
        }

        /** An event of the Topic stream (forwarded by the chat): anything that can move the step reads it again. */
        fun onEvent(event: ChatEvent) {
            when (event) {
                // A running job changes nothing about the step (a progress tick is not worth a read).
                is ChatEvent.JobUpdated ->
                    if (event.job.topicId == topicId && event.job.status != JobStatus.Running) refresh()
                is ChatEvent.TopicUpdated -> refresh()
                // A session that closes (a recheck answered and graded, an exam ended or abandoned) can move the step:
                // the card must not keep offering a question that is no longer waiting (issue #97).
                is ChatEvent.SessionUpdated ->
                    if (event.session.topicId == topicId &&
                        (
                            event.session.status == TutorSessionStatus.Finished ||
                                event.session.status == TutorSessionStatus.Abandoned
                        )
                    ) {
                        refresh()
                    }
                ChatEvent.ResyncRequired -> refresh()
                else -> Unit
            }
        }

        /**
         * A button of the card was pressed. The `kind` and `branch_key` sent are the ones of the step shown. With a
         * `lesson_id` the lesson way opens that lesson without a `POST` (`start` would answer `409 conflict`).
         */
        fun start(via: StepVia) {
            val s = _state.value
            val step = s.step ?: return
            if (s.starting != null) return
            // A step that already has a lesson or a job is resumed locally: `start` would answer `409 conflict`.
            if (step.lessonId != null) {
                effectChannel.trySend(NextStepEffect.OpenLesson(step.lessonId!!))
                return
            }
            if (step.jobId != null) {
                effectChannel.trySend(NextStepEffect.FollowJob)
                return
            }
            if (via !in step.via || step.kind.wire == null) return
            _state.update {
                it.copy(
                    starting = via,
                    lastVia = via,
                    actionError = null,
                    // The exhausted-credit panel stays while the action goes out again (llm-key.md section 9.1).
                    keyNotice = it.keyNotice?.takeIf { notice -> notice.variant == LlmKeyVariant.Credit },
                )
            }
            viewModelScope.launch {
                when (val result = steps.start(topicId, step.kind, step.branchKey, via)) {
                    is ApiResult.Success -> onStarted(result.value)
                    is ApiResult.Failure -> onRefused(result, step, via)
                }
            }
        }

        private fun onStarted(started: StartedStep) {
            _state.update { it.copy(starting = null, keyNotice = null, budgetResetAt = null) }
            when (started) {
                is StartedStep.Lesson -> effectChannel.trySend(NextStepEffect.LessonStarted(started.job))
                is StartedStep.Chat -> effectChannel.trySend(NextStepEffect.OpenChat(started.session))
            }
            refresh()
        }

        private fun onRefused(
            result: ApiResult.Failure,
            step: NextStep,
            via: StepVia,
        ) {
            val failure = result.failure
            val keyNotice = notices.of(result)
            val budgetReset = failure.budgetResetAt(clock.nowMs())
            _state.update { it.copy(starting = null, keyNotice = keyNotice, budgetResetAt = budgetReset) }
            if (keyNotice != null || budgetReset != null) return
            when (NextStepRefusal.of(failure)) {
                NextStepRefusal.NotNextStep -> {
                    effectChannel.trySend(NextStepEffect.StepChanged)
                    refresh()
                }
                NextStepRefusal.SessionActive -> effectChannel.trySend(NextStepEffect.SessionActive)
                NextStepRefusal.AttemptPending -> {
                    effectChannel.trySend(NextStepEffect.AttemptPending)
                    refresh()
                }
                NextStepRefusal.AssessmentLocked -> {
                    effectChannel.trySend(NextStepEffect.AssessmentLocked)
                    refresh()
                }
                NextStepRefusal.NotImplemented -> effectChannel.trySend(NextStepEffect.NotAvailableYet)
                // The step is another one now (confirm the skills, none left): read it again, in silence.
                NextStepRefusal.SkillsNotConfirmed, NextStepRefusal.NoActiveSkills -> refresh()
                null ->
                    when {
                        // `409 conflict` (the step already has a lesson or a job) and `422`: a client that was out of date.
                        // A chat recheck start has no lesson or job to resume: its `409 conflict` is a reply still streaming
                        // (next-step.md section 5): nothing was created, the card stays.
                        failure == ApiFailure.Conflict && step.kind == NextStepKind.Recheck && via == StepVia.Chat ->
                            effectChannel.trySend(NextStepEffect.TutorBusy)
                        failure == ApiFailure.Conflict -> {
                            openResumeAfterLoad = true
                            refresh()
                        }
                        failure == ApiFailure.NotFound || failure is ApiFailure.Validation -> refresh()
                        else -> _state.update { it.copy(actionError = failure.toLoadError()) }
                    }
            }
        }

        private suspend fun load() {
            when (val result = steps.getNextStep(topicId)) {
                is ApiResult.Success -> {
                    val step = result.value
                    val before = _state.value.step
                    if (step.isGenerating() && !before.isGenerating()) generationsSeen++
                    val proposalKey =
                        (before?.jobId ?: "none#$generationsSeen")
                            .takeIf { before.isGenerating() && step.kind == NextStepKind.ConfirmSkills }
                    // The branch name stays while the step is about the same branch: no flicker on a refresh.
                    _state.update {
                        val same = it.step?.branchKey == step.branchKey
                        it.copy(
                            load = NextStepLoad.Ready,
                            step = step,
                            noActiveSkills = false,
                            branchName = it.branchName.takeIf { same },
                            // Another job (a retried decomposition) starts as active: the old failure must not flash.
                            generation = if (it.step?.jobId == step.jobId) it.generation else GenerationJob.Active,
                        )
                    }
                    // The toast is told only once the state shows the proposal.
                    if (proposalKey != null) announceProposal(proposalKey)
                    resumeIfAsked(step)
                    resolveBranchName(step)
                    followGeneration(step)
                }
                is ApiResult.Failure -> {
                    openResumeAfterLoad = false
                    // No card will be drawn for this landing: an announcement days later would be a surprise.
                    onLandingHandled()
                    if (NextStepRefusal.of(result.failure) == NextStepRefusal.NoActiveSkills) {
                        _state.update {
                            it.copy(load = NextStepLoad.Ready, step = null, noActiveSkills = true, branchName = null)
                        }
                    } else {
                        _state.update {
                            if (it.step != null || it.noActiveSkills) {
                                it
                            } else {
                                it.copy(load = NextStepLoad.Failed(result.failure.toLoadError()))
                            }
                        }
                    }
                }
            }
        }

        private fun announceProposal(key: String) {
            if (announcedProposals.add(key)) effectChannel.trySend(NextStepEffect.ProposalReady)
        }

        /**
         * Reads the decomposition job behind a generating step: failed, or still going. With no job the step is read again
         * twice, 3 s apart (that read is also what starts the decomposition), then it is stalled.
         */
        private suspend fun followGeneration(step: NextStep) {
            if (!step.isGenerating()) {
                reloadsWithoutJob = 0
                _state.update { it.copy(generation = GenerationJob.Active) }
                return
            }
            val jobId = step.jobId
            val jobs = jobId?.let { lessons.listJobs(topicId) }
            // A list that could not be read says nothing about the job: the card keeps what it shows (load() already put
            // another job id back to active).
            if (jobs is ApiResult.Failure) return
            val job = (jobs as? ApiResult.Success)?.value?.firstOrNull { it.id == jobId }
            when {
                job?.status == JobStatus.Failed -> _state.update { it.copy(generation = GenerationJob.Failed) }
                jobId == null || job?.status == JobStatus.Succeeded -> {
                    if (reloadsWithoutJob >= MAX_RELOADS_WITHOUT_JOB) {
                        val stalled = if (jobId == null) GenerationJob.Stalled else GenerationJob.Active
                        _state.update { it.copy(generation = stalled) }
                    } else {
                        reloadsWithoutJob++
                        _state.update { it.copy(generation = GenerationJob.Active) }
                        delay(RELOAD_WHILE_NO_JOB)
                        load()
                    }
                }
                else -> {
                    reloadsWithoutJob = 0
                    _state.update { it.copy(generation = GenerationJob.Active) }
                }
            }
        }

        /** After a `409 conflict`: the step as it is now says what to open (`lesson_id` / `job_id` directly). */
        private fun resumeIfAsked(step: NextStep) {
            if (!openResumeAfterLoad) return
            openResumeAfterLoad = false
            when {
                step.lessonId != null -> effectChannel.trySend(NextStepEffect.OpenLesson(step.lessonId!!))
                step.jobId != null -> effectChannel.trySend(NextStepEffect.FollowJob)
            }
        }

        /** The title names the branch ("Diagnosi: Fondamenti"); the step carries only its key, so the map is read. */
        private suspend fun resolveBranchName(step: NextStep) {
            val row = rowOf(step)
            if (!row.namesBranch() && row != StepRow.FinalAssessment) return
            val map = (skills.getSkillMap(topicId) as? ApiResult.Success)?.value ?: return
            val flat = map.structure == SkillStructure.Flat
            val name = if (flat) null else map.branches.firstOrNull { it.key == step.branchKey }?.name
            _state.update { if (it.step == step) it.copy(branchName = name, flat = flat) else it }
        }
    }

private fun NextStep?.isGenerating() =
    this != null && kind == NextStepKind.Wait && reason == NextStepReason.SkillsGenerating

/** The ViewModel of the next step of [topicId]; the Topic screen shares it with the Lessons tab and the chat. */
@Composable
fun rememberNextStepViewModel(topicId: String): NextStepViewModel =
    hiltViewModel<NextStepViewModel, NextStepViewModel.Factory>(key = "next-step-$topicId") { it.create(topicId) }
