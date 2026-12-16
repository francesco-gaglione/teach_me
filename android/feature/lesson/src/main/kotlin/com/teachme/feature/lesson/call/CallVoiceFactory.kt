package com.teachme.feature.lesson.call

/**
 * Makes the [VoiceConversation] of one call (one instance per call). The ElevenLabs adapter binds it
 * (`@Binds CallVoiceFactory`); while nothing binds it [CallModule] provides an empty `Optional`, so the lesson
 * view model still builds and a call cannot start.
 */
fun interface CallVoiceFactory {
    fun create(): VoiceConversation
}

@dagger.Module
@dagger.hilt.InstallIn(dagger.hilt.components.SingletonComponent::class)
abstract class CallModule {
    @dagger.BindsOptionalOf
    abstract fun optionalVoiceFactory(): CallVoiceFactory
}
