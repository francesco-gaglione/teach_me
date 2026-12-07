package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.teachme.core.model.BranchStatus
import com.teachme.core.model.LoadError
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.SkillStructure
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A fresh decomposition: nothing measured yet, so no level on any skill. */
internal fun sampleProposal(): SkillMap =
    sampleMap(
        listOf(
            sampleBranch(
                "fundamentals",
                "Fondamenti del linguaggio",
                0,
                BranchStatus.NotStarted,
                listOf(
                    sampleSkill("own", "Ownership e borrowing", "fundamentals"),
                    sampleSkill("ref", "Borrowing e riferimenti", "fundamentals", position = 1),
                ),
            ),
            sampleBranch(
                "types",
                "Tipi e tratti",
                1,
                BranchStatus.NotStarted,
                listOf(sampleSkill("traits", "Tratti", "types")),
            ),
        ),
        status = SkillMapStatus.Proposed,
        version = 7,
    )

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w360dp-h900dp-xxhdpi")
class SkillProposalUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private val h = SkillMapHarness(rule)

    @Test
    fun `the proposal shows its shape first, the first branch open with name and description in full`() {
        h.show(sampleProposal())
        rule.onNodeWithText("Proposta di abilità").assertExists()
        rule.onNodeWithText("Ho scomposto l'argomento in 2 rami e 3 abilità.", substring = true).assertExists()
        rule.onNodeWithText("Dopo la conferma ti porto al prossimo passo.").assertExists()
        rule.onNodeWithText("Fondamenti del linguaggio").assertExists()
        rule.onNodeWithText("2 abilità").assertExists()
        rule.onNodeWithText("Tipi e tratti").assertExists()
        rule.onNodeWithText("Ownership e borrowing").assertExists()
        rule.onNodeWithText("Che cosa significa: Ownership e borrowing.").assertExists()
        // The second branch is closed; an all-zero list shows no level, no percent and no branch status.
        rule.onNodeWithText("Tratti").assertDoesNotExist()
        rule.onNodeWithText("Da valutare con la diagnosi", substring = true).assertDoesNotExist()
        rule.onNodeWithText("0%").assertDoesNotExist()
        rule.onNodeWithContentDescription("Ramo 1: Fondamenti del linguaggio. 2 abilità. Aperto.").assertExists()
        rule.onNodeWithContentDescription("Ramo 2: Tipi e tratti. 1 abilità. Chiuso.").assertExists()
    }

    @Test
    fun `opening the other branch asks to close the open one first`() {
        h.show(sampleProposal())
        rule.onNodeWithText("Tipi e tratti").performScrollTo().performClick()
        assertEquals(listOf("fundamentals" to false, "types" to true), h.toggled)
    }

    @Test
    fun `closing the open branch asks only to close it`() {
        h.show(sampleProposal())
        rule.onNodeWithText("Fondamenti del linguaggio").performClick()
        assertEquals(listOf("fundamentals" to false), h.toggled)
    }

    @Test
    fun `a branch opened by hand shows its skills and the first one stays closed once closed`() {
        h.show(
            sampleProposal(),
            state =
                SkillMapUiState(
                    map = sampleProposal(),
                    loading = false,
                    toggled = mapOf("fundamentals" to false, "types" to true),
                ),
        )
        rule.onNodeWithText("Tratti").assertExists()
        rule.onNodeWithText("Ownership e borrowing").assertDoesNotExist()
    }

    @Test
    fun `a proposal that already carries estimates shows the level line`() {
        val map = sampleProposal()
        val estimated = map.branches[0].skills[0].copy(level = 2, estimated = true)
        h.show(
            map.copy(
                branches =
                    listOf(map.branches[0].copy(skills = listOf(estimated) + map.branches[0].skills.drop(1))) +
                        map.branches.drop(1),
            ),
        )
        rule.onNodeWithText("Circa livello 2", substring = true).assertExists()
    }

    @Test
    fun `confirm asks to confirm and the text button goes to the chat`() {
        h.show(sampleProposal())
        rule.onNodeWithText("Conferma le abilità").assertIsDisplayed().performClick()
        assertEquals(1, h.confirms)
        rule.onNodeWithText("Voglio cambiare qualcosa").performClick()
        assertEquals(1, h.changes)
        assertEquals(1, h.confirms)
    }

    @Test
    fun `while the request runs the button says Confermo and a tap does nothing`() {
        h.show(sampleProposal(), state = SkillMapUiState(map = sampleProposal(), loading = false, confirming = true))
        rule.onNodeWithText("Conferma le abilità").assertDoesNotExist()
        rule.onNodeWithText("Confermo…").performClick()
        assertEquals(0, h.confirms)
        rule.onNodeWithText("Voglio cambiare qualcosa").performClick()
        assertEquals(1, h.changes)
    }

    @Test
    fun `a failed confirmation says so and keeps the button to try again`() {
        h.show(
            sampleProposal(),
            state = SkillMapUiState(map = sampleProposal(), loading = false, confirmError = LoadError.Network),
        )
        rule.onNodeWithText("Non sono riuscito a confermare le abilità").assertExists()
        rule.onNodeWithText("Conferma le abilità").performClick()
        assertEquals(1, h.confirms)
    }

    @Test
    fun `a flat proposal has no branch header and its own sentence`() {
        val flat = sampleProposal().let { it.copy(structure = SkillStructure.Flat, branches = it.branches.take(1)) }
        h.show(flat)
        rule.onNodeWithText("Ho scomposto l'argomento in 2 abilità.", substring = true).assertExists()
        rule.onNodeWithText("Dopo la conferma ti porto al prossimo passo.").assertExists()
        rule.onNodeWithText("Fondamenti del linguaggio").assertDoesNotExist()
        rule.onNodeWithText("Ownership e borrowing").assertExists()
    }
}

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-land-xxhdpi")
class SkillProposalTabletUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private val h = SkillMapHarness(rule)

    @Test
    fun `on the tablet the proposal and the pane sit together and confirm works`() {
        h.show(sampleProposal())
        rule.onNodeWithText("Modalità e obiettivo").assertExists()
        rule.onNodeWithText("Conferma le abilità").performClick()
        assertEquals(1, h.confirms)
        rule.onNodeWithText("Ownership e borrowing").assertExists()
    }
}
