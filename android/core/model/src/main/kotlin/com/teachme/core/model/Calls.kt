package com.teachme.core.model

import kotlinx.serialization.json.JsonObject
import java.time.Instant

/** `calls.md` section 3.2: the `code` of the 503 that says the call feature is not configured on the server. */
const val CALL_UNAVAILABLE_CODE = "call_unavailable"

/** The longest the conversation id the backend accepts (`calls.md` section 4.1). */
const val CALL_CONVERSATION_ID_MAX_LENGTH = 128

/** Answer of `POST /lessons/{id}/call` (`calls.md` section 3.1). */
data class CallStart(
    val callId: String,
    /** Opaque and short-lived: handed to the voice SDK as received, never parsed, stored or logged. */
    val conversationToken: String,
    /** Opaque: handed to the voice SDK as received; may be empty. */
    val sessionConfig: JsonObject,
    val startedAt: Instant,
    val maxDurationSeconds: Int,
    val minutesUsedThisMonth: Int,
    val monthlyThresholdMinutes: Int,
    val overThreshold: Boolean,
) {
    // The generated one would print the token.
    override fun toString(): String = "CallStart(callId=$callId, maxDurationSeconds=$maxDurationSeconds)"
}

/** Answer of `POST /calls/{id}/end` (`calls.md` section 4.1). */
data class CallEnd(
    val callId: String,
    val durationSeconds: Int,
    val minutesUsedThisMonth: Int,
    val monthlyThresholdMinutes: Int,
    val overThreshold: Boolean,
)

/** Answer of `GET /calls/availability` (`calls.md` section 2.1). */
data class CallAvailability(
    /** False when the feature is not configured on the server: the call control is not offered. */
    val available: Boolean,
    /** Null when [available] is false. */
    val minutesUsedThisMonth: Int?,
    /** Null when [available] is false. */
    val monthlyThresholdMinutes: Int?,
    val overThreshold: Boolean,
    val maxDurationSeconds: Int,
) {
    companion object {
        /** What the app assumes when the answer is missing (offline, error): no call control, no warning. */
        val Unavailable =
            CallAvailability(
                available = false,
                minutesUsedThisMonth = null,
                monthlyThresholdMinutes = null,
                overThreshold = false,
                maxDurationSeconds = DEFAULT_CALL_MAX_DURATION_SECONDS,
            )
    }
}

/** `calls.md` section 2.1: `max_duration_seconds` is always 1800. */
const val DEFAULT_CALL_MAX_DURATION_SECONDS = 1800

/** Endpoints of `docs/contracts/calls.md` sections 2 to 4. */
interface CallsApi {
    /** `calls.md` section 2.1. Never fails because the feature is off: that is `available = false`. */
    suspend fun availability(): ApiResult<CallAvailability>

    /** A 503 [CALL_UNAVAILABLE_CODE] comes back as [ApiFailure.Unexpected] with that `error.code`. */
    suspend fun startCall(lessonId: String): ApiResult<CallStart>

    /** [conversationId] is null when the conversation never opened. Idempotent on the server. */
    suspend fun endCall(
        callId: String,
        conversationId: String?,
    ): ApiResult<CallEnd>
}

/** True when this failure is the 503 `call_unavailable` (the app stops retrying on it). */
val ApiFailure.isCallUnavailable: Boolean
    get() = this is ApiFailure.Unexpected && httpStatus == 503 && error?.code == CALL_UNAVAILABLE_CODE
