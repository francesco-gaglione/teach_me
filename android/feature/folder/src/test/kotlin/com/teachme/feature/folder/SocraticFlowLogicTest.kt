package com.teachme.feature.folder

import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.StepVia
import com.teachme.core.model.TopicState
import com.teachme.core.model.TutoringMode
import com.teachme.feature.lesson.ProgressSection
import com.teachme.feature.lesson.SkillMapEffect
import com.teachme.feature.mission.TopicTab
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SocraticFlowLogicTest {
    @Test
    fun `the next step is read for a ready socratic topic whatever the tab, never otherwise`() {
        assertTrue(isNextStepRead(TopicState.Ready, TutoringMode.Socratic))
        assertFalse(isNextStepRead(TopicState.Ready, TutoringMode.Standard))
        assertFalse(isNextStepRead(TopicState.Ready, null))
        assertFalse(isNextStepRead(TopicState.Researching, TutoringMode.Socratic))
        assertFalse(isNextStepRead(TopicState.MissionProposed, TutoringMode.Socratic))
    }

    @Test
    fun `the toast about the skills is skipped where the card or the map is on screen`() {
        assertTrue(suppressProposalToast(TopicTab.Lessons, ProgressSection.Register, false))
        assertTrue(suppressProposalToast(TopicTab.Progress, ProgressSection.Map, false))
        assertTrue(suppressProposalToast(TopicTab.Chat, ProgressSection.Map, true))
    }

    @Test
    fun `the toast shows in a tab with neither, and in the chat when the pointer is out of view`() {
        assertFalse(suppressProposalToast(TopicTab.Resources, ProgressSection.Map, true))
        assertFalse(suppressProposalToast(TopicTab.Mission, ProgressSection.Map, true))
        assertFalse(suppressProposalToast(TopicTab.Chat, ProgressSection.Map, false))
        assertFalse(suppressProposalToast(TopicTab.Progress, ProgressSection.Register, false))
        assertEquals(false, suppressProposalToast(TopicTab.Progress, ProgressSection.Glossary, false))
    }

    @Test
    fun `confirming on the map switches to Lezioni and shows the plain toast`() {
        val landing = confirmLanding(SkillMapEffect.Confirmed(stillOnMap = true), methodSheetWillOpen = false)
        assertEquals(ConfirmLanding(true, ConfirmToast.Confirmed), landing)
    }

    @Test
    fun `when the method sheet opens over Lezioni the toast is skipped`() {
        val landing = confirmLanding(SkillMapEffect.Confirmed(stillOnMap = true), methodSheetWillOpen = true)
        assertEquals(ConfirmLanding(true, null), landing)
    }

    @Test
    fun `confirming after leaving the map never switches and offers the next step in a toast`() {
        val landing = confirmLanding(SkillMapEffect.Confirmed(stillOnMap = false), methodSheetWillOpen = true)
        assertEquals(ConfirmLanding(false, ConfirmToast.ConfirmedGoNext), landing)
    }

    @Test
    fun `already confirmed on another device never switches`() {
        val landing = confirmLanding(SkillMapEffect.AlreadyConfirmed, methodSheetWillOpen = false)
        assertEquals(ConfirmLanding(false, ConfirmToast.AlreadyConfirmedGoNext), landing)
    }

    @Test
    fun `a changed proposal has no landing`() {
        assertEquals(null, confirmLanding(SkillMapEffect.ProposalChanged, methodSheetWillOpen = false))
    }

    @Test
    fun `the method sheet opens only on Lezioni with no settings page and no sheet open`() {
        assertTrue(methodIntroCanOpen(TopicTab.Lessons, settingsOpen = false, introOpen = false))
        assertFalse(methodIntroCanOpen(TopicTab.Chat, settingsOpen = false, introOpen = false))
        assertFalse(methodIntroCanOpen(TopicTab.Progress, settingsOpen = false, introOpen = false))
        assertFalse(methodIntroCanOpen(TopicTab.Lessons, settingsOpen = true, introOpen = false))
        assertFalse(methodIntroCanOpen(TopicTab.Lessons, settingsOpen = false, introOpen = true))
    }

    @Test
    fun `the sheet is flat as soon as the map, the card or a main branch key says so`() {
        assertFalse(methodSheetFlat(false, false, null))
        assertFalse(methodSheetFlat(false, false, diagnostic))
        assertTrue(methodSheetFlat(true, false, null))
        assertTrue(methodSheetFlat(false, true, diagnostic))
        assertTrue(methodSheetFlat(false, false, diagnostic.copy(branchKey = "main")))
    }

    private fun due(
        step: NextStep?,
        tab: TopicTab = TopicTab.Lessons,
        socratic: Boolean = true,
        blocked: Boolean = false,
    ) = methodSheetFallbackDue(tab, socratic, step, blocked)

    private val diagnostic =
        NextStep(
            NextStepKind.Diagnostic,
            NextStepReason.BranchStart,
            "b",
            null,
            null,
            null,
            null,
            listOf(StepVia.Chat),
            null,
        )

    @Test
    fun `the fallback trigger fires for a real card on Lezioni and not for the waiting or the confirm card`() {
        assertTrue(due(diagnostic))
        assertFalse(
            due(
                NextStep(
                    NextStepKind.Wait,
                    NextStepReason.SkillsGenerating,
                    null,
                    null,
                    "j",
                    null,
                    null,
                    emptyList(),
                    null,
                ),
            ),
        )
        assertFalse(
            due(
                NextStep(
                    NextStepKind.ConfirmSkills,
                    NextStepReason.SkillsToConfirm,
                    null,
                    null,
                    null,
                    null,
                    null,
                    emptyList(),
                    null,
                ),
            ),
        )
        assertFalse(due(null))
    }

    @Test
    fun `the fallback trigger waits for Lezioni, for socratic mode and for every other sheet to close`() {
        assertFalse(due(diagnostic, tab = TopicTab.Chat))
        assertFalse(due(diagnostic, tab = TopicTab.Progress))
        assertFalse(due(diagnostic, socratic = false))
        assertFalse(due(diagnostic, blocked = true))
    }

    @Test
    fun `the landing is the map only on the progress tab with the map section`() {
        assertTrue(isOnMap(TopicTab.Progress, ProgressSection.Map))
        assertFalse(isOnMap(TopicTab.Progress, ProgressSection.Register))
        assertFalse(isOnMap(TopicTab.Lessons, ProgressSection.Map))
        assertFalse(isOnMap(TopicTab.Chat, ProgressSection.Map))
    }

    @Test
    fun `a learner who left the map during the claim is not moved, they get the go-next toast`() {
        val landing =
            confirmLanding(SkillMapEffect.Confirmed(stillOnMap = true), methodSheetWillOpen = false, stillOnMap = false)
        assertEquals(ConfirmLanding(false, ConfirmToast.ConfirmedGoNext), landing)
    }
}
