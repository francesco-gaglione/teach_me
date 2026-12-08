package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.LessonKind
import com.teachme.sdui.logic.LessonSavedState
import com.teachme.sdui.logic.PagedSections
import com.teachme.sdui.logic.SectionBuilder
import com.teachme.sdui.model.Heading
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** What the learner sees of a paged lesson: the intro step, the counter and the labels of "Continua". */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class PagedUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val document =
        LessonDocument(
            1,
            "Verifica",
            "",
            8,
            emptyList(),
            emptyList(),
            listOf<com.teachme.sdui.model.Block>(Heading("h1", level = 1, text = "Verifica")) +
                (1..3).map { OpenAnswer("q$it", question = "D$it?", purpose = OpenAnswerPurpose.Assessment) },
        )

    private fun exists(text: String) =
        rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun readyOf(
        kind: LessonKind,
        revealed: Int,
    ): LessonUiState.Ready {
        val sections = PagedSections.build(document)
        return LessonUiState.Ready(
            document = document,
            sections = sections,
            saved = LessonSavedState(revealedCount = revealed),
            lesson = lesson().copy(kind = kind),
        )
    }

    @Composable
    private fun Subtitle(ready: LessonUiState.Ready) {
        TeachTheme(darkTheme = false) {
            com.teachme.core.designsystem.components.TeachText(
                lessonSubtitle(ready, ready.sections.sections[ready.currentIndex]).orEmpty(),
            )
        }
    }

    @Test fun `the intro step is the introduction and the questions are counted in the TopBar`() {
        rule.setContent { Subtitle(readyOf(LessonKind.BranchAssessment, 1)) }
        assertTrue(exists("Introduzione"))
    }

    @Test fun `branch and final assessments hide the study tools, the others keep them`() {
        assertFalse(readyOf(LessonKind.BranchAssessment, 1).hasStudyTools)
        assertFalse(readyOf(LessonKind.FinalAssessment, 1).hasStudyTools)
        assertTrue(readyOf(LessonKind.Diagnostic, 1).hasStudyTools)
        assertTrue(readyOf(LessonKind.Lesson, 1).hasStudyTools)
    }

    @Test fun `question k of N is shown from the first question`() {
        rule.setContent { Subtitle(readyOf(LessonKind.FinalAssessment, 3)) }
        assertTrue(exists("Domanda 2 di 3"))
        assertFalse(exists("Sezione"))
    }

    @Test fun `an ordinary lesson keeps Sezione k di N`() {
        val sections =
            SectionBuilder.build(
                LessonDocument(
                    1,
                    "L",
                    "o",
                    5,
                    emptyList(),
                    emptyList(),
                    listOf(Heading("s1", level = 2, text = "Uno"), OpenAnswer("q1", question = "?")),
                ),
            )
        val ready = LessonUiState.Ready(document, sections, LessonSavedState(revealedCount = 1), lesson = lesson())
        rule.setContent { Subtitle(ready) }
        assertTrue(exists("Sezione 1 di 1"))
    }

    @Test fun `the intro panel and then the question steps replace the title and the objective`() {
        val sections = PagedSections.build(document)
        val intro = LessonItem.AssessmentIntro(LessonKind.BranchAssessment, "Verifica", 8)
        val first = buildLessonItems(document, sections, 1, paged = PagedItems(intro))
        assertTrue(first[0] is LessonItem.AssessmentIntro)
        assertTrue(first.none { it is LessonItem.BlockItem || it is LessonItem.Objective })
        assertTrue(first.last() is LessonItem.Continue)
        val second = buildLessonItems(document, sections, 2, paged = PagedItems(intro))
        assertEquals(listOf("q1"), second.filterIsInstance<LessonItem.BlockItem>().map { it.block.id })
    }

    @Test fun `a resumed lesson draws no intro and a late reopening adds its line above the first card`() {
        val sections = PagedSections.build(document)
        val items = buildLessonItems(document, sections, 3, paged = PagedItems(intro = null, lateNote = true))
        assertTrue(items.none { it is LessonItem.AssessmentIntro })
        assertTrue(items.indexOf(LessonItem.LateReopenNote) < items.indexOfFirst { it is LessonItem.BlockItem })
    }

    @Test fun `an ordinary lesson gets the same rows as before`() {
        val doc =
            LessonDocument(
                1,
                "L",
                "Capire.",
                5,
                emptyList(),
                emptyList(),
                listOf(Heading("h1", level = 1, text = "L"), OpenAnswer("q1", question = "?")),
            )
        val items = buildLessonItems(doc, SectionBuilder.build(doc), 1)
        assertTrue(items.any { it is LessonItem.Objective })
        assertTrue(items.none { it is LessonItem.AssessmentIntro || it is LessonItem.LateReopenNote })
    }

    @Test fun `the intro panel tells each kind apart`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                AssessmentIntroPanel(LessonItem.AssessmentIntro(LessonKind.Diagnostic, "Diagnosi", 10))
            }
        }
        assertTrue(exists("Qualche domanda per capire che cosa sai già"))
        assertTrue(exists("Circa 10 minuti."))
        assertFalse(exists("Vedrai l'esito delle domande alla fine."))
    }

    @Test fun `the diagnostic intro of a branched map says the other branches come later`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                AssessmentIntroPanel(LessonItem.AssessmentIntro(LessonKind.Diagnostic, "Diagnosi", 10, branched = true))
            }
        }
        assertTrue(exists("Riguarda solo questo ramo: gli altri hanno la loro diagnosi più avanti."))
        assertTrue(exists("Qualche domanda per capire che cosa sai già"))
    }

    @Test fun `the diagnostic intro of a flat map has no line about branches`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                AssessmentIntroPanel(
                    LessonItem.AssessmentIntro(LessonKind.Diagnostic, "Diagnosi", 10, branched = false),
                )
            }
        }
        assertFalse(exists("Riguarda solo questo ramo"))
    }

    @Test fun `the branch assessment intro never carries the branch line`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                AssessmentIntroPanel(
                    LessonItem.AssessmentIntro(LessonKind.BranchAssessment, "Verifica", 8, branched = true),
                )
            }
        }
        assertFalse(exists("Riguarda solo questo ramo"))
    }

    @Test fun `the assessment intro says the outcome comes at the end`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                AssessmentIntroPanel(LessonItem.AssessmentIntro(LessonKind.BranchAssessment, "Verifica", 8))
            }
        }
        assertTrue(exists("Vedrai l'esito delle domande alla fine."))
        assertTrue(exists("Qui «quasi» conta come da rivedere."))
    }

    @Test fun `the last question ends the lesson with the label of its kind`() {
        var taps = 0
        rule.setContent {
            TeachTheme(darkTheme = false) {
                ContinueBar(
                    isLast = true,
                    missing = 0,
                    onContinue = { taps++ },
                    onLockedTap = {},
                    completeRes = R.string.lesson_complete_assessment,
                )
            }
        }
        rule.onNodeWithText("Termina la verifica").performClick()
        assertEquals(1, taps)
        assertFalse(exists("Completa lezione"))
    }

    @Test fun `the introduction says Inizia, and Completa lezione when nothing follows it`() {
        val withQuestions = readyOf(LessonKind.BranchAssessment, 1)
        assertEquals(R.string.lesson_start, pagedContinueRes(withQuestions))
        val noQuestions =
            readyOf(LessonKind.BranchAssessment, 1).copy(
                document = document.copy(blocks = listOf(Heading("h1", level = 1, text = "Verifica"))),
                sections =
                    PagedSections.build(
                        document.copy(blocks = listOf(Heading("h1", level = 1, text = "Verifica"))),
                    ),
            )
        assertEquals(1, noQuestions.sections.sections.size)
        assertTrue(noQuestions.isLastSection)
        assertEquals(R.string.lesson_complete, pagedCompleteRes(noQuestions))
        // The last question of a real lesson still ends with the label of its kind.
        assertEquals(R.string.lesson_complete_assessment, pagedCompleteRes(readyOf(LessonKind.BranchAssessment, 4)))
        assertEquals(R.string.lesson_complete_diagnostic, pagedCompleteRes(readyOf(LessonKind.Diagnostic, 4)))
    }

    @Test fun `the labels of an ordinary lesson are unchanged`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                ContinueBar(isLast = true, missing = 0, onContinue = {}, onLockedTap = {})
            }
        }
        assertTrue(exists("Completa lezione"))
    }
}
