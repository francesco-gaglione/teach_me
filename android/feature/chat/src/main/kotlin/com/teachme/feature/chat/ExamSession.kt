package com.teachme.feature.chat

import com.teachme.core.model.AssessmentKind
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LlmKeyVariant
import com.teachme.core.model.TopicJob
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionStatus
import com.teachme.core.model.llmKeyVariantOfCode

/*
 * Exam sessions in the chat (docs/design/screens/chat.md section 14). Pure functions: the ViewModel keeps the raw
 * session and job, and the UI reads [ChatUiState.exam]. Only diagnostic and assessment sessions that are still
 * preparing or active produce one; surprise, interview and free sessions never do (no-cue rule).
 */

/** `jobs.md` kind of the job a `preparing` session waits for (chat.md section 14.3). */
const val PREPARATION_JOB_KIND = "assessment_preparation"

/** What the strip says (chat.md 14.2). */
enum class ExamKind { Diagnosis, BranchCheck, FinalCheck }

enum class ExamStatus { Preparing, PreparingFailed, Active }

/** How an exam session ended, for the single polite announcement of chat.md 14.6. */
enum class ExamEndReason { Finished, AbandonedByUser, Closed }

/** What the UI draws for an open exam session (chat.md 14.2-14.4). */
data class ExamSessionUi(
    val sessionId: String,
    val kind: ExamKind,
    val status: ExamStatus,
    /** "Abbandono..." is running: the button and the dialog show the loading state; a second tap does nothing. */
    val abandoning: Boolean,
    /** "Riprovo..." is running (the preparation job is being retried). */
    val retrying: Boolean,
    /** The composer is read-only while the exam is preparing: there is nothing to answer yet. */
    val composerDisabled: Boolean,
    /** Active exam with no message of its own yet: the slot shows "Quando vuoi, cominciamo". */
    val showFirstTurnHint: Boolean,
    /** The failed job (or the last retry) was refused for the LLM key: the key notice replaces the danger panel. */
    val keyVariant: LlmKeyVariant?,
)

internal fun TutorSession.examKind(): ExamKind? =
    when (mode) {
        TutorSessionMode.Diagnostic -> ExamKind.Diagnosis
        TutorSessionMode.Assessment ->
            if (assessmentKind == AssessmentKind.Final) ExamKind.FinalCheck else ExamKind.BranchCheck
        else -> null
    }

/** True for a session that is over: it must leave the state. */
internal val TutorSession.isClosed: Boolean
    get() = status == TutorSessionStatus.Finished || status == TutorSessionStatus.Abandoned

/** The exam view of [state], or null when there is no open exam session. */
internal fun examSessionUi(state: ChatUiState): ExamSessionUi? {
    val session = state.session?.takeIf { it.isOpenExam } ?: return null
    val kind = session.examKind() ?: return null
    val job: TopicJob? = state.preparationJob
    val preparing = session.status == TutorSessionStatus.Preparing
    val failed = preparing && job?.status == JobStatus.Failed
    val status =
        when {
            failed -> ExamStatus.PreparingFailed
            preparing -> ExamStatus.Preparing
            else -> ExamStatus.Active
        }
    return ExamSessionUi(
        sessionId = session.id,
        kind = kind,
        status = status,
        abandoning = state.abandoning,
        retrying = state.examRetrying,
        composerDisabled = preparing,
        showFirstTurnHint =
            status == ExamStatus.Active &&
                state.load == ChatLoad.Ready &&
                state.messages.none { it.sessionId == session.id },
        keyVariant = if (failed) state.examKeyVariant ?: job?.error?.code.llmKeyVariantOfCode() else null,
    )
}
