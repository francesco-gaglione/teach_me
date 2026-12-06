package com.teachme.feature.lesson

import com.teachme.core.model.ApiResult
import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.NextStepRepository
import com.teachme.core.model.SessionOpenedFrom
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillsRepository
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionStatus
import java.time.Instant

internal val BOTH_WAYS = listOf(StepVia.Chat, StepVia.Lesson)

internal fun step(
    kind: NextStepKind,
    reason: NextStepReason,
    via: List<StepVia> = emptyList(),
    defaultVia: StepVia? = null,
    branchKey: String? = "fundamentals",
    lessonId: String? = null,
    jobId: String? = null,
    dueCount: Int? = null,
    availableAt: Instant? = null,
) = NextStep(kind, reason, branchKey, lessonId, jobId, availableAt, dueCount, via, defaultVia)

internal fun diagnostic(
    defaultVia: StepVia? = null,
    lessonId: String? = null,
) = step(NextStepKind.Diagnostic, NextStepReason.BranchStart, BOTH_WAYS, defaultVia, lessonId = lessonId)

internal fun chatSession() =
    TutorSession(
        id = "S1",
        topicId = "T1",
        createdAt = Instant.EPOCH,
        finishedAt = null,
        mode = TutorSessionMode.Diagnostic,
        assessmentKind = null,
        branchKey = null,
        openedFrom = SessionOpenedFrom.NextStep,
        status = TutorSessionStatus.Active,
        result = null,
    )

internal fun lessonStep(lessonId: String? = null) =
    step(NextStepKind.Lesson, NextStepReason.SkillsBelowTarget, listOf(StepVia.Lesson), lessonId = lessonId)

internal class FakeNextSteps : NextStepRepository {
    var next: ApiResult<NextStep> = ApiResult.Success(diagnostic())
    var started: ApiResult<StartedStep> = ApiResult.Success(StartedStep.Chat(chatSession()))
    var gets = 0

    /** Every `start`: kind, branch and way, as sent. */
    val starts = mutableListOf<Triple<NextStepKind, String?, StepVia>>()

    override suspend fun getNextStep(topicId: String): ApiResult<NextStep> {
        gets++
        return next
    }

    override suspend fun start(
        topicId: String,
        kind: NextStepKind,
        branchKey: String?,
        via: StepVia,
    ): ApiResult<StartedStep> {
        starts += Triple(kind, branchKey, via)
        return started
    }
}

internal class FakeMapSkills(
    var map: ApiResult<SkillMap> = ApiResult.Success(sampleTreeMap()),
) : SkillsRepository {
    override suspend fun getSkillMap(topicId: String) = map

    override suspend fun confirm(
        topicId: String,
        version: Int,
    ) = map
}
