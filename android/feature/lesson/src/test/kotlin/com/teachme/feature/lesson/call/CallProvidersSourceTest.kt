package com.teachme.feature.lesson.call

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AudioManifest
import com.teachme.core.model.AudioRepository
import com.teachme.core.model.CallProviders
import com.teachme.core.model.LlmKeyStatus
import com.teachme.core.model.LlmProvider
import com.teachme.core.model.NoLlmKeyMonitor
import com.teachme.core.model.SttCapability
import com.teachme.core.model.SttEngine
import com.teachme.core.model.SttRepository
import com.teachme.core.model.SttTranscript
import com.teachme.core.model.TtsEngine
import com.teachme.core.model.TtsVoices
import com.teachme.core.model.UnreachableReason
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class CallProvidersSourceTest {
    private val offline = ApiResult.Failure(ApiFailure.Network(UnreachableReason.ConnectionRefused))

    private fun stt(answer: SttCapability?) =
        object : SttRepository {
            override val capability = MutableStateFlow<SttCapability?>(null)

            override suspend fun refreshCapability(): ApiResult<SttCapability> {
                if (answer == null) return offline
                capability.value = answer
                return ApiResult.Success(answer)
            }

            override suspend fun transcribe(
                wav: ByteArray,
                language: String?,
                engine: String?,
            ): ApiResult<SttTranscript> = offline
        }

    private fun audio(answer: ApiResult<TtsVoices>) =
        object : AudioRepository {
            override suspend fun getManifest(lessonId: String): ApiResult<AudioManifest> = offline

            override suspend fun requestAudio(
                lessonId: String,
                blockIds: List<String>,
            ): ApiResult<AudioManifest> = offline

            override suspend fun getVoices() = answer
        }

    private val llm =
        object : com.teachme.core.model.LlmKeyMonitor by NoLlmKeyMonitor {
            override val status = MutableStateFlow(LlmKeyStatus(provider = LlmProvider.Anthropic))
        }

    @Test
    fun `the server's default transcription engine and its remote voice are named`() =
        runTest {
            val local = SttEngine("local", external = false)
            val cloud = SttEngine("elevenlabs", external = true)
            val voices =
                TtsVoices(
                    available = true,
                    defaultVoice = "a",
                    voices = emptyList(),
                    engines = listOf(TtsEngine("local", false, "a"), TtsEngine("elevenlabs", true, "b")),
                )
            val source =
                ServerCallProvidersSource(
                    stt(SttCapability(true, 120, listOf(local, cloud), "elevenlabs")),
                    audio(ApiResult.Success(voices)),
                    llm,
                )
            assertEquals(CallProviders(cloud, LlmProvider.Anthropic, "elevenlabs"), source.load())
        }

    @Test
    fun `what cannot be read stays unknown`() =
        runTest {
            val source = ServerCallProvidersSource(stt(null), audio(offline), llm)
            assertEquals(CallProviders(llm = LlmProvider.Anthropic), source.load())
        }
}
