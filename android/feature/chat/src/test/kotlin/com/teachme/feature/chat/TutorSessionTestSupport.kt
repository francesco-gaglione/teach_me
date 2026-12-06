package com.teachme.feature.chat

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AssessmentKind
import com.teachme.core.model.GlossaryTerm
import com.teachme.core.model.JobError
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LearningRecord
import com.teachme.core.model.Lesson
import com.teachme.core.model.LessonInProgress
import com.teachme.core.model.LessonRepository
import com.teachme.core.model.LessonView
import com.teachme.core.model.OpenedTutorSession
import com.teachme.core.model.Page
import com.teachme.core.model.QueuedAttempt
import com.teachme.core.model.SessionOpenedFrom
import com.teachme.core.model.TopicJob
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionRepository
import com.teachme.core.model.TutorSessionStatus
import com.teachme.core.model.UnreachableReason
import java.time.Instant

internal fun session(
    id: String = "s1",
    mode: TutorSessionMode = TutorSessionMode.Diagnostic,
    status: TutorSessionStatus = TutorSessionStatus.Active,
    kind: AssessmentKind? = null,
) = TutorSession(
    id = id,
    topicId = "t1",
    createdAt = Instant.ofEpochSecond(1),
    finishedAt = null,
    mode = mode,
    assessmentKind = kind,
    branchKey = null,
    openedFrom = SessionOpenedFrom.NextStep,
    status = status,
    result = null,
)

internal fun prepJob(
    status: JobStatus = JobStatus.Running,
    id: String = "j1",
    errorCode: String? = null,
) = TopicJob(
    id = id,
    topicId = "t1",
    kind = PREPARATION_JOB_KIND,
    status = status,
    progress = null,
    error = errorCode?.let { JobError(it, "m") },
    result = null,
    attempt = 0,
    createdAt = Instant.ofEpochSecond(1),
    startedAt = null,
    finishedAt = null,
)

internal class FakeTutorSessionRepository : TutorSessionRepository {
    val opened = mutableListOf<SessionOpenedFrom>()
    var currentCalls = 0

    /** When set, the next `current` reads wait for it before answering. */
    var currentGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null
    val abandoned = mutableListOf<String>()
    var open: () -> ApiResult<OpenedTutorSession> = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
    var current: () -> ApiResult<TutorSession?> = { ApiResult.Success(null) }
    var abandon: (
        String,
    ) -> ApiResult<TutorSession> = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }

    override suspend fun open(
        topicId: String,
        openedFrom: SessionOpenedFrom,
    ): ApiResult<OpenedTutorSession> {
        opened += openedFrom
        return open()
    }

    override suspend fun current(topicId: String): ApiResult<TutorSession?> {
        currentCalls++
        currentGate?.await()
        return current()
    }

    override suspend fun abandon(
        topicId: String,
        sessionId: String,
    ): ApiResult<TutorSession> {
        abandoned += sessionId
        return abandon(sessionId)
    }
}

/** Only the two job calls are used by the chat. */
internal class FakeJobsRepository : LessonRepository {
    var list: () -> ApiResult<List<TopicJob>> = { ApiResult.Success(emptyList()) }
    var retry: (String) -> ApiResult<TopicJob> = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
    val retried = mutableListOf<String>()

    override suspend fun listJobs(topicId: String) = list()

    override suspend fun retryJob(
        topicId: String,
        jobId: String,
    ): ApiResult<TopicJob> {
        retried += jobId
        return retry(jobId)
    }

    override suspend fun startGeneration(topicId: String): ApiResult<TopicJob> = error("unused")

    override suspend fun listLessons(
        topicId: String,
        cursor: String?,
    ): ApiResult<Page<Lesson>> = error("unused")

    override suspend fun getLesson(lessonId: String): ApiResult<LessonView> = error("unused")

    override suspend fun lastInProgress(): ApiResult<LessonInProgress?> = error("unused")

    override suspend fun submitAttempts(
        lessonId: String,
        attempts: List<QueuedAttempt>,
    ) = error("unused")

    override suspend fun completeLesson(lessonId: String): ApiResult<TopicJob> = error("unused")

    override suspend fun putHighlights(
        lessonId: String,
        highlights: List<com.teachme.core.model.HighlightRecord>,
    ) = error("unused")

    override suspend fun putStrokes(
        lessonId: String,
        strokes: List<com.teachme.core.model.StrokeRecord>,
    ) = error("unused")

    override suspend fun listGlossary(topicId: String): ApiResult<List<GlossaryTerm>> = error("unused")

    override suspend fun listRecords(topicId: String): ApiResult<List<LearningRecord>> = error("unused")
}
