package com.teachme.core.model

import java.time.Instant

/** `TutorSession.mode` (chat.md section 6.1). A value this app does not know is [Unknown]. */
enum class TutorSessionMode(
    val wire: String?,
) {
    Interview("interview"),
    Free("free"),
    Diagnostic("diagnostic"),
    Assessment("assessment"),
    Surprise("surprise"),
    Unknown(null),
    ;

    companion object {
        fun fromWire(value: String?): TutorSessionMode =
            entries.firstOrNull { it.wire != null && it.wire == value } ?: Unknown
    }
}

/** `TutorSession.assessment_kind`; null on the session when the wire value is null or not known. */
enum class AssessmentKind(
    val wire: String,
) {
    Branch("branch"),
    Final("final"),
    ;

    companion object {
        fun fromWire(value: String?): AssessmentKind? = entries.firstOrNull { it.wire == value }
    }
}

/** `TutorSession.opened_from`. */
enum class SessionOpenedFrom(
    val wire: String?,
) {
    Topic("topic"),
    AskAgent("ask_agent"),
    TalkToTutor("talk_to_tutor"),
    NextStep("next_step"),
    Unknown(null),
    ;

    companion object {
        fun fromWire(value: String?): SessionOpenedFrom =
            entries.firstOrNull { it.wire != null && it.wire == value } ?: Unknown
    }
}

/** `TutorSession.status`. */
enum class TutorSessionStatus(
    val wire: String?,
) {
    Preparing("preparing"),
    Active("active"),
    Finished("finished"),
    Abandoned("abandoned"),
    Unknown(null),
    ;

    companion object {
        fun fromWire(value: String?): TutorSessionStatus =
            entries.firstOrNull { it.wire != null && it.wire == value } ?: Unknown
    }
}

/** One entry of `result.level_changes`: levels are 0..5 (skills.md section 5). */
data class SessionLevelChange(
    val skillKey: String,
    val from: Int,
    val to: Int,
)

/** `TutorSession.result`; [passed] is null while it is not decided (chat.md section 6.1). */
data class SessionResult(
    val passed: Boolean?,
    val levelChanges: List<SessionLevelChange>,
    val pendingCount: Int,
)

/** A Tutor session of a Topic (chat.md section 6.1). */
data class TutorSession(
    val id: String,
    val topicId: String,
    val createdAt: Instant,
    val finishedAt: Instant?,
    val mode: TutorSessionMode,
    val assessmentKind: AssessmentKind?,
    val branchKey: String?,
    val openedFrom: SessionOpenedFrom,
    val status: TutorSessionStatus,
    val result: SessionResult?,
    /** The `assessment_preparation` job of the session (v1.12); null when it never had one. Never changes. */
    val preparationJobId: String? = null,
) {
    /**
     * True for the session of an exam the chat must show: a diagnostic or assessment still `preparing` or `active`.
     * Surprise, interview and free sessions never count.
     */
    val isOpenExam: Boolean
        get() =
            (mode == TutorSessionMode.Diagnostic || mode == TutorSessionMode.Assessment) &&
                (status == TutorSessionStatus.Preparing || status == TutorSessionStatus.Active)
}

/** Answer of `POST /topics/{id}/tutor-sessions`: [created] is true for `201`, false when an open exam was resumed (`200`). */
data class OpenedTutorSession(
    val session: TutorSession,
    val created: Boolean,
)

/** Tutor sessions of a Topic (chat.md section 6.1). `409` of abandon is [ApiFailure.Conflict], `404` is [ApiFailure.NotFound]. */
interface TutorSessionRepository {
    /** `opened_from` can be topic, ask_agent or talk_to_tutor: `next_step` is refused by the backend (422). */
    suspend fun open(
        topicId: String,
        openedFrom: SessionOpenedFrom,
    ): ApiResult<OpenedTutorSession>

    /** Success(null) when the Topic has no open session (404). */
    suspend fun current(topicId: String): ApiResult<TutorSession?>

    suspend fun abandon(
        topicId: String,
        sessionId: String,
    ): ApiResult<TutorSession>
}
