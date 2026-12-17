package com.teachme.core.network

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.BackendSettings
import com.teachme.core.model.SettingsRepository
import com.teachme.core.model.isCallUnavailable
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.client.engine.mock.toByteArray
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.http.headersOf
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException

class KtorCallsApiTest {
    private val json = headersOf(HttpHeaders.ContentType, "application/json")

    private class FakeSettings : SettingsRepository {
        private val state = MutableStateFlow(BackendSettings("http://10.0.2.2:8080", "secret-token"))
        override val settings: Flow<BackendSettings> = state

        override suspend fun current() = state.value

        override suspend fun update(settings: BackendSettings) {
            state.value = settings
        }
    }

    private val startBody =
        """{"call_id":"c1","conversation_token":"tok","session_config":{"a":{"b":[1,2]}},""" +
            """"started_at":"2026-12-16T18:02:11.204Z","max_duration_seconds":1800,"minutes_used_this_month":42,""" +
            """"monthly_threshold_minutes":120,"over_threshold":true}"""

    private fun api(
        body: String,
        status: HttpStatusCode = HttpStatusCode.OK,
        seen: MutableList<String> = mutableListOf(),
        fail: Boolean = false,
    ) = KtorCallsApi(
        createBackendHttpClient(
            MockEngine { request ->
                if (fail) throw IOException("down")
                seen += "${request.method.value} ${request.url.encodedPath} ${String(request.body.toByteArray())}"
                respond(body, status, json)
            },
            FakeSettings(),
            AppVersion("0.1.0"),
        ),
    )

    @Test
    fun startCallParsesAndKeepsSessionConfigOpaque() =
        runBlocking {
            val seen = mutableListOf<String>()
            val r = api(startBody, seen = seen).startCall("L1") as ApiResult.Success
            assertEquals("POST /api/v1/lessons/L1/call ", seen.single())
            assertEquals("c1", r.value.callId)
            assertEquals("tok", r.value.conversationToken)
            assertEquals("""{"a":{"b":[1,2]}}""", r.value.sessionConfig.toString())
            assertEquals(1800, r.value.maxDurationSeconds)
            assertEquals(120, r.value.monthlyThresholdMinutes)
            assertTrue(r.value.overThreshold)
            assertFalse(r.value.toString().contains("tok"))
        }

    @Test
    fun startCallUnavailableIsRecognised() =
        runBlocking {
            val r =
                api("""{"error":{"code":"call_unavailable","message":"x"}}""", HttpStatusCode.ServiceUnavailable)
                    .startCall("L1") as ApiResult.Failure
            assertTrue(r.failure.isCallUnavailable)
        }

    @Test
    fun availabilityParses() =
        runBlocking {
            val seen = mutableListOf<String>()
            val body =
                """{"available":true,"minutes_used_this_month":42,"monthly_threshold_minutes":120,""" +
                    """"over_threshold":true,"max_duration_seconds":1800}"""
            val r = api(body, seen = seen).availability() as ApiResult.Success
            assertEquals("GET /api/v1/calls/availability ", seen.single())
            assertTrue(r.value.available)
            assertEquals(42, r.value.minutesUsedThisMonth)
            assertEquals(120, r.value.monthlyThresholdMinutes)
            assertTrue(r.value.overThreshold)
            assertEquals(1800, r.value.maxDurationSeconds)
        }

    @Test
    fun availabilityOffHasNullCounters() =
        runBlocking {
            val body =
                """{"available":false,"minutes_used_this_month":null,"monthly_threshold_minutes":null,""" +
                    """"over_threshold":false,"max_duration_seconds":1800}"""
            val r = api(body).availability() as ApiResult.Success
            assertFalse(r.value.available)
            assertEquals(null, r.value.minutesUsedThisMonth)
            assertEquals(null, r.value.monthlyThresholdMinutes)
            assertFalse(r.value.overThreshold)
        }

    @Test
    fun availabilityNetworkError() =
        runBlocking {
            assertTrue(api("", fail = true).availability() is ApiResult.Failure)
        }

    @Test
    fun startCallNetworkError() =
        runBlocking {
            val r = api("", fail = true).startCall("L1") as ApiResult.Failure
            assertTrue(r.failure is ApiFailure.Network || r.failure is ApiFailure.Unexpected)
            assertFalse(r.failure.isCallUnavailable)
        }

    @Test
    fun endCallSendsExplicitNullConversationId() =
        runBlocking {
            val seen = mutableListOf<String>()
            val body =
                """{"call_id":"c1","duration_seconds":734,"minutes_used_this_month":55,""" +
                    """"monthly_threshold_minutes":120,"over_threshold":false}"""
            val a = api(body, seen = seen)
            val r = a.endCall("c1", null) as ApiResult.Success
            a.endCall("c1", "conv_abc123")
            assertEquals("""POST /api/v1/calls/c1/end {"conversation_id":null}""", seen[0])
            assertEquals("""POST /api/v1/calls/c1/end {"conversation_id":"conv_abc123"}""", seen[1])
            assertEquals(734, r.value.durationSeconds)
            assertEquals(55, r.value.minutesUsedThisMonth)
        }

    @Test
    fun endCallValidationFailure() =
        runBlocking {
            val r =
                api("""{"error":{"code":"validation_failed","message":"x"}}""", HttpStatusCode.UnprocessableEntity)
                    .endCall("c1", "") as ApiResult.Failure
            assertTrue(r.failure is ApiFailure.Validation)
        }
}
