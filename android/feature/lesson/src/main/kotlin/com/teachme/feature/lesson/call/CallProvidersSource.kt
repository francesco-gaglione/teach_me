package com.teachme.feature.lesson.call

import com.teachme.core.model.ApiResult
import com.teachme.core.model.AudioRepository
import com.teachme.core.model.CallProviders
import com.teachme.core.model.LlmKeyMonitor
import com.teachme.core.model.SttRepository

/** Learns who receives the learner's voice and the lesson in a call, from what the server already tells the app. */
fun interface CallProvidersSource {
    /** Never fails: what cannot be learnt stays null or unknown. */
    suspend fun load(): CallProviders
}

/** Nothing is known: tests and previews. */
object NoCallProviders : CallProvidersSource {
    override suspend fun load() = CallProviders()
}

class ServerCallProvidersSource(
    private val stt: SttRepository,
    private val audio: AudioRepository,
    private val llmKey: LlmKeyMonitor,
) : CallProvidersSource {
    override suspend fun load(): CallProviders {
        // A failed refresh leaves the last known capability.
        stt.refreshCapability()
        val capability = stt.capability.value
        val voices = (audio.getVoices() as? ApiResult.Success)?.value
        return CallProviders(
            // The server's own engine: the call ignores the dictation choice of the device.
            stt = capability?.effectiveEngine(choice = null),
            llm = llmKey.status.value.provider,
            ttsEngineId = voices?.engines?.firstOrNull { it.external }?.id,
        )
    }
}
