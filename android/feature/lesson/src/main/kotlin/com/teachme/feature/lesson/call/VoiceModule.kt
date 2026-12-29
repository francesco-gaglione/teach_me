package com.teachme.feature.lesson.call

import android.content.Context
import com.teachme.core.model.AudioRepository
import com.teachme.core.model.LlmKeyMonitor
import com.teachme.core.model.SettingsRepository
import com.teachme.core.model.SttRepository
import com.teachme.core.network.AppVersion
import com.teachme.core.network.UnauthorizedHandler
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import javax.inject.Singleton

/** Binds the [CallVoiceFactory]: a fresh connection, detector, microphone and player for each call. */
@Module
@InstallIn(SingletonComponent::class)
object VoiceModule {
    /** One OkHttp client for every call. */
    @Provides
    @Singleton
    fun provideCallSocketFactory(appVersion: AppVersion): CallSocketFactory =
        OkHttpCallSocketFactory(appVersion = appVersion.value)

    @Provides
    fun provideCallProvidersSource(
        stt: SttRepository,
        audio: AudioRepository,
        llmKey: LlmKeyMonitor,
    ): CallProvidersSource = ServerCallProvidersSource(stt, audio, llmKey)

    @Provides
    fun provideCallVoiceFactory(
        @ApplicationContext context: Context,
        settings: SettingsRepository,
        sockets: CallSocketFactory,
        unauthorized: UnauthorizedHandler,
    ): CallVoiceFactory =
        CallVoiceFactory {
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
            val connection =
                CallConnection(
                    settings,
                    sockets,
                    AndroidCallMicrophone(),
                    ExoTeacherPlayer(context),
                    SilenceEndOfUtteranceDetector(),
                    scope,
                    onUnauthorized = unauthorized::onUnauthorized,
                )
            BackendVoiceConversation(connection, scope)
        }
}
