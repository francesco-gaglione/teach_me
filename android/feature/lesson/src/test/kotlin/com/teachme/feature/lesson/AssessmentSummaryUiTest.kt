package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.AssessmentResult
import com.teachme.core.model.AssessmentStatus
import com.teachme.core.model.BranchStatus
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LessonKind
import com.teachme.core.model.SkillBranch
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.render.ExerciseStates
import com.teachme.sdui.render.LocalSdui
import com.teachme.sdui.render.SduiEnvironment
import com.teachme.sdui.render.SduiHost
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.time.Instant

private val DONE = CompletionUi.Done(emptyList(), emptyList(), 0)

/** "types" is the last branch left: the backend picks the first open branch by position, and "fundamentals" is passed. */
private fun lastBranchSkills() =
    SummarySkills.Loaded(
        sampleTreeMap().let { map ->
            map.copy(
                branches =
                    map.branches.map {
                        if (it.key == "fundamentals") it.passedAtTarget(map.targetLevel) else it
                    },
            )
        },
    )

/** A passed branch has every active skill at the target, as the backend keeps it. */
private fun SkillBranch.passedAtTarget(target: Int) =
    copy(status = BranchStatus.Passed, skills = skills.map { if (it.isActive) it.copy(level = target) else it })

private fun data(
    kind: LessonKind,
    result: AssessmentResult? = null,
    skills: SummarySkills = SummarySkills.Loaded(sampleTreeMap()),
    zero: Boolean = false,
    resultChecked: Boolean = false,
    repeat: SummaryRepeat = SummaryRepeat.Known(null),
    branchKey: String = "types",
) = AssessmentSummaryData(
    resultChecked = resultChecked,
    repeat = repeat,
    kind = kind,
    objective = "Capire il move.",
    result = result,
    skills = skills,
    branchKey = branchKey,
    skillKeys = if (zero) listOf("own", "traits") else listOf("own", "ref"),
    rows =
        listOf(
            AssessmentRow("q1", 1, "own", false, AssessmentVerdict.Correct),
            AssessmentRow("q2", 2, "ref", false, AssessmentVerdict.Review),
            AssessmentRow("q3", 3, "gone", false, AssessmentVerdict.Review),
            AssessmentRow("p", 4, null, true, AssessmentVerdict.Review),
        ),
    answers =
        listOf(
            ReviewedAnswer(
                "d1",
                "Che cos'è un move?",
                "Una copia.",
                AssessmentVerdict.Review,
                "Non proprio: riprova dal dato.",
            ),
            ReviewedAnswer("d2", "Che cos'è un borrow?", "Un prestito.", AssessmentVerdict.Correct, "Esatto."),
        ),
)

private object QuietSduiHost : SduiHost {
    override fun openTerm(key: String) = Unit

    override fun openSource(key: String) = Unit

    override fun openUrl(url: String) = Unit

    override fun askAgent(promptHint: String) = Unit

    override fun openLesson(lessonId: String) = Unit

    override fun lessonLinkTarget(lessonId: String) = null

    override fun copyText(text: String) = Unit
}

private object NoExerciseStates : ExerciseStates {
    override fun get(blockId: String) = ExerciseState()

    override fun update(
        blockId: String,
        transform: (ExerciseState) -> ExerciseState,
    ) = Unit

    override fun isLocked(blockId: String) = false
}

@Composable
private fun WithSdui(content: @Composable () -> Unit) {
    val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
    CompositionLocalProvider(
        LocalSdui provides SduiEnvironment(doc, QuietSduiHost, NoExerciseStates),
        content = content,
    )
}

private class Taps {
    var next = 0
    var map = 0
    var tutor = 0
    var retryJob = 0
}

