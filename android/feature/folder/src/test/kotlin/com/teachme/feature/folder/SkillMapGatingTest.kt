package com.teachme.feature.folder

import com.teachme.core.model.TopicState
import com.teachme.feature.lesson.ProgressSection
import com.teachme.feature.mission.TopicTab
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SkillMapGatingTest {
    @Test
    fun `the map is read only on Cosa sai, voice Mappa, for a ready Topic`() {
        assertTrue(isSkillMapVisible(TopicTab.Progress, TopicState.Ready, ProgressSection.Map))
        assertFalse(isSkillMapVisible(TopicTab.Progress, TopicState.Ready, ProgressSection.Register))
        assertFalse(isSkillMapVisible(TopicTab.Progress, TopicState.Ready, ProgressSection.Glossary))
        assertFalse(isSkillMapVisible(TopicTab.Progress, TopicState.Researching, ProgressSection.Map))
        assertFalse(isSkillMapVisible(TopicTab.Progress, TopicState.Unknown, ProgressSection.Map))
        assertFalse(isSkillMapVisible(TopicTab.Lessons, TopicState.Ready, ProgressSection.Map))
        assertFalse(isSkillMapVisible(TopicTab.Chat, TopicState.Ready, ProgressSection.Map))
    }
}
