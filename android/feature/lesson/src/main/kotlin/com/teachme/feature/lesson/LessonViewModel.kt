package com.teachme.feature.lesson

import android.util.Log
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AppClock
import com.teachme.core.model.AttemptQueue
import com.teachme.core.model.CallAvailability
import com.teachme.core.model.CallProviders
import com.teachme.core.model.CallsApi
import com.teachme.core.model.KeyNoticeSource
import com.teachme.core.model.LessonDocumentSource
import com.teachme.core.model.LessonRepository
import com.teachme.core.model.LessonStateStore
import com.teachme.core.model.LessonStatus
import com.teachme.core.model.LessonView
import com.teachme.core.model.LlmKeyMonitor
import com.teachme.core.model.NextStepRepository
import com.teachme.core.model.NoLlmKeyMonitor
import com.teachme.core.model.ReadAloudCoordinator
import com.teachme.core.model.SkillsRepository
import com.teachme.core.model.TopicLanguage
import com.teachme.core.model.TopicTabInbox
import com.teachme.core.model.TopicTabNames
import com.teachme.core.model.TutoringMode
import com.teachme.feature.lesson.call.CallPresence
import com.teachme.feature.lesson.call.CallProvidersSource
import com.teachme.feature.lesson.call.CallSessionState
import com.teachme.feature.lesson.call.CallVoiceFactory
import com.teachme.feature.lesson.call.NoCallPresence
import com.teachme.feature.lesson.call.NoCallProviders
import com.teachme.sdui.highlight.Highlight
import com.teachme.sdui.highlight.HighlightColor
import com.teachme.sdui.ink.InkColor
import com.teachme.sdui.ink.InkEdit
import com.teachme.sdui.ink.InkHistory
import com.teachme.sdui.ink.InkOperation
import com.teachme.sdui.ink.InkSet
import com.teachme.sdui.ink.InkWidth
import com.teachme.sdui.ink.Stroke
import com.teachme.sdui.logic.AssessmentHold
import com.teachme.sdui.logic.AttemptRestore
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.LessonProgress
import com.teachme.sdui.logic.LessonSavedState
import com.teachme.sdui.logic.LessonSections
import com.teachme.sdui.logic.PagedSections
import com.teachme.sdui.logic.SectionBuilder
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.LessonParser
import com.teachme.sdui.model.ParseResult
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import javax.inject.Inject