/** The summary of a diagnostic or an assessment on a tablet, in the light theme. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class AssessmentSummaryUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private val taps = Taps()

    private fun show(
        data: AssessmentSummaryData,
        completion: CompletionUi = DONE,
        dark: Boolean = false,
    ) = rule.setContent {
        TeachTheme(darkTheme = dark) {
            WithSdui {
                AssessmentSummaryView(
                    data = data,
                    completion = completion,
                    closedElsewhere = false,
                    onNextStep = { taps.next++ },
                    onSeeMap = { taps.map++ },
                    onAskTutor = { taps.tutor++ },
                    onOpenTerm = {},
                    onSeeRegister = {},
                    onRetrySend = {},
                    onRetryJob = { taps.retryJob++ },
                    now = Instant.parse("2026-12-06T10:00:00Z"),
                )
            }
        }
    }

    private fun exists(text: String) =
        rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    @Test fun `the diagnostic shows the starting point with levels and no verdicts`() {
        show(data(LessonKind.Diagnostic))
        assertTrue(exists("Diagnosi completata"))
        assertTrue(exists("Il tuo punto di partenza"))
        assertTrue(exists("Ownership e borrowing"))
        assertTrue(exists("Livello 4 · Sai farlo da solo"))
        assertTrue(exists("Livello 2 · Riesci a seguirlo"))
        assertTrue(exists("Le prossime lezioni partono da qui."))
        assertFalse(exists("Un livello 0"))
        // Neither the verdicts nor the feedback are drawn until they are asked for.
        assertFalse(exists("Non proprio"))
        assertFalse(exists("Cosa hai fatto"))
        assertFalse(exists("Da rivedere"))
    }

    @Test fun `the diagnostic of a branch that is not the last says the others come later, with the strip`() {
        show(data(LessonKind.Diagnostic, branchKey = "fundamentals"))
        assertTrue(
            exists(
                "Questa era la diagnosi del ramo «Fondamenti del linguaggio». " +
                    "Ora le lezioni di questo ramo, poi la sua verifica. " +
                    "Gli altri rami li diagnostichi quando ci arrivi, uno alla volta.",
            ),
        )
        strip("Diagnosi, fatta. Lezioni, ora. Verifica del ramo, dopo. Ramo successivo, dopo.")
    }

    @Test fun `the diagnostic of the last branch ends the path with the final check`() {
        show(data(LessonKind.Diagnostic, skills = lastBranchSkills()))
        assertTrue(
            exists(
                "Questa era la diagnosi del ramo «Tipi e tratti». Ora le lezioni di questo ramo, poi la sua verifica e la verifica finale.",
            ),
        )
        strip("Diagnosi, fatta. Lezioni, ora. Verifica del ramo, dopo. Verifica finale, dopo.")
    }

    @Test fun `the diagnostic of a flat map goes lessons then the final check`() {
        show(data(LessonKind.Diagnostic, skills = SummarySkills.Loaded(sampleFlatMap())))
        assertTrue(exists("Ora le lezioni, poi la verifica finale."))
        assertFalse(exists("ramo"))
        strip("Diagnosi, fatta. Lezioni, ora. Verifica finale, dopo.")
    }

    @Test fun `a diagnostic whose branch is not in the map gets the short path, with no count and no bar`() {
        show(data(LessonKind.Diagnostic, branchKey = "gone"))
        assertTrue(exists("Ora le lezioni partono da qui. Il resto del percorso è sulla mappa."))
        strip("Diagnosi, fatta. Lezioni, ora. Verifica del ramo, dopo.")
    }

    @Test fun `when the skills cannot be read the path is still stated in its short form`() {
        show(data(LessonKind.Diagnostic, skills = SummarySkills.Failed))
        assertTrue(exists("Ora le lezioni partono da qui. Il resto del percorso è sulla mappa."))
        strip("Diagnosi, fatta. Lezioni, ora. Verifica del ramo, dopo.")
    }

    @Test fun `each stage of the strip is its own node, under one description`() {
        show(data(LessonKind.Diagnostic))
        val unmerged = rule.onAllNodesWithTag("path-stage-Lessons", useUnmergedTree = true).fetchSemanticsNodes()
        assertEquals(1, unmerged.size)
    }

    @Test fun `the path block is drawn for the diagnostic in the dark theme too`() {
        show(data(LessonKind.Diagnostic), dark = true)
        rule.onNodeWithTag("path-block").assertExists()
    }

    private fun strip(spoken: String) {
        rule.onNodeWithTag("path-strip").assertContentDescriptionEquals(spoken)
    }

    @Test fun `a level 0 gets the reassuring note`() {
        show(data(LessonKind.Diagnostic, zero = true))
        assertTrue(exists("Un livello 0 non è un voto: è il punto da cui si parte."))
        assertTrue(exists("Livello 0 · Non lo conosci"))
    }

    @Test fun `the answers of the diagnostic open on demand with the feedback`() {
        show(data(LessonKind.Diagnostic))
        rule.onNodeWithText("Rivedi le tue risposte").performClick()
        assertTrue(exists("Che cos'è un move?"))
        assertTrue(exists("La tua risposta"))
        assertTrue(exists("Una copia."))
        assertTrue(exists("Non proprio: riprova dal dato."))
        assertTrue(exists("Da rivedere"))
        assertTrue(exists("Corretto"))
        rule.onNodeWithText("Nascondi le tue risposte").performClick()
        assertFalse(exists("Una copia."))
    }

    @Test fun `when the skills cannot be read the starting point is on the map`() {
        show(data(LessonKind.Diagnostic, skills = SummarySkills.Failed))
        assertTrue(exists("Il punto di partenza è sulla mappa."))
        rule.onAllNodesWithText("Vedi la mappa")[0].performClick()
        assertEquals(1, taps.map)
        assertFalse(exists("Livello"))
    }

    @Test fun `the diagnostic waits for the skills with the progress panel`() {
        show(data(LessonKind.Diagnostic, skills = SummarySkills.Loading))
        assertTrue(exists("Calcolo da dove partire…"))
        assertFalse(exists("Livello"))
    }

    @Test fun `a passed branch names the branch and lists the questions`() {
        show(
            data(
                LessonKind.BranchAssessment,
                AssessmentResult(AssessmentStatus.Passed, emptyList(), true),
                skills = lastBranchSkills(),
            ),
        )
        assertTrue(exists("Verifica del ramo completata"))
        assertTrue(exists("Ramo «Tipi e tratti» superato"))
        // "types" is the last open branch: only the final check is left.
        assertTrue(exists("Hai dimostrato tutte le abilità del ramo. Resta la verifica finale."))
        assertFalse(exists("comincia con la sua diagnosi"))
        assertTrue(exists("Cosa hai fatto"))
        assertTrue(exists("Ownership e borrowing"))
        // A question whose skill is unknown is a plain number.
        assertTrue(exists("Domanda 3"))
        assertTrue(exists("Problema che mette insieme le abilità"))
        assertFalse(exists("Cosa succede ora"))
    }

    @Test fun `a passed branch names the next branch, which starts with its diagnosis`() {
        show(
            data(
                LessonKind.BranchAssessment,
                AssessmentResult(AssessmentStatus.Passed, emptyList(), true),
                branchKey = "fundamentals",
            ),
        )
        assertTrue(exists("Ramo «Fondamenti del linguaggio» superato"))
        assertTrue(
            exists(
                "Hai dimostrato tutte le abilità del ramo. Il prossimo ramo, «Tipi e tratti», comincia con la sua diagnosi.",
            ),
        )
    }

    @Test fun `a passed branch with the skills unread only says the next branch starts with its diagnosis`() {
        show(
            data(
                LessonKind.BranchAssessment,
                AssessmentResult(AssessmentStatus.Passed, emptyList(), true),
                skills = SummarySkills.Failed,
            ),
        )
        assertTrue(exists("Il prossimo ramo comincia con la sua diagnosi."))
    }

    @Test fun `a passed final assessment completes the topic`() {
        show(data(LessonKind.FinalAssessment, AssessmentResult(AssessmentStatus.Passed)))
        assertTrue(exists("Verifica finale completata"))
        assertTrue(exists("Argomento completato"))
        assertTrue(exists("I ripassi continueranno a tenerle allenate."))
    }

    @Test fun `a failed assessment is information, with what happens now`() {
        show(data(LessonKind.BranchAssessment, AssessmentResult(AssessmentStatus.Failed, listOf("ref"), false)))
        assertTrue(exists("Verifica da ripetere"))
        assertTrue(exists("Alcune risposte non hanno ancora retto."))
        assertTrue(exists("Da rinforzare"))
        assertTrue(exists("Cosa succede ora"))
        assertTrue(exists("Le risposte giuste contano comunque come prova."))
        assertTrue(exists("Una risposta sbagliata può abbassare di uno il livello"))
        assertTrue(exists("non prima di 24 ore"))
        assertTrue(exists("Da riprovare"))
        assertFalse(exists("superato"))
        assertFalse(exists("fallit"))
        assertFalse(exists("non superata"))
    }

    @Test fun `only the integrated problem failing leaves the levels alone`() {
        show(data(LessonKind.BranchAssessment, AssessmentResult(AssessmentStatus.Failed, emptyList(), false)))
        assertTrue(exists("Il problema non cambia i livelli."))
        assertFalse(exists("Una risposta sbagliata può abbassare"))
        assertFalse(exists("Da rinforzare"))
    }

    @Test fun `a done job with no result is a neutral panel with Riprova and no spinner`() {
        var retried = 0
        rule.setContent {
            TeachTheme(darkTheme = false) {
                WithSdui {
                    AssessmentSummaryView(
                        data = data(LessonKind.BranchAssessment, result = null, resultChecked = true),
                        completion = DONE,
                        closedElsewhere = false,
                        onNextStep = { taps.next++ },
                        onSeeMap = { taps.map++ },
                        onAskTutor = {},
                        onOpenTerm = {},
                        onSeeRegister = {},
                        onRetrySend = {},
                        onRetryJob = {},
                        onRetryResult = { retried++ },
                    )
                }
            }
        }
        assertTrue(exists("Non ho potuto valutare tutte le risposte"))
        assertFalse(exists("Controllo l'esito della verifica…"))
        assertFalse(exists("superato"))
        assertFalse(exists("Cosa hai fatto"))
        rule.onNodeWithText("Riprova").performClick()
        assertEquals(1, retried)
        rule.onNodeWithText("Vedi la mappa").performClick()
        rule.onNodeWithText("Vai al prossimo passo").performClick()
        assertEquals(listOf(1, 1), listOf(taps.map, taps.next))
    }

    @Test fun `before the second read the missing result is still the progress line`() {
        show(data(LessonKind.FinalAssessment, result = null, resultChecked = false))
        assertTrue(exists("Controllo l'esito della verifica…"))
        assertFalse(exists("Riprova"))
    }

    @Test fun `a failed branch says when it can be repeated, from the next step`() {
        val at = Instant.parse("2026-12-07T09:30:00Z")
        show(
            data(
                LessonKind.BranchAssessment,
                AssessmentResult(AssessmentStatus.Failed, listOf("ref"), null),
                repeat = SummaryRepeat.Known(at),
            ),
        )
        assertTrue(exists("Potrai ripetere la verifica domani alle"))
        assertFalse(exists("non prima di 24 ore"))
    }

    @Test fun `the repeat line waits for the next step`() {
        show(
            data(
                LessonKind.BranchAssessment,
                AssessmentResult(AssessmentStatus.Failed, listOf("ref"), null),
                repeat = SummaryRepeat.Loading,
            ),
        )
        assertTrue(exists("Cosa succede ora"))
        assertFalse(exists("Potrai ripetere"))
    }

    @Test fun `the final assessment says when it can be repeated`() {
        val map =
            sampleTreeMap().copy(
                finalAssessment =
                    com.teachme.core.model.FinalAssessment(
                        com.teachme.core.model.FinalAssessmentStatus.Cooldown,
                        Instant.parse("2026-12-06T16:00:00Z"),
                    ),
            )
        show(
            data(
                LessonKind.FinalAssessment,
                AssessmentResult(AssessmentStatus.Failed, listOf("own"), null),
                skills = SummarySkills.Loaded(map),
            ),
        )
        assertTrue(exists("Potrai ripetere la verifica oggi alle"))
        assertFalse(exists("non prima di 24 ore"))
    }

    @Test fun `an assessment waits for its result and shows the assessing line`() {
        show(data(LessonKind.BranchAssessment, result = null))
        assertTrue(exists("Controllo l'esito della verifica…"))
        assertFalse(exists("superato"))
        assertFalse(exists("Verifica da ripetere"))
        assertFalse(exists("Cosa hai fatto"))
    }

    @Test fun `the running job is the hero with the line of its step and no percent`() {
        val running = CompletionUi.Running(job("lesson_completion", JobStatus.Running, step = "grading"))
        show(data(LessonKind.Diagnostic), running)
        assertTrue(exists("Valuto le tue risposte…"))
        assertTrue(exists("Puoi uscire: lo faccio comunque."))
        assertFalse(exists("%"))
    }

    @Test fun `the grading line of an assessment is the one for the remaining answers`() {
        val running = CompletionUi.Running(job("lesson_completion", JobStatus.Running, step = "grading"))
        show(data(LessonKind.FinalAssessment), running)
        assertTrue(exists("Valuto le risposte rimaste…"))
    }

    @Test fun `a failed job shows nothing partial, even with a result already there`() {
        val failed =
            CompletionUi.Failed(
                job("lesson_completion", JobStatus.Failed, errorCode = "upstream_failed"),
            )
        show(data(LessonKind.BranchAssessment, AssessmentResult(AssessmentStatus.Passed)), failed)
        assertTrue(exists("Non ho potuto valutare tutte le risposte"))
        assertTrue(exists("Per calcolare l'esito mi servono tutte le valutazioni"))
        assertFalse(exists("superato"))
        assertFalse(exists("Cosa hai fatto"))
        rule.onNodeWithText("Riprova").performClick()
        assertEquals(1, taps.retryJob)
        // The next step stays reachable.
        rule.onNodeWithText("Vai al prossimo passo").performClick()
        assertEquals(1, taps.next)
    }

    @Test fun `a failed diagnostic job says where you start in its own words`() {
        val failed = CompletionUi.Failed(job("lesson_completion", JobStatus.Failed, errorCode = "timeout"))
        show(data(LessonKind.Diagnostic), failed)
        assertTrue(exists("Per stabilire da dove parti mi servono tutte le valutazioni"))
        assertFalse(exists("Livello"))
    }

    @Test fun `the recorder block is shown only when it has something`() {
        show(data(LessonKind.BranchAssessment, AssessmentResult(AssessmentStatus.Passed)))
        assertFalse(exists("Questa volta non ho aggiunto niente"))
        assertFalse(exists("Cosa hai dimostrato"))
    }

    @Test fun `the three actions are always there and call back`() {
        show(data(LessonKind.BranchAssessment, AssessmentResult(AssessmentStatus.Passed)))
        rule.onNodeWithText("Vai al prossimo passo").performClick()
        rule.onNodeWithText("Vedi la mappa").performClick()
        rule.onNodeWithText("Chiedi al Tutor").performClick()
        assertEquals(listOf(1, 1, 1), listOf(taps.next, taps.map, taps.tutor))
    }

    @Test fun `the dark theme draws the same summary`() {
        show(
            data(LessonKind.BranchAssessment, AssessmentResult(AssessmentStatus.Failed, listOf("ref"), true)),
            dark = true,
        )
        assertTrue(exists("Verifica da ripetere"))
        assertTrue(exists("Cosa succede ora"))
    }

    @Test fun `the lesson kind keeps its own lines for the steps and the failure`() {
        assertEquals(R.string.completion_step_grading, completionStepText("grading"))
        assertEquals(R.string.completion_step_recording, completionStepText("assessing"))
        assertEquals(R.string.completion_step_recording, completionStepText("assessing", LessonKind.Lesson))
        assertEquals(R.string.completion_step_saving, completionStepText("saving", LessonKind.Diagnostic))
        assertEquals(
            R.string.completion_failed_upstream_title to R.string.completion_failed_upstream_body,
            completionFailure("upstream_failed"),
        )
        // The exceptions of the table stay the ones of the lesson.
        assertEquals(
            R.string.completion_failed_rate_title to R.string.completion_failed_rate_body,
            completionFailure("rate_limited", LessonKind.FinalAssessment),
        )
    }
}

/** The same summary on a phone: the buttons stack and the meter sits below the name. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w360dp-h900dp-night-xxhdpi")
class AssessmentSummaryPhoneUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    @Test fun `the placement and the three actions fit a phone in the dark theme`() {
        rule.setContent {
            TeachTheme(darkTheme = true) {
                WithSdui {
                    AssessmentSummaryView(
                        data = data(LessonKind.Diagnostic),
                        completion = DONE,
                        closedElsewhere = false,
                        onNextStep = {},
                        onSeeMap = {},
                        onAskTutor = {},
                        onOpenTerm = {},
                        onSeeRegister = {},
                        onRetrySend = {},
                        onRetryJob = {},
                    )
                }
            }
        }
        rule.onNodeWithText("Livello 2 · Riesci a seguirlo").assertExists()
        rule.onNodeWithText("Vai al prossimo passo").assertExists()
        rule.onNodeWithText("Vedi la mappa").assertExists()
        rule.onNodeWithText("Chiedi al Tutor").assertExists()
    }
}
