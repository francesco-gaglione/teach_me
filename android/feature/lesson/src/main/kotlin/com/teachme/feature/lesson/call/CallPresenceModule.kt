package com.teachme.feature.lesson.call

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent

/** Binds the foreground service of the call as the [CallPresence]. */
@Module
@InstallIn(SingletonComponent::class)
abstract class CallPresenceModule {
    @Binds
    abstract fun bindCallPresence(impl: AndroidCallPresence): CallPresence
}
