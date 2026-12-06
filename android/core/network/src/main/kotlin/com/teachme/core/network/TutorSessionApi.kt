package com.teachme.core.network

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.OpenedTutorSession
import com.teachme.core.model.SessionOpenedFrom
import com.teachme.core.model.TutorSession
import io.ktor.client.HttpClient
import io.ktor.client.call.body
import io.ktor.client.request.get
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.http.ContentType
import io.ktor.http.HttpStatusCode
import io.ktor.http.contentType
import io.ktor.http.path
import javax.inject.Inject
import javax.inject.Singleton

/** Raw endpoints of `docs/contracts/chat.md` section 6.1. */
interface TutorSessionApi {
    suspend fun open(
        topicId: String,
        openedFrom: SessionOpenedFrom,
    ): ApiResult<OpenedTutorSession>

    /** Success(null) for the `404` of "no open session". */
    suspend fun current(topicId: String): ApiResult<TutorSession?>

    suspend fun abandon(
        topicId: String,
        sessionId: String,
    ): ApiResult<TutorSession>
}

@Singleton
class KtorTutorSessionApi
    @Inject
    constructor(
        private val client: HttpClient,
    ) : TutorSessionApi {
        override suspend fun open(
            topicId: String,
            openedFrom: SessionOpenedFrom,
        ): ApiResult<OpenedTutorSession> =
            apiCall({
                client.post {
                    url { path("api", "v1", "topics", topicId, "tutor-sessions") }
                    contentType(ContentType.Application.Json)
                    setBody(OpenTutorSessionRequest(openedFrom.wire.orEmpty()))
                }
            }) {
                OpenedTutorSession(
                    it.body<TutorSessionDto>().toModel(),
                    created = it.status == HttpStatusCode.Created,
                )
            }

        override suspend fun current(topicId: String): ApiResult<TutorSession?> {
            val result =
                apiCall({ client.get { url { path("api", "v1", "topics", topicId, "tutor-sessions", "current") } } }) {
                    it.body<TutorSessionDto>().toModel()
                }
            return when {
                result is ApiResult.Failure && result.failure == ApiFailure.NotFound ->
                    ApiResult.Success(null, result.serverDate)
                else -> result
            }
        }

        override suspend fun abandon(
            topicId: String,
            sessionId: String,
        ): ApiResult<TutorSession> =
            apiCall({
                client.post { url { path("api", "v1", "topics", topicId, "tutor-sessions", sessionId, "abandon") } }
            }) { it.body<TutorSessionDto>().toModel() }
    }
