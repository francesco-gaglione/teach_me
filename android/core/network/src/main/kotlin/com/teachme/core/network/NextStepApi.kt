package com.teachme.core.network

import com.teachme.core.model.ApiResult
import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia
import io.ktor.client.HttpClient
import io.ktor.client.call.body
import io.ktor.client.request.get
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.http.path
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Raw endpoints of `docs/contracts/skills.md` section 10. The `GET` has an intended side effect on a `ready` Topic
 * without decomposition (it starts `skill_backfill`), so call it only for a ready Topic.
 */
interface NextStepApi {
    suspend fun getNextStep(topicId: String): ApiResult<NextStep>

    suspend fun start(
        topicId: String,
        kind: NextStepKind,
        branchKey: String?,
        via: StepVia,
    ): ApiResult<StartedStep>
}

/** The `409` codes of the guided flow (skills.md section 11), kept as [com.teachme.core.model.ApiFailure.Unexpected]. */
private val NEXT_STEP_CODES =
    setOf(
        "not_next_step",
        "session_active",
        "skills_not_confirmed",
        "attempt_pending",
        "assessment_locked",
        "no_active_skills",
    )

@Singleton
class KtorNextStepApi
    @Inject
    constructor(
        private val client: HttpClient,
    ) : NextStepApi {
        override suspend fun getNextStep(topicId: String): ApiResult<NextStep> =
            apiCall({ client.get { url { path("api", "v1", "topics", topicId, "next-step") } } }, NEXT_STEP_CODES) {
                it.body<NextStepDto>().toModel()
            }

        override suspend fun start(
            topicId: String,
            kind: NextStepKind,
            branchKey: String?,
            via: StepVia,
        ): ApiResult<StartedStep> =
            apiCall({
                client.post {
                    url { path("api", "v1", "topics", topicId, "next-step", "start") }
                    contentType(ContentType.Application.Json)
                    setBody(StartStepRequest(kind.wire.orEmpty(), branchKey, via.wire))
                }
            }, NEXT_STEP_CODES) { it.body<StartStepResponseDto>().toModel() }
    }
