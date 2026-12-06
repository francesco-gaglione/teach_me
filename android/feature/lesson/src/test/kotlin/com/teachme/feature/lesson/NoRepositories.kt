package com.teachme.feature.lesson

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepRepository
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillsRepository
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia

/** A [SkillsRepository] for tests that do not read the skills: it never has a map. */
internal object NoSkillsRepository : SkillsRepository {
    override suspend fun getSkillMap(topicId: String): ApiResult<SkillMap> = ApiResult.Failure(ApiFailure.NotFound)

    override suspend fun confirm(
        topicId: String,
        version: Int,
    ): ApiResult<SkillMap> = ApiResult.Failure(ApiFailure.NotFound)
}

/** A [NextStepRepository] for tests that do not read the next step. */
internal object NoNextStepRepository : NextStepRepository {
    override suspend fun getNextStep(topicId: String): ApiResult<NextStep> = ApiResult.Failure(ApiFailure.NotFound)

    override suspend fun start(
        topicId: String,
        kind: NextStepKind,
        branchKey: String?,
        via: StepVia,
    ): ApiResult<StartedStep> = ApiResult.Failure(ApiFailure.NotFound)
}
