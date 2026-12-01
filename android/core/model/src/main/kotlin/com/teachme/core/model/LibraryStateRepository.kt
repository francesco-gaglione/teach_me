package com.teachme.core.model

/** Small UI state that must survive an app restart (not a user setting). */
interface LibraryStateRepository {
    /** Id of the folder selected the last time the list-detail layout was used, if any. */
    suspend fun lastFolderId(): String?

    suspend fun setLastFolderId(id: String?)

    /** Whether the introduction to the Socratic method was ever opened for this Topic (topic-settings.md section 5). */
    suspend fun methodIntroSeen(topicId: String): Boolean

    /** Marks the introduction as seen and returns true only if it was not: one atomic step, so only one caller wins. */
    suspend fun claimMethodIntro(topicId: String): Boolean

    /** Set when the introduction opens, so that a crash or a kill never opens it again by itself. */
    suspend fun markMethodIntroSeen(topicId: String)
}
