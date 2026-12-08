package com.teachme.core.network

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.BackendSettings
import com.teachme.core.model.DictationTimeout
import com.teachme.core.model.SettingsRepository
import com.teachme.core.model.SttEngine
import com.teachme.core.model.SttError
import com.teachme.core.model.UnreachableReason
import com.teachme.core.model.sttError
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.client.engine.mock.toByteArray
import io.ktor.client.plugins.HttpTimeoutCapability
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.http.headersOf
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException

class KtorSttApiTest {
    private val json = headersOf(HttpHeaders.ContentType, "application/json")

    private class FakeSettings : SettingsRepository {
        private val state = MutableStateFlow(BackendSettings("http://10.0.2.2:8080", "secret-token"))
        override val settings: Flow<BackendSettings> = state

        override suspend fun current() = state.value

        override suspend fun update(settings: BackendSettings) {
            state.value = settings
        }
    }

    private class Seen(
        val line: String,
        val contentType: String?,
        val body: ByteArray,
    )

    private fun api(
        body: String,
        status: HttpStatusCode = HttpStatusCode.OK,
        seen: MutableList<Seen> = mutableListOf(),
    ) = KtorSttApi(
        createBackendHttpClient(
            MockEngine { request ->
                seen +=
                    Seen(
                        "${request.method.value} ${request.url.encodedPath}?${request.url.encodedQuery} " +
                            "${request.headers[HttpHeaders.Authorization]}",
                        request.body.contentType?.toString(),
                        request.body.toByteArray(),
                    )
                respond(body, status, json)
            },
            FakeSettings(),
            AppVersion("0.1.0"),
        ),
    )

    private fun failureOf(
        code: String,
        status: HttpStatusCode,
    ): ApiFailure {
        val result =
            runBlocking {
                api(
                    """{"error":{"code":"$code","message":"x"}}""",
                    status,
                ).transcribe(byteArrayOf(1), null, null)
            }
        return (result as ApiResult.Failure).failure
    }

    @Test
    fun capabilityIsParsed() =
        runBlocking {
            val seen = mutableListOf<Seen>()
            val result = api("""{"available":true,"max_seconds":120}""", seen = seen).getCapability()
            assertEquals("GET /api/v1/stt? Bearer secret-token", seen.single().line)
            val capability = (result as ApiResult.Success).value
            assertTrue(capability.available)
            assertEquals(120, capability.maxSeconds)
        }

    @Test
    fun transcribeCarriesTheLongTranscriptionTimeoutAndCapabilityKeepsTheDefault() =
        runBlocking {
            val timeouts = mutableListOf<Long?>()
            val client =
                createBackendHttpClient(
                    MockEngine { request ->
                        timeouts += request.getCapabilityOrNull(HttpTimeoutCapability)?.requestTimeoutMillis
                        respond("""{"text":"x","language":null,"available":true}""", HttpStatusCode.OK, json)
                    },
                    FakeSettings(),
                    AppVersion("0.1.0"),
                )
            KtorSttApi(client).getCapability()
            KtorSttApi(client).transcribe(byteArrayOf(1), null, null)
            assertEquals(30_000L, timeouts[0])
            assertEquals(DictationTimeout.inWholeMilliseconds, timeouts[1])
            assertEquals(150_000L, timeouts[1])
        }

    @Test
    fun capabilityOff() =
        runBlocking {
            val result = api("""{"available":false,"max_seconds":120}""").getCapability()
            assertEquals(false, (result as ApiResult.Success).value.available)
        }

    @Test
    fun transcribeSendsTheWavAsRawBodyWithTheLanguage() =
        runBlocking {
            val seen = mutableListOf<Seen>()
            val wav = byteArrayOf(82, 73, 70, 70, 1, 2, 3)
            val result = api("""{"text":"Ciao a tutti","language":"it"}""", seen = seen).transcribe(wav, "it", null)
            val request = seen.single()
            assertEquals("POST /api/v1/stt/transcriptions?language=it Bearer secret-token", request.line)
            assertEquals("audio/wav", request.contentType)
            assertArrayEquals(wav, request.body)
            val transcript = (result as ApiResult.Success).value
            assertEquals("Ciao a tutti", transcript.text)
            assertEquals("it", transcript.language)
        }

    @Test
    fun transcribeWithoutLanguageSendsNoQuery() =
        runBlocking {
            val seen = mutableListOf<Seen>()
            val result = api("""{"text":"","language":null}""", seen = seen).transcribe(byteArrayOf(1), null, null)
            assertEquals("POST /api/v1/stt/transcriptions? Bearer secret-token", seen.single().line)
            assertEquals("", (result as ApiResult.Success).value.text)
        }

