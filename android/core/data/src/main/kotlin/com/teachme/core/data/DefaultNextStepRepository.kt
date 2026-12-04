package com.teachme.core.data

import com.teachme.core.model.LlmKeyMonitor
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepRepository
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia
import com.teachme.core.model.observeJob
import com.teachme.core.network.NextStepApi
import javax.inject.Inject
import javax.inject.Singleton

/** Thin adapter: the next step is never cached (the backend is the only source). A job that comes in goes to [llmKey]. */
@Singleton
class DefaultNextStepRepository
    @Inject
    constructor(
        private val api: NextStepApi,
        private val llmKey: LlmKeyMonitor,
    ) : NextStepRepository {
        override suspend fun getNextStep(topicId: String) = api.getNextStep(topicId)

        override suspend fun start(
            topicId: String,
            kind: NextStepKind,
            branchKey: String?,
            via: StepVia,
        ) = api.start(topicId, kind, branchKey, via).alsoOnSuccess { started ->
            if (started is StartedStep.Lesson) llmKey.observeJob(started.job)
        }
    }
