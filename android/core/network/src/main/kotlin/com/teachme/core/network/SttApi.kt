package com.teachme.core.network

import com.teachme.core.model.ApiResult
import com.teachme.core.model.DictationMaxSeconds
import com.teachme.core.model.DictationTimeout
import com.teachme.core.model.LocalEngineId
import com.teachme.core.model.SttCapability
import com.teachme.core.model.SttEngine
import com.teachme.core.model.SttTranscript
import io.ktor.client.HttpClient
import io.ktor.client.call.body
import io.ktor.client.plugins.timeout
import io.ktor.client.request.get
import io.ktor.client.request.parameter
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.http.path
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import javax.inject.Inject
import javax.inject.Singleton

@Serializable
internal data class SttEngineDto(
    val id: String,
    val external: Boolean = false,
)

@Serializable
internal data class SttCapabilityDto(
    val available: Boolean = false,
    @SerialName("max_seconds") val maxSeconds: Int = DictationMaxSeconds,
    val engines: List<SttEngineDto>? = null,
    @SerialName("default_engine") val defaultEngine: String? = null,
)

@Serializable
internal data class SttTranscriptDto(
    val text: String = "",
    val language: String? = null,
    val engine: String? = null,
)

/** Raw endpoints of `docs/contracts/stt.md` sections 2 and 3. */
interface SttApi {
    suspend fun getCapability(): ApiResult<SttCapability>

    /**
     * [wav] is the whole WAV file (16 kHz mono PCM16); [language] an ISO 639-1 code or null for automatic detection;
     * [engine] an `id` of `engines`, or null to let the server use its default (no `engine` in the query).
     */
    suspend fun transcribe(
        wav: ByteArray,
        language: String?,
        engine: String?,
    ): ApiResult<SttTranscript>
}

@Singleton
class KtorSttApi
    @Inject
    constructor(
        private val client: HttpClient,
    ) : SttApi {
        override suspend fun getCapability(): ApiResult<SttCapability> =
            apiCall({ client.get { url { path("api", "v1", "stt") } } }) {
                val dto = it.body<SttCapabilityDto>()
                // A server without `engines` (stt.md v1) has the one local engine, when it is available at all.
                val engines =
                    dto.engines?.map { e -> SttEngine(e.id, e.external) }
                        ?: if (dto.available) listOf(SttEngine(LocalEngineId, external = false)) else emptyList()
                val default = dto.defaultEngine ?: engines.firstOrNull()?.id.takeIf { dto.available }
                SttCapability(dto.available, dto.maxSeconds, engines, default)
            }

        override suspend fun transcribe(
            wav: ByteArray,
            language: String?,
            engine: String?,
        ): ApiResult<SttTranscript> =
            apiCall({
                client.post {
                    url { path("api", "v1", "stt", "transcriptions") }
                    if (language != null) parameter("language", language)
                    if (engine != null) parameter("engine", engine)
                    contentType(ContentType("audio", "wav"))
                    setBody(wav)
                    // CPU transcription of a long recording outlasts the 30 s REST default.
                    timeout {
                        requestTimeoutMillis = DictationTimeout.inWholeMilliseconds
                        // The engine sends nothing while it transcribes: OkHttp's default 10 s read
                        // timeout would end long dictations before the request timeout does.
                        socketTimeoutMillis = DictationTimeout.inWholeMilliseconds
                    }
                }
            }) {
                val dto = it.body<SttTranscriptDto>()
                SttTranscript(dto.text, dto.language, dto.engine)
            }
    }
