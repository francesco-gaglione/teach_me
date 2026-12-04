package com.teachme.core.network

import com.teachme.core.model.ApiResult
import com.teachme.core.model.SkillMap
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
 * without decomposition: it starts the job `skill_backfill` once (so call it only for a ready Topic).
 */
interface SkillsApi {
    suspend fun getSkillMap(topicId: String): ApiResult<SkillMap>

    /** `POST /topics/{id}/skills/confirm`: `409 conflict` when [version] is not the open proposal anymore. */
    suspend fun confirm(
        topicId: String,
        version: Int,
    ): ApiResult<SkillMap>
}

@Singleton
class KtorSkillsApi
    @Inject
    constructor(
        private val client: HttpClient,
    ) : SkillsApi {
        override suspend fun getSkillMap(topicId: String): ApiResult<SkillMap> =
            apiCall({ client.get { url { path("api", "v1", "topics", topicId, "skills") } } }) {
                it.body<SkillMapDto>().toModel()
            }

        override suspend fun confirm(
            topicId: String,
            version: Int,
        ): ApiResult<SkillMap> =
            apiCall({
                client.post {
                    url { path("api", "v1", "topics", topicId, "skills", "confirm") }
                    contentType(ContentType.Application.Json)
                    setBody(ConfirmSkillsRequest(version))
                }
            }) { it.body<SkillMapDto>().toModel() }
    }
