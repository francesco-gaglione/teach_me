package com.teachme.core.data

import com.teachme.core.model.SessionOpenedFrom
import com.teachme.core.model.TutorSessionRepository
import com.teachme.core.network.TutorSessionApi
import javax.inject.Inject
import javax.inject.Singleton

/** Thin adapter: sessions are never cached, the backend is the only source. */
@Singleton
class DefaultTutorSessionRepository
    @Inject
    constructor(
        private val api: TutorSessionApi,
    ) : TutorSessionRepository {
        override suspend fun open(
            topicId: String,
            openedFrom: SessionOpenedFrom,
        ) = api.open(topicId, openedFrom)

        override suspend fun current(topicId: String) = api.current(topicId)

        override suspend fun abandon(
            topicId: String,
            sessionId: String,
        ) = api.abandon(topicId, sessionId)
    }
