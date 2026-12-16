package com.teachme.feature.lesson.call

import android.content.Context
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent

/** Binds the ElevenLabs adapter as the [CallVoiceFactory]: a fresh [ElevenLabsVoiceConversation] per call. */
@Module
@InstallIn(SingletonComponent::class)
object VoiceModule {
    @Provides
    fun provideCallVoiceFactory(
        @ApplicationContext context: Context,
    ): CallVoiceFactory = CallVoiceFactory { ElevenLabsVoiceConversation(context) }
}
