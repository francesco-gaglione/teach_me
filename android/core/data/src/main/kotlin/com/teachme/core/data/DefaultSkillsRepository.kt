package com.teachme.core.data

import com.teachme.core.model.SkillsRepository
import com.teachme.core.network.SkillsApi
import javax.inject.Inject
import javax.inject.Singleton

/** Thin adapter: the skill map has no cache, every call goes to the backend. */
@Singleton
class DefaultSkillsRepository
    @Inject
    constructor(
        private val api: SkillsApi,
    ) : SkillsRepository {
        override suspend fun getSkillMap(topicId: String) = api.getSkillMap(topicId)

        override suspend fun confirm(
            topicId: String,
            version: Int,
        ) = api.confirm(topicId, version)
    }
