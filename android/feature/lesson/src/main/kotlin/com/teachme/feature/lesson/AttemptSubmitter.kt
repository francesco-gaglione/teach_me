package com.teachme.feature.lesson

import com.teachme.core.model.LlmKeyMonitor
import com.teachme.sdui.logic.AttemptFactory
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.OpenLoop
import com.teachme.sdui.logic.toLocalOutcome
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** How reloading the attempts after a refused follow-up ended (state L10). */
internal enum class ReconcileResult {
    /** The block was rebuilt from the backend's attempts. */
    Done,

    /** Offline or a server problem: try again with the queue. */
    Retry,

    /** Nothing to retry: the lesson is gone or the session ended (the screen already says so). */
    Stop,
}

/** Sends the learner's answers: queue, local-to-server transitions of exercises, retries, answers of the Grader. */
internal class AttemptSubmitter(
    private val host: LessonStateHost,
    private val syncer: AttemptSyncer,
    private val llmKey: LlmKeyMonitor,
    /** Reloads the attempts of these blocks from the backend and rebuilds them (state L10 of open_answer.md section S2.3). */
    private val reconcile: suspend (Set<String>) -> ReconcileResult = { ReconcileResult.Done },
    /** The backend says the lesson is already closed (another device). */
    private val onClosed: suspend () -> Unit,
) {
    private val state get() = host.state
    private val scope get() = host.scope
    private val key get() = host.key
    private val isSample get() = host.isSample
    private val dispatchers get() = host.dispatchers
    private var retryJob: Job? = null

    /** Blocks whose follow-up turn was refused and whose attempts could not be reloaded yet: retried with the queue. */
    private val reconcilePending = mutableSetOf<String>()

    fun updateExercise(
        blockId: String,
        transform: (ExerciseState) -> ExerciseState,
    ) {
        var old = ExerciseState()
        var new = ExerciseState()
        host.mutate {
            old = it.saved.exercise(blockId)
            new = transform(old)
            it.copy(saved = it.saved.withExercise(blockId, new))
        }
        val ready = state.value as? LessonUiState.Ready ?: return
        val block = host.exercises[blockId]
        if (ready.lesson == null || block == null || ready.readOnly) return
        val attempt = AttemptFactory.fromTransition(key, block, old, new, dispatchers.nowMs()) ?: return
        scope.launch {
            syncer.enqueue(attempt)
            flush()
        }
    }

    /** "Valuta ora": the same open answer goes out again so the Grader tries once more (lessons.md section 5.1). */
    fun reevaluate(blockId: String) = reevaluate(blockId, manual = true)

    private fun reevaluate(
        blockId: String,
        manual: Boolean,
    ) {
        val ready = state.value as? LessonUiState.Ready ?: return
        val block = host.exercises[blockId] as? OpenAnswer ?: return
        if (ready.lesson == null || ready.readOnly) return
        val state = ready.exercise(blockId)
        host.mutate {
            it.copy(
                saved = it.saved.withExercise(blockId, ExerciseReducers.evaluating(state).copy(autoRetried = true)),
            )
        }
        val attempt = AttemptFactory.openAnswerAgain(key, block, state, dispatchers.nowMs())
        scope.launch {
            syncer.enqueue(attempt)
            flush(manualBlock = if (manual) blockId else null)
        }
    }

    /** Pending answers get one automatic second chance (lesson.md section 8.1): not at every second, each costs a call. */
    suspend fun gradePendingOnce() {
        val ready = state.value as? LessonUiState.Ready ?: return
        if (ready.readOnly) return
        val pending =
            host.exercises.keys.filter { id ->
                ready.exercise(id).let {
                    it.submitted &&
                        it.serverPending &&
                        !it.autoRetried &&
                        // A diagnostic answer is saved pending by design and graded only when the lesson closes.
                        (host.exercises[id] as? OpenAnswer)?.purpose != OpenAnswerPurpose.Diagnostic
                }
            }
        pending.forEach { reevaluate(it, manual = false) }
    }

    /** Empties the queue and applies the answers of the Grader. Returns how it ended. */
    suspend fun flush(manualBlock: String? = null): FlushStatus {
        if (isSample) return FlushStatus.Done
        val result = syncer.flush(key) { saved -> applySaved(saved, manualBlock) }
        applyLeftovers(result, manualBlock)
        reconcilePending += result.reconcile.map { it.blockId }
        var reloadFailed = false
        if (reconcilePending.isNotEmpty()) {
            when (reconcile(reconcilePending.toSet())) {
                ReconcileResult.Done, ReconcileResult.Stop -> reconcilePending.clear()
                ReconcileResult.Retry -> reloadFailed = true
            }
        }
        when (result.status) {
            FlushStatus.Done -> {
                // A reload that failed keeps the retry loop alive: the block must not stay "registered" for good.
                if (reloadFailed) scheduleRetry() else retryJob?.cancel()
                host.setAuthError(false)
            }
            FlushStatus.Offline -> scheduleRetry()
            // A wrong token never gets better by retrying: stop, keep the queue, and say so.
            FlushStatus.Unauthorized -> host.setAuthError(true)
            FlushStatus.Closed -> onClosed()
            FlushStatus.Gone -> host.fail(LessonUiState.Gone)
        }
        return result.status
    }

    private fun applySaved(
        saved: List<SavedAttempt>,
        manualBlock: String?,
    ) {
        val opens = saved.filter { it.queued.isOpenAnswer }
        if (opens.isEmpty()) return
        // An open answer came back graded: the LLM service works (llm-key.md 9.4).
        val graded =
            opens.filter {
                it.attempt.outcome.toLocalOutcome() != null &&
                    it.attempt.grade?.feedback != null
            }
        if (graded.isNotEmpty()) {
            // Dated by the server's `Date` of the response that carried the grade; the device clock only without it.
            llmKey.noteWorkedAtServerDate(graded.mapNotNull { it.serverDate }.maxOrNull())
        }
        host.mutate { ready ->
            var s = ready.saved
            for (item in opens) {
                val id = item.queued.blockId
                val current = s.exercise(id)
                // An answer to an attempt that is no longer the latest one (a reconciled turn) says nothing about it.
                if (item.attempt.attemptNumber != current.openAttempt) {
                    // A newer turn than this device knows (reconciled meanwhile) must not leave it "evaluating" for good.
                    if (item.attempt.attemptNumber > current.openAttempt && current.evaluating) {
                        s = s.withExercise(id, current.copy(evaluating = false))
                    }
                    continue
                }
                val verdict = item.attempt.outcome.toLocalOutcome()
                val feedback = item.attempt.grade?.feedback
                val loop = OpenLoop.applies(host.exercises[id] ?: continue, ready.socratic)
                val next =
                    if (verdict != null && feedback != null) {
                        val grade = item.attempt.grade
                        ExerciseReducers.graded(
                            current,
                            verdict,
                            feedback,
                            followUp = grade?.followUp?.question?.takeIf { loop },
                            explained = loop && grade?.explained == true,
                        )
                    } else {
                        ExerciseReducers.registered(
                            s.exercise(id),
                            onServer = true,
                            manualRetry = id == manualBlock,
                        )
                    }
                s = s.withExercise(id, next)
            }
            ready.copy(saved = s)
        }
    }

    /** Open answers this flush could not deliver stop "evaluating": they are only in the queue (or refused). */
    private fun applyLeftovers(
        result: FlushResult,
        manualBlock: String?,
    ) {
        val savedIds = result.saved.map { it.queued.blockId }.toSet()
        val discardedIds =
            result.discarded
                .filter { it.isOpenAnswer }
                .map { it.blockId }
                .toSet()
        val stuck =
            result.attempted
                .filter { it.isOpenAnswer && it.blockId !in savedIds }
                .map { it.blockId }
                .toSet()
        if (stuck.isEmpty() && discardedIds.isEmpty()) return
        host.mutate { ready ->
            var s = ready.saved
            for (id in stuck) {
                val current = s.exercise(id)
                if (!current.evaluating && !current.submitted) continue
                s =
                    s.withExercise(
                        id,
                        if (id in discardedIds) {
                            ExerciseReducers.notEvaluable(current)
                        } else {
                            ExerciseReducers.registered(
                                current,
                                onServer = current.serverPending,
                                manualRetry = false,
                            )
                        },
                    )
            }
            ready.copy(saved = s)
        }
    }

    fun scheduleRetry() {
        if (retryJob?.isActive == true) return
        retryJob =
            scope.launch {
                // Keeps trying, every retryMs, for as long as something is queued and the network is the problem.
                while (syncer.hasPending(key) || reconcilePending.isNotEmpty()) {
                    delay(dispatchers.retryMs)
                    if (!syncer.hasPending(key) && reconcilePending.isEmpty()) break
                    val status = flush()
                    if (status != FlushStatus.Offline && reconcilePending.isEmpty()) break
                }
            }
    }
}
