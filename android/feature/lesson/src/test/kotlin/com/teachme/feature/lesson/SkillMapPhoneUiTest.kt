package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.BranchStatus
import com.teachme.core.model.FinalAssessmentStatus
import com.teachme.core.model.JobStatus
import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.SkillStructure
import com.teachme.core.model.TutoringMode
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w360dp-h900dp-xxhdpi")
class SkillMapPhoneUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private val h = SkillMapHarness(rule)

    @Test
    fun `the map is the first of three voices and shows the served percentage as text`() {
        h.show(sampleFlatMap())
        rule.onNodeWithText("Mappa").assertIsSelected()
        rule.onNodeWithText("Registro").assertExists()
        rule.onNodeWithText("Glossario").assertExists()
        rule.onNodeWithText("62%").assertExists()
        rule.onNodeWithText("Percentuale del tuo obiettivo (livello 4).").assertExists()
        // The percent of the whole topic is text only: no progress role on it.
        rule.onNodeWithContentDescription("62 per cento dell'obiettivo").assertExists()
    }

    @Test
    fun `a flat map lists the skills with level, words and the target mark, without a branch header`() {
        h.show(sampleFlatMap())
        rule.onNodeWithContentDescription("Ownership e borrowing. Livello 3 di 4: sai farlo con aiuto.").assertExists()
        rule.onNodeWithText("Livello 3 · Sai farlo con aiuto", useUnmergedTree = true).assertExists()
        rule.onNodeWithText("Rust").assertDoesNotExist()
        rule.onNodeWithText("Ordine del percorso.").assertDoesNotExist()
    }

    @Test
    fun `a level at the target says so with words, and a level above the target keeps its number`() {
        val map =
            sampleMap(
                listOf(
                    sampleBranch(
                        "main",
                        "Rust",
                        0,
                        BranchStatus.Learning,
                        listOf(
                            sampleSkill("a", "Ownership", level = 4),
                            sampleSkill("b", "Lifetimes", level = 5, position = 1),
                        ),
                    ),
                ),
                structure = SkillStructure.Flat,
            )
        h.show(map)
        rule.onNodeWithText("Livello 4 · Sai farlo da solo · all'obiettivo", useUnmergedTree = true).assertExists()
        rule.onNodeWithText("Livello 5 · Sai insegnarlo · all'obiettivo", useUnmergedTree = true).assertExists()
        rule.onNodeWithContentDescription("Lifetimes. Livello 5: sai insegnarlo. All'obiettivo.").assertExists()
        rule.onNodeWithText("Tutte le abilità sono al livello 4.").assertExists()
    }

    @Test
    fun `branches show the average, the status and the weakest skill, and the first one is open`() {
        h.show(sampleTreeMap())
        rule
            .onNodeWithContentDescription(
                "Ramo 1: Fondamenti del linguaggio. In studio. 62 per cento dell'obiettivo. Da rinforzare: Lifetimes. Aperto.",
            ).assertExists()
        rule
            .onNodeWithContentDescription(
                "Ramo 2: Tipi e tratti. Da iniziare. 0 per cento dell'obiettivo. Da rinforzare: Tratti. Chiuso.",
            ).assertExists()
        rule.onNodeWithText("Da rinforzare: Lifetimes", useUnmergedTree = true).assertExists()
        // The open branch lists its skills; the closed one does not.
        rule.onNodeWithText("Ownership e borrowing").assertExists()
        rule.onNodeWithText("Tratti").assertDoesNotExist()
        rule.onNodeWithText("Ordine del percorso.").assertExists()
    }

    @Test
    fun `tapping a branch header asks to open it`() {
        h.show(sampleTreeMap())
        rule
            .onNodeWithContentDescription(
                "Ramo 2: Tipi e tratti. Da iniziare. 0 per cento dell'obiettivo. Da rinforzare: Tratti. Chiuso.",
            ).performScrollTo()
            .performClick()
        assertEquals(listOf("types" to true), h.toggled)
    }

    @Test
    fun `a branch that is passed or at target does not point at a weakest skill`() {
        val done =
            sampleBranch("a", "Fondamenti", 0, BranchStatus.Passed, listOf(sampleSkill("s", "Tipi", "a", level = 4)))
        h.show(sampleMap(listOf(done, done.copy(key = "b", position = 1, name = "Altro"))))
        rule.onNodeWithText("Da rinforzare", substring = true, useUnmergedTree = true).assertDoesNotExist()
    }

    @Test
    fun `skills to verify are told apart as estimated, not yet placed and gone down`() {
        val map =
            sampleMap(
                listOf(
                    sampleBranch(
                        "main",
                        "Rust",
                        0,
                        BranchStatus.Diagnosing,
                        listOf(
                            sampleSkill("e", "Pattern matching", level = 2, estimated = true),
                            sampleSkill("n", "Macro", level = 0, position = 1),
                            sampleSkill("p", "Traits", level = 2, peak = 3, position = 2),
                        ),
                    ),
                ),
                structure = SkillStructure.Flat,
                completion = SkillCompletion.NeedsRecheck,
            )
        h.show(map)
        rule.onNodeWithText("Circa livello 2 · Riesci a seguirlo", useUnmergedTree = true).assertExists()
        rule.onNodeWithText("Livello stimato: lo confermiamo con la diagnosi.", useUnmergedTree = true).assertExists()
        rule
            .onNodeWithText(
                "I livelli con «circa» sono una stima dalle tue lezioni passate. Una breve diagnosi li conferma.",
            ).assertExists()
        rule.onNodeWithText("Da valutare con la diagnosi", useUnmergedTree = true).assertExists()
        rule.onNodeWithContentDescription("Macro. Da valutare con la diagnosi.").assertExists()
        rule.onNodeWithText("Un tempo eri al livello 3.", useUnmergedTree = true).assertExists()
        rule.onNodeWithText("Da riverificare").assertExists()
    }

    @Test
    fun `opening a skill shows its description and the percent of the target`() {
        h.show(sampleTreeMap())
        rule
            .onNodeWithContentDescription(
                "Borrowing e riferimenti. Livello 2 di 4: riesci a seguirlo. Un tempo eri al livello 3.",
            ).performScrollTo()
            .performClick()
        rule.onNodeWithText("Che cosa significa: Borrowing e riferimenti.").assertExists()
        rule.onNodeWithText("50% dell'obiettivo").assertExists()
    }

    @Test
    fun `on a phone mode and target are a header row and the legend is one button away`() {
        h.show(sampleTreeMap())
        rule.onNodeWithText("Modalità socratica · Obiettivo: livello 4").assertExists()
        rule.onNodeWithText("Modalità e obiettivo").assertDoesNotExist()
        rule.onNodeWithText("Cosa significano i livelli").performScrollTo().performClick()
        rule.onNodeWithText("0 Non lo conosci").assertExists()
        rule.onNodeWithText("4 Sai farlo da solo · obiettivo").assertExists()
    }

    @Test
    fun `the final assessment is one block with its state in words`() {
        h.show(sampleTreeMap())
        rule.onNodeWithText("Verifica finale").assertExists()
        rule
            .onNodeWithText(
                "Si sblocca quando tutte le abilità sono al livello 4. Prima superi la verifica di ogni ramo.",
            ).assertExists()
    }

    @Test
    fun `an available final assessment in socratic mode only points at the next step`() {
        h.show(
            sampleTreeMap().copy(
                finalAssessment = sampleTreeMap().finalAssessment.copy(status = FinalAssessmentStatus.Available),
            ),
        )
        rule.onNodeWithText("Vai al prossimo passo").performScrollTo().performClick()
        assertEquals(1, h.lessons)
    }

    // --- states -----------------------------------------------------------------------------------------------------

    @Test
    fun `before the research the map says when it will exist and nothing is read`() {
        h.show(null, topicReady = false)
        rule.onNodeWithText("La mappa nasce dopo la ricerca").assertIsDisplayed()
    }

    @Test
    fun `a first load shows a skeleton described as the map`() {
        h.show(null)
        rule.onNodeWithContentDescription("Mappa delle abilità").assertExists()
    }

    @Test
    fun `a failed first load is an error with a retry`() {
        h.show(null, state = SkillMapUiState(loading = false, error = com.teachme.core.model.LoadError.Network))
        rule.onNodeWithText("Non riesco a caricare la mappa.").assertExists()
        rule.onNodeWithText("Riprova").performClick()
        assertEquals(1, h.retried)
    }

    @Test
    fun `a map being prepared says so and offers no button`() {
        val map = sampleMap(emptyList(), status = SkillMapStatus.Generating, version = null, jobId = "J1")
        h.show(map)
        rule.onNodeWithText("Sto scomponendo l'argomento in abilità…").assertExists()
        rule.onNodeWithText("Di solito ci vogliono pochi minuti. Puoi lasciare l'app.").assertExists()
        rule.onNodeWithText("Riprova").assertDoesNotExist()
    }

    @Test
    fun `a failed decomposition job offers to retry it`() {
        val map = sampleMap(emptyList(), status = SkillMapStatus.Generating, version = null, jobId = "J1")
        h.show(
            map,
            state =
                SkillMapUiState(
                    map = map,
                    loading = false,
                    job = job("skill_decomposition", JobStatus.Failed, id = "J1"),
                ),
        )
        rule.onNodeWithText("Non sono riuscito a scomporre l'argomento").assertExists()
        rule.onNodeWithText("Riprova").performClick()
        assertEquals(1, h.jobRetried)
    }

    @Test
    fun `regenerating after a mission change keeps the last map under a banner`() {
        val map = sampleTreeMap().copy(status = SkillMapStatus.Generating, version = null, jobId = "J2")
        h.show(map)
        rule.onNodeWithText("Sto aggiornando le abilità dopo il cambio di mission.").assertExists()
        rule.onNodeWithText("Ownership e borrowing").assertExists()
    }

    @Test
    fun `a map with nothing to show after loading is an error, not an empty screen`() {
        h.show(sampleMap(emptyList()))
        rule.onNodeWithText("Non riesco a preparare la mappa.").assertExists()
    }

    @Test
    fun `a decomposition to confirm in socratic mode has no unconfirmed note`() {
        h.show(sampleTreeMap().copy(status = SkillMapStatus.Proposed))
        rule.onNodeWithText("Proposta di abilità").assertExists()
        rule.onNodeWithText("Elenco non confermato").assertDoesNotExist()
    }

    @Test
    fun `in standard mode a proposed list is shown with its levels and a note that it is not confirmed`() {
        h.show(sampleTreeMap().copy(status = SkillMapStatus.Proposed, tutoringMode = TutoringMode.Standard))
        rule.onNodeWithText("Elenco non confermato").assertExists()
        rule.onNodeWithText("Ordine proposto, puoi seguirlo o no.").assertExists()
        rule.onNodeWithText("Ownership e borrowing").assertExists()
    }

    @Test
    fun `tapping Mappa on another voice asks for the map section`() {
        val picked = mutableListOf<ProgressSection>()
        rule.setContent {
            TeachTheme {
                ProgressTab(
                    state = ProgressUiState(section = ProgressSection.Register),
                    actions = ProgressTabActions({ picked += it }, {}, {}, {}, {}, {}),
                    originOf = { null },
                    hasUnfinishedLesson = false,
                    allLessonsCompleted = false,
                )
            }
        }
        rule.onNodeWithText("Mappa").performClick()
        assertEquals(listOf(ProgressSection.Map), picked)
    }

    @Test
    fun `a failed job over a last map shows the retry above the map, not an endless banner`() {
        val map = sampleTreeMap().copy(status = SkillMapStatus.Generating, version = null, jobId = "J2")
        h.show(
            map,
            state =
                SkillMapUiState(
                    map = map,
                    loading = false,
                    job = job("skill_decomposition", JobStatus.Failed, id = "J2"),
                ),
        )
        rule.onNodeWithText("Non sono riuscito a scomporre l'argomento").assertExists()
        rule.onNodeWithText("Sto aggiornando le abilità dopo il cambio di mission.").assertDoesNotExist()
        rule.onNodeWithText("Ownership e borrowing").assertExists()
    }
}