    @Test
    fun sttUnavailableIsTyped() {
        val failure = failureOf("stt_unavailable", HttpStatusCode.ServiceUnavailable)
        assertEquals(SttError.Unavailable, failure.sttError)
        assertEquals(503, (failure as ApiFailure.Unexpected).httpStatus)
    }

    @Test
    fun payloadTooLargeIsTyped() =
        assertEquals(SttError.PayloadTooLarge, failureOf("payload_too_large", HttpStatusCode.PayloadTooLarge).sttError)

    @Test
    fun invalidAudioIsTyped() =
        assertEquals(SttError.InvalidAudio, failureOf("invalid_audio", HttpStatusCode.BadRequest).sttError)

    @Test
    fun invalidLanguageIsTyped() =
        assertEquals(SttError.InvalidLanguage, failureOf("invalid_language", HttpStatusCode.BadRequest).sttError)

    @Test
    fun unauthorizedIsTyped() =
        assertEquals(ApiFailure.Unauthorized, failureOf("unauthorized", HttpStatusCode.Unauthorized))

    @Test
    fun aPlainServerErrorStaysUnexpected() {
        val failure = failureOf("internal", HttpStatusCode.InternalServerError)
        assertTrue(failure is ApiFailure.Unexpected && failure.httpStatus == 500)
        assertNull(failure.sttError)
    }

    @Test
    fun anUnreachableServerIsANetworkFailure() =
        runBlocking {
            val client =
                createBackendHttpClient(MockEngine { throw IOException("down") }, FakeSettings(), AppVersion("0.1.0"))
            val result = KtorSttApi(client).transcribe(byteArrayOf(1), null, null)
            assertEquals(ApiFailure.Network(UnreachableReason.Other), (result as ApiResult.Failure).failure)
        }

    @Test
    fun aSocketTimeoutIsANetworkTimeout() =
        runBlocking {
            val client =
                createBackendHttpClient(
                    MockEngine { throw java.net.SocketTimeoutException("slow") },
                    FakeSettings(),
                    AppVersion("0.1.0"),
                )
            val result = KtorSttApi(client).transcribe(byteArrayOf(1), null, null)
            assertEquals(ApiFailure.Network(UnreachableReason.Timeout), (result as ApiResult.Failure).failure)
        }

    @Test
    fun capabilityWithEnginesIsParsed() =
        runBlocking {
            val body =
                """{"available":true,"max_seconds":120,"engines":[{"id":"local","external":false},""" +
                    """{"id":"elevenlabs","external":true}],"default_engine":"elevenlabs"}"""
            val capability = (api(body).getCapability() as ApiResult.Success).value
            assertEquals(listOf(SttEngine("local", false), SttEngine("elevenlabs", true)), capability.engines)
            assertEquals("elevenlabs", capability.defaultEngine)
        }

    @Test
    fun anOldServerIsASingleLocalEngine() =
        runBlocking {
            val capability =
                (
                    api(
                        """{"available":true,"max_seconds":120}""",
                    ).getCapability() as ApiResult.Success
                ).value
            assertEquals(listOf(SttEngine("local", false)), capability.engines)
            assertEquals("local", capability.defaultEngine)
            assertTrue(capability.hasLocalFallback)
        }

    @Test
    fun anUnavailableServerHasNoEngines() =
        runBlocking {
            val body = """{"available":false,"max_seconds":120,"engines":[],"default_engine":null}"""
            val capability = (api(body).getCapability() as ApiResult.Success).value
            assertTrue(capability.engines.isEmpty())
            assertNull(capability.defaultEngine)
            val old = (api("""{"available":false}""").getCapability() as ApiResult.Success).value
            assertTrue(old.engines.isEmpty())
            assertNull(old.defaultEngine)
        }

    @Test
    fun transcribeSendsTheEngineOnlyWhenGiven() =
        runBlocking {
            val seen = mutableListOf<Seen>()
            val answer = """{"text":"x","language":"it","engine":"local"}"""
            val result = api(answer, seen = seen).transcribe(byteArrayOf(1), "it", "local")
            assertEquals(
                "POST /api/v1/stt/transcriptions?language=it&engine=local Bearer secret-token",
                seen.single().line,
            )
            assertEquals("local", (result as ApiResult.Success).value.engine)
            seen.clear()
            api(answer, seen = seen).transcribe(byteArrayOf(1), null, null)
            assertEquals("POST /api/v1/stt/transcriptions? Bearer secret-token", seen.single().line)
        }

    @Test
    fun theResponseEngineIsNullForOldServers() =
        runBlocking {
            val result = api("""{"text":"x","language":null}""").transcribe(byteArrayOf(1), null, null)
            assertNull((result as ApiResult.Success).value.engine)
        }

    @Test
    fun invalidEngineIsTyped() =
        assertEquals(SttError.InvalidEngine, failureOf("invalid_engine", HttpStatusCode.BadRequest).sttError)
}
