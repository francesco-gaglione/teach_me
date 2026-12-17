package com.teachme.core.network

import com.teachme.core.model.ApiResult
import com.teachme.core.model.CallAvailability
import com.teachme.core.model.CallEnd
import com.teachme.core.model.CallStart
import com.teachme.core.model.CallsApi
import com.teachme.core.model.DEFAULT_CALL_MAX_DURATION_SECONDS
import io.ktor.client.HttpClient
import io.ktor.client.call.body
import io.ktor.client.request.get
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.http.path
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.time.Instant
import javax.inject.Inject
import javax.inject.Singleton

@Serializable
internal data class CallStartDto(
    @SerialName("call_id") val callId: String,
    @SerialName("conversation_token") val conversationToken: String,
    @SerialName("session_config") val sessionConfig: JsonObject = JsonObject(emptyMap()),
    @SerialName("started_at") val startedAt: String,
    @SerialName("max_duration_seconds") val maxDurationSeconds: Int,
    @SerialName("minutes_used_this_month") val minutesUsedThisMonth: Int = 0,
    @SerialName("monthly_threshold_minutes") val monthlyThresholdMinutes: Int = 0,
    @SerialName("over_threshold") val overThreshold: Boolean = false,
) {
    // The generated one would print the token.
    override fun toString(): String = "CallStartDto(callId=$callId)"
}

@Serializable
internal data class CallAvailabilityDto(
    val available: Boolean,
    @SerialName("minutes_used_this_month") val minutesUsedThisMonth: Int? = null,
    @SerialName("monthly_threshold_minutes") val monthlyThresholdMinutes: Int? = null,
    @SerialName("over_threshold") val overThreshold: Boolean = false,
    @SerialName("max_duration_seconds") val maxDurationSeconds: Int = DEFAULT_CALL_MAX_DURATION_SECONDS,
)

@Serializable
internal data class CallEndDto(
    @SerialName("call_id") val callId: String,
    @SerialName("duration_seconds") val durationSeconds: Int,
    @SerialName("minutes_used_this_month") val minutesUsedThisMonth: Int = 0,
    @SerialName("monthly_threshold_minutes") val monthlyThresholdMinutes: Int = 0,
    @SerialName("over_threshold") val overThreshold: Boolean = false,
)

@Singleton
class KtorCallsApi
    @Inject
    constructor(
        private val client: HttpClient,
    ) : CallsApi {
        override suspend fun availability(): ApiResult<CallAvailability> =
            apiCall({ client.get { url { path("api", "v1", "calls", "availability") } } }) {
                val dto = it.body<CallAvailabilityDto>()
                CallAvailability(
                    available = dto.available,
                    minutesUsedThisMonth = dto.minutesUsedThisMonth,
                    monthlyThresholdMinutes = dto.monthlyThresholdMinutes,
                    overThreshold = dto.overThreshold,
                    maxDurationSeconds = dto.maxDurationSeconds,
                )
            }

        override suspend fun startCall(lessonId: String): ApiResult<CallStart> =
            apiCall({ client.post { url { path("api", "v1", "lessons", lessonId, "call") } } }) {
                val dto = it.body<CallStartDto>()
                CallStart(
                    callId = dto.callId,
                    conversationToken = dto.conversationToken,
                    sessionConfig = dto.sessionConfig,
                    startedAt = Instant.parse(dto.startedAt),
                    maxDurationSeconds = dto.maxDurationSeconds,
                    minutesUsedThisMonth = dto.minutesUsedThisMonth,
                    monthlyThresholdMinutes = dto.monthlyThresholdMinutes,
                    overThreshold = dto.overThreshold,
                )
            }

        override suspend fun endCall(
            callId: String,
            conversationId: String?,
        ): ApiResult<CallEnd> =
            apiCall({
                client.post {
                    url { path("api", "v1", "calls", callId, "end") }
                    contentType(ContentType.Application.Json)
                    // `conversation_id` is required: an explicit null when the conversation never opened.
                    setBody(JsonObject(mapOf("conversation_id" to (conversationId?.let(::JsonPrimitive) ?: JsonNull))))
                }
            }) {
                val dto = it.body<CallEndDto>()
                CallEnd(
                    callId = dto.callId,
                    durationSeconds = dto.durationSeconds,
                    minutesUsedThisMonth = dto.minutesUsedThisMonth,
                    monthlyThresholdMinutes = dto.monthlyThresholdMinutes,
                    overThreshold = dto.overThreshold,
                )
            }
    }