@HiltViewModel
class LessonViewModel
    @Inject
    constructor(
        handle: SavedStateHandle,
        private val source: LessonDocumentSource,
        private val store: LessonStateStore,
        private val events: SduiEventLogger,
        private val dispatchers: LessonDispatchers,
        private val lessons: LessonRepository,
        syncer: AttemptSyncer,
        private val highlightSync: HighlightSyncer,
        private val strokeSync: StrokeSyncer,
        private val queue: AttemptQueue,
        private val tabInbox: TopicTabInbox,
        /** The skills of the Topic, read for the summary of a diagnostic or an assessment. */
        private val skills: SkillsRepository,
        /** The next step, read for when a failed branch assessment can be repeated. */
        private val nextSteps: NextStepRepository,
        /** Told when the Grader evaluated an answer: the service works, so a remembered credit or key problem is stale. */
        llmKey: LlmKeyMonitor = NoLlmKeyMonitor,
        clock: AppClock = AppClock { System.currentTimeMillis() },
        /** The voice call of the lesson (calls.md): the backend part. */
        callsApi: CallsApi = NoCallsApi,
        /** Makes the voice conversation of a call; empty until an adapter binds a [CallVoiceFactory]. */
        voiceFactory: java.util.Optional<CallVoiceFactory> = java.util.Optional.empty(),
        /** The foreground service of the call: the ongoing notification with «Termina chiamata». */
        presence: CallPresence = NoCallPresence,
        /** Who receives the call's data (first-call dialog). */
        callProvidersSource: CallProvidersSource = NoCallProviders,
        /** Shared with dictation and the lesson audio: a call holds it. */
        readAloud: ReadAloudCoordinator = ReadAloudCoordinator(),
    ) : ViewModel() {
        /** Key of the lesson, from the navigation argument of the same name: the lesson id, or a sample's key. */
        val key: String = handle.get<String>("key").orEmpty()

        private val _state = MutableStateFlow<LessonUiState>(LessonUiState.Loading)
        val state: StateFlow<LessonUiState> = _state.asStateFlow()

        private val persistRequests = Channel<Unit>(Channel.CONFLATED)
        private val host = LessonStateHost(key, viewModelScope, dispatchers, _state, persistRequests)
        private val isSample = host.isSample
        private val highlights = HighlightsController(host, highlightSync)
        private val inkNotes = LessonInkNotes(host, strokeSync)
        private val submitter: AttemptSubmitter =
            AttemptSubmitter(host, syncer, llmKey, reconcile = ::reconcileAttempts) { completion.onClosedElsewhere() }
        private val completion: LessonCompletion =
            LessonCompletion(
                host,
                lessons,
                queue,
                clock,
                KeyNoticeSource(llmKey),
                submitter,
                highlights,
                inkNotes,
                highlightSync,
                strokeSync,
            )

        private val call =
            LessonCallController(
                host,
                callsApi,
                voiceFactory.orElse(null),
                presence,
                providersSource = callProvidersSource,
                readAloud = readAloud,
            )

        /** The state of the voice call: [CallSessionState.focusedBlockId] is the exercise the teacher sent the learner to. */
        val callState: StateFlow<CallSessionState> get() = call.state

        /** Scroll commands of the call (`show_block`, `start_exercise`), for the lesson screen. */
        internal val callScrollRequests get() = call.scrollRequests

        /** Whether the call is offered, and the monthly minutes (`calls.md` section 2.1); loaded once on open. */
        val callAvailability: StateFlow<CallAvailability> get() = call.availability

        /** True while a call holds the audio, the teacher's goodbye included. */
        val callHoldsAudio: StateFlow<Boolean> get() = call.holdsAudio

        /** Who receives the call's data, for the first-call dialog. */
        val callProviders: StateFlow<CallProviders> get() = call.providers

        /** Teacher audio level, 0..1, for the call bar's waveform. */
        val callTeacherLevel: StateFlow<Float> get() = call.teacherLevel

        /** Learner voice activity, 0..1, for the call bar's waveform. */
        val callLearnerLevel: StateFlow<Float> get() = call.learnerLevel

        /** The learner's mic switch of the call bar. */
        fun setCallMicMuted(muted: Boolean) = call.setMicMuted(muted)

        /** «Chiudi» on the Ended/Error strip: removes the bar. «Richiama»/«Riprova» are [startCall]. */
        fun dismissCall() = call.dismiss()

        /** Starts the voice call of this lesson (no-op when one runs, or without a voice adapter). */
        fun startCall() = call.startCall()

        /** The learner's "Termina chiamata". */
        fun endCall() = call.endCall()

        init {
            startPersisting()
            startSkillsLoading()
            startResultChecking()
            startRepeatLoading()
            highlights.startHighlightPersisting()
            inkNotes.startInkPersisting()
            load()
        }

        /**
         * The summary of a diagnostic or an assessment reads `GET /topics/{id}/skills` once the closing job is done (assessment-lessons.md 6.2).
         * It follows the state, not one transition: a closed lesson is "done" when it opens, after a poll, a retry, or a closing from another device.
         */
        private fun startSkillsLoading() {
            viewModelScope.launch {
                _state
                    .map { (it as? LessonUiState.Ready)?.takeIf { ready -> ready.wantsSkills }?.lesson?.topicId }
                    .distinctUntilChanged()
                    .collect { topicId ->
                        if (topicId == null) return@collect
                        host.mutate { it.copy(skills = SummarySkills.Loading) }
                        val loaded =
                            when (val result = skills.getSkillMap(topicId)) {
                                is ApiResult.Success -> SummarySkills.Loaded(result.value)
                                is ApiResult.Failure -> SummarySkills.Failed
                            }
                        host.mutate { it.copy(skills = loaded) }
                    }
            }
        }

        /**
         * A closed assessment whose job is done but whose `assessment_result` is still null: the lesson is read once more
         * from the backend. If it is still null the summary says so and offers "Riprova" (see [retryResult]).
         */
        private fun startResultChecking() {
            viewModelScope.launch {
                _state
                    .map { (it as? LessonUiState.Ready)?.takeIf { ready -> ready.wantsResultCheck }?.lesson?.id }
                    .distinctUntilChanged()
                    .collect { id ->
                        if (id == null) return@collect
                        host.mutate { it.copy(resultCheck = ResultCheck.Checking) }
                        completion.refreshFromBackend()
                        host.mutate { it.copy(resultCheck = ResultCheck.Checked) }
                    }
            }
        }

        /** "Riprova" of a summary with no result: reads the lesson again. */
        fun retryResult() = mutate { it.copy(resultCheck = ResultCheck.Idle) }

        /** When a failed branch assessment can be repeated: the next step says `wait` for `assessment_cooldown` (skills.md 9). */
        private fun startRepeatLoading() {
            viewModelScope.launch {
                _state
                    .map { (it as? LessonUiState.Ready)?.takeIf { ready -> ready.wantsRepeatTime }?.lesson?.topicId }
                    .distinctUntilChanged()
                    .collect { topicId ->
                        if (topicId == null) return@collect
                        host.mutate { it.copy(repeat = SummaryRepeat.Loading) }
                        val at = (nextSteps.getNextStep(topicId) as? ApiResult.Success)?.value?.repeatTime()
                        host.mutate { it.copy(repeat = SummaryRepeat.Known(at)) }
                    }
            }
        }

        @OptIn(FlowPreview::class, ExperimentalCoroutinesApi::class)
        private fun startPersisting() {
            viewModelScope.launch {
                persistRequests.receiveAsFlow().debounce(PERSIST_DEBOUNCE_MS).collect { persistNow() }
            }
        }

        /**
         * A follow-up turn did not fit the backend's state (`409 attempt_pending`, `422 out_of_order` or `attempt_limit`):
         * silently reload the attempts and rebuild the blocks from them (open_answer.md section S2.3, state L10).
         */
        private suspend fun reconcileAttempts(blockIds: Set<String>): ReconcileResult {
            val result = lessons.getLesson(key)
            val view =
                when (result) {
                    is ApiResult.Success -> result.value
                    is ApiResult.Failure ->
                        return when (result.failure) {
                            ApiFailure.NotFound -> {
                                host.fail(LessonUiState.Gone)
                                ReconcileResult.Stop
                            }
                            ApiFailure.Unauthorized -> {
                                host.setAuthError(true)
                                ReconcileResult.Stop
                            }
                            else -> ReconcileResult.Retry
                        }
                }
            val unsent = queue.pending(key).map { it.blockId to it.attemptNumber }.toSet()
            host.mutate { ready ->
                ready.copy(
                    saved =
                        AttemptRestore.apply(
                            ready.saved,
                            host.exercises.values.toList(),
                            view.attempts,
                            unsent,
                            socratic = view.lesson.tutoringMode == TutoringMode.Socratic,
                            rebuild = blockIds,
                        ),
                )
            }
            return ReconcileResult.Done
        }

        fun retryLoad() {
            _state.value = LessonUiState.Loading
            load()
        }

        // --- loading ------------------------------------------------------------------------------------------------

        private fun load() {
            viewModelScope.launch {
                val view: LessonView?
                val text: String
                var stamp: FetchStamp? = null
                var inkStamp: FetchStamp? = null
                if (isSample) {
                    view = null
                    text = source.load(key) ?: return@launch fail(LessonUiState.LoadFailed)
                } else {
                    stamp = highlightSync.stamp()
                    inkStamp = strokeSync.stamp()
                    when (val result = lessons.getLesson(key)) {
                        is ApiResult.Success -> {
                            view = result.value
                            text = result.value.documentJson
                            store.save(DOC_PREFIX + key, CachedLesson.of(result.value).encode())
                        }
                        is ApiResult.Failure -> {
                            if (result.failure is ApiFailure.NotFound) return@launch fail(LessonUiState.Gone)
                            // Offline: a lesson already downloaded on this device still opens (lesson.md section 8.1).
                            val cached =
                                CachedLesson.decode(store.load(DOC_PREFIX + key))
                                    ?: return@launch fail(LessonUiState.LoadFailed)
                            host.fromCache = true
                            view = cached.toView()
                            text = cached.document
                        }
                    }
                }
                val parsed = withContext(dispatchers.parse) { LessonParser.parse(text) }
                when (parsed) {
                    is ParseResult.Unusable -> {
                        Log.w("Sdui", "lesson '$key' cannot be opened: ${parsed.reason}")
                        _state.value = LessonUiState.Unusable
                    }
                    is ParseResult.Usable -> {
                        parsed.events.forEach(events::record)
                        open(parsed.document, text, view, stamp, inkStamp)
                    }
                }
            }
        }

        private fun fail(state: LessonUiState) {
            _state.value = state
        }

        private suspend fun open(
            document: LessonDocument,
            text: String,
            view: LessonView?,
            stamp: FetchStamp?,
            inkStamp: FetchStamp?,
        ) {
            // A diagnostic or an assessment is paged: one question per step (assessment-lessons.md section 2).
            val sections =
                if (view != null && PagedSections.applies(view.lesson.kind)) {
                    PagedSections.build(document)
                } else {
                    SectionBuilder.build(document)
                }
            host.exercises = sections.sections.flatMap { it.exercises }.associateBy { it.id }
            val ids =
                sections.sections
                    .flatMap { it.items }
                    .map { it.id }
                    .toSet()
            val hash = LessonSavedState.hashOf(text)
            val stored =
                try {
                    LessonSavedState.decode(store.load(key))
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Log.w("Sdui", "saved state of '$key' unreadable (${e::class.simpleName}): starting fresh")
                    LessonSavedState()
                }
            // A different document under the same key: old answers and progress would not mean anything.
            var saved =
                if (stored.docHash ==
                    hash
                ) {
                    stored.prunedTo(ids, sections.sections.size)
                } else {
                    LessonSavedState(docHash = hash)
                }
            // Nothing is "being evaluated" after a restart: the queue sends it again.
            saved = saved.copy(exercises = saved.exercises.mapValues { it.value.copy(evaluating = false) })
            if (view != null) {
                val unsent = queue.pending(key).map { it.blockId to it.attemptNumber }.toSet()
                saved =
                    AttemptRestore.apply(
                        saved,
                        host.exercises.values.toList(),
                        view.attempts,
                        unsent,
                        socratic = view.lesson.tutoringMode == TutoringMode.Socratic,
                    )
                if (view.lesson.status == LessonStatus.Completed) {
                    saved = saved.copy(revealedCount = sections.sections.size, completed = true)
                }
            }
            val resumed = view != null && PagedSections.applies(view.lesson.kind) && sections.anyAnswered(saved)
            if (resumed) {
                // Back to the first unanswered question: the introduction is not drawn again.
                saved = saved.copy(revealedCount = maxOf(saved.revealedCount, sections.firstOpenStep(saved) + 1))
            }
            val lateNote =
                resumed &&
                    view != null &&
                    AssessmentHold.holds(view.lesson.kind) &&
                    view.lesson.status != LessonStatus.Completed &&
                    isLate(view)
            val shown =
                when {
                    view == null -> emptyList()
                    // Opened from the copy on the device: whatever this device holds is all there is.
                    host.fromCache -> highlightSync.local(key)
                    else -> highlightSync.resolve(key, view.highlights, checkNotNull(stamp))
                }
            val shownInk =
                when {
                    view == null -> emptyList()
                    host.fromCache -> strokeSync.local(key)
                    else -> strokeSync.resolve(key, view.strokes, checkNotNull(inkStamp))
                }
            val ready =
                LessonUiState.Ready(
                    document = document,
                    sections = sections,
                    saved = saved,
                    showSummary = saved.completed,
                    lesson = view?.lesson,
                    contentLanguage = contentLanguageOf(view?.language ?: TopicLanguage.It),
                    qualityWarnings = view?.qualityWarnings.orEmpty(),
                    completion = if (view != null) completion.completionOf(view, saved) else CompletionUi.None,
                    highlights = shown.map { it.toHighlight() },
                    highlightColor = highlightSync.color(),
                    ink = InkHistory(InkSet.of(shownInk.map { it.toStroke() })),
                    penTool = strokeSync.tool(),
                    inkColor = strokeSync.inkColor(),
                    inkWidth = strokeSync.width(),
                    introSkipped = resumed,
                    lateReopenNote = lateNote,
                )
            _state.value = ready
            if (view != null) {
                watchQueue()
                background(ready)
                // Unsent highlights go out when the lesson opens, a refused (parked) set gets one more try.
                viewModelScope.launch { highlights.attemptHighlights(retryParked = true) }
                viewModelScope.launch { inkNotes.attemptInk(retryParked = true) }
            }
        }

        /** The last answer of the lesson is more than a day old (assessment-lessons.md section 4, "Reopening late"). */
        private fun isLate(view: LessonView): Boolean {
            val last = view.attempts.mapNotNull { it.answeredAt }.maxOrNull() ?: return false
            return dispatchers.nowMs() - last.toEpochMilli() > LATE_REOPEN_MS
        }

        private fun watchQueue() {
            viewModelScope.launch {
                queue.count(key).collect { n ->
                    _state.update { if (it is LessonUiState.Ready && it.queued != n) it.copy(queued = n) else it }
                }
            }
        }

        /** What happens right after the lesson opens: send the queue, finish a closing, follow a running job. */
        private fun background(ready: LessonUiState.Ready) {
            viewModelScope.launch {
                val status = submitter.flush()
                if (ready.saved.completed && ready.lesson?.status != LessonStatus.Completed) {
                    // Closing with answers still queued would make them fail with 409: only after a clean flush.
                    if (status == FlushStatus.Done) completion.closeOnBackend()
                } else {
                    completion.followCompletion()
                }
            }
        }

        /** The screen came back to the foreground: send what is queued, grade pending answers once, follow the job. */
        fun onResume() {
            val ready = _state.value as? LessonUiState.Ready ?: return
            if (ready.lesson == null) return
            viewModelScope.launch {
                // Opened from the copy on the device: the backend's attempts and status are read as soon as it answers.
                highlights.attemptHighlights()
                inkNotes.attemptInk()
                if (host.fromCache) completion.refreshFromBackend()
                submitter.gradePendingOnce()
                val status = submitter.flush()
                if (status == FlushStatus.Done &&
                    ready.saved.completed &&
                    (ready.completion as? CompletionUi.NeedsSend) != null
                ) {
                    completion.closeOnBackend()
                }
                completion.followCompletion()
            }
        }

        /** "Riprova ora" of the queue popover. */
        fun retryQueueNow() {
            viewModelScope.launch { submitter.flush() }
            // The learner asks for it: a set the backend refused is tried once more.
            highlights.syncHighlightsNow(retryParked = true)
            inkNotes.syncInkNow(retryParked = true)
        }

        // --- state changes by the learner ---------------------------------------------------------------------------

        private inline fun mutate(transform: (LessonUiState.Ready) -> LessonUiState.Ready) = host.mutate(transform)

        fun updateExercise(
            blockId: String,
            transform: (ExerciseState) -> ExerciseState,
        ) = submitter.updateExercise(blockId, transform)

        /** True for exercises of a section the learner already left with "Continua". */
        fun isLocked(blockId: String): Boolean {
            val ready = _state.value as? LessonUiState.Ready ?: return false
            val section = ready.sections.sections.firstOrNull { s -> s.items.any { it.id == blockId } } ?: return false
            return LessonProgress.isLocked(section.index, ready.saved.revealedCount)
        }

        fun reevaluate(blockId: String) = submitter.reevaluate(blockId)

        /** "Continua" / "Completa lezione": see [LessonCompletion.continueLesson]. */
        fun continueLesson() = completion.continueLesson()

        fun retryCompletion() = completion.retryCompletion()

        fun retryCompletionJob() = completion.retryCompletionJob()

        // --- highlights and handwritten notes -----------------------------------------------------------------------

        fun addHighlight(
            blockId: String,
            start: Int,
            end: Int,
            color: HighlightColor? = null,
        ): HighlightEdit = highlights.addHighlight(blockId, start, end, color)

        fun eraseHighlight(
            blockId: String,
            start: Int,
            end: Int,
        ): HighlightEdit = highlights.eraseHighlight(blockId, start, end)

        fun removeHighlightAt(
            blockId: String,
            position: Int,
        ): List<Highlight> = highlights.removeHighlightAt(blockId, position)

        fun restoreHighlights(removed: List<Highlight>): HighlightEdit = highlights.restoreHighlights(removed)

        fun setHighlightColor(color: HighlightColor) = highlights.setHighlightColor(color)

        fun syncHighlightsNow(retryParked: Boolean = false) = highlights.syncHighlightsNow(retryParked)

        fun writeStroke(stroke: Stroke): InkEdit = inkNotes.writeStroke(stroke)

        fun eraseStrokes(ids: Collection<String>): InkEdit = inkNotes.eraseStrokes(ids)

        fun clearBlockNotes(blockId: String): InkOperation? = inkNotes.clearBlockNotes(blockId)

        fun undoNotesClear(operation: InkOperation): Boolean = inkNotes.undoNotesClear(operation)

        fun undoInk(): InkEdit = inkNotes.undoInk()

        fun redoInk(): InkEdit = inkNotes.redoInk()

        fun setPenTool(tool: PenTool) = inkNotes.setPenTool(tool)

        fun setInkColor(color: InkColor) = inkNotes.setInkColor(color)

        fun setInkWidth(width: InkWidth) = inkNotes.setInkWidth(width)

        fun setEraserMode(on: Boolean) = inkNotes.setEraserMode(on)

        fun syncInkNow(retryParked: Boolean = false) = inkNotes.syncInkNow(retryParked)

        // --- other ----------------------------------------------------------------------------------------------------

        fun dismissSummary() = mutate { it.copy(showSummary = false) }

        /** "Torna all'argomento" asks the Topic screen to open on the lessons tab (lesson.md section 7.3). */
        fun requestLessonsTab() {
            val lesson = (_state.value as? LessonUiState.Ready)?.lesson ?: return
            tabInbox.post(lesson.topicId, TopicTabNames.LESSONS)
        }

        /** "Vedi tutto nel registro": the Topic screen opens on "Cosa sai". */
        fun requestProgressTab() {
            val lesson = (_state.value as? LessonUiState.Ready)?.lesson ?: return
            tabInbox.post(lesson.topicId, TopicTabNames.PROGRESS)
        }

        /** Context for the chat when the learner asks the Tutor from this lesson; null for a sample lesson. */
        fun askRequest(prompt: String): LessonAskRequest? {
            val lesson = (_state.value as? LessonUiState.Ready)?.lesson ?: return null
            return LessonAskRequest(lesson.topicId, lesson.id, lesson.number, lesson.title, prompt)
        }

        fun animationShown() {
            _state.update {
                if (it is LessonUiState.Ready &&
                    it.justRevealed != null
                ) {
                    it.copy(justRevealed = null)
                } else {
                    it
                }
            }
        }

        fun termOpened(termKey: String) =
            mutate {
                if (termKey in
                    it.saved.openedTerms
                ) {
                    it
                } else {
                    it.copy(saved = it.saved.copy(openedTerms = it.saved.openedTerms + termKey))
                }
            }

        fun setDisclosure(
            section: String,
            open: Boolean,
        ) = mutate { it.copy(saved = it.saved.copy(disclosures = it.saved.disclosures + (section to open))) }

        fun saveScroll(
            blockId: String?,
            offsetPx: Int,
        ) = mutate { it.copy(saved = it.saved.copy(scrollBlockId = blockId, scrollOffsetPx = offsetPx)) }

        /** Writes the state now. Called when leaving the screen; the store keeps the write alive. */
        fun flushState() = persistNow()

        private fun persistNow() {
            val ready = _state.value as? LessonUiState.Ready ?: return
            val position =
                ready.saved.copy(
                    sectionNumber =
                        ready.sections.sections
                            .getOrNull(ready.currentIndex)
                            ?.number ?: 0,
                    sectionTotal = ready.sections.numberedCount,
                )
            store.save(key, position.encode())
        }

        override fun onCleared() {
            call.release()
            persistNow()
        }
    }

private const val LATE_REOPEN_MS = 24L * 60 * 60 * 1000

/** Some question of a paged lesson already has an answer (sent, queued or restored from the backend). */
internal fun LessonSections.anyAnswered(saved: LessonSavedState): Boolean =
    sections.any { s -> s.exercises.any { saved.exercise(it.id).submitted } }

/** Index of the first step whose question has no answer yet; the last step when every question is answered. */
internal fun LessonSections.firstOpenStep(saved: LessonSavedState): Int =
    sections.firstOrNull { s -> s.number != null && s.exercises.any { !saved.exercise(it.id).submitted } }?.index
        ?: sections.lastIndex

/** What a block without `lang` is written in: the Topic language, or the device language when this app does not know it. */
internal fun contentLanguageOf(language: TopicLanguage): String =
    language.wire ?: java.util.Locale
        .getDefault()
        .language
        .ifBlank { "it" }
