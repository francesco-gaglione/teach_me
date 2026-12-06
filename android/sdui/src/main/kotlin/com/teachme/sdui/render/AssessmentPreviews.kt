package com.teachme.sdui.render

import androidx.compose.runtime.Composable
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.core.model.LessonKind
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose

private val DIAGNOSTIC =
    OpenAnswer(
        "d1",
        question = "Che cosa succede ai riferimenti quando il valore viene spostato?",
        purpose = OpenAnswerPurpose.Diagnostic,
    )

private val ASSESSMENT =
    OpenAnswer(
        "a1",
        question = "Perché dopo `let b = a;` non si può più usare `a`?",
        purpose = OpenAnswerPurpose.Assessment,
    )

private val INTEGRATED =
    OpenAnswer(
        "i1",
        question = "Scrivi una funzione che prende una `String`, la sposta in un vettore e restituisce la lunghezza.",
        maxChars = 1200,
        purpose = OpenAnswerPurpose.Integrated,
    )

private fun sent(
    outcome: Outcome? = null,
    feedback: String? = null,
) = ExerciseState(
    submitted = true,
    texts = mapOf(ExerciseReducers.ANSWER_KEY to "Il valore passa a `b` e `a` non è più valido."),
    outcome = outcome,
    feedback = feedback,
    firstOutcome = outcome,
)

@Composable
private fun Diagnostic(
    dark: Boolean,
    state: ExerciseState,
) = PreviewFrame(dark, mapOf("d1" to state), kind = LessonKind.Diagnostic) { OpenAnswerBlock(DIAGNOSTIC) }

@Composable
private fun Assessment(
    dark: Boolean,
    state: ExerciseState,
    held: Boolean,
    block: OpenAnswer = ASSESSMENT,
) = PreviewFrame(dark, mapOf(block.id to state), kind = LessonKind.BranchAssessment, assessmentHeld = held) {
    OpenAnswerBlock(block)
}

@Preview(name = "Diagnostic, before answering", widthDp = 600, showBackground = true)
@Composable
private fun DiagnosticIdlePreview() = Diagnostic(false, ExerciseState())

@Preview(name = "Diagnostic, answer saved", widthDp = 600, showBackground = true)
@Composable
private fun DiagnosticSavedPreview() = Diagnostic(false, sent())

@Preview(name = "Diagnostic, before answering, dark", widthDp = 600, showBackground = true)
@Composable
private fun DiagnosticIdleDarkPreview() = Diagnostic(true, ExerciseState())

@Preview(name = "Diagnostic, answer saved, dark", widthDp = 600, showBackground = true)
@Composable
private fun DiagnosticSavedDarkPreview() = Diagnostic(true, sent())

@Preview(name = "Diagnostic, phone", widthDp = 360, showBackground = true)
@Composable
private fun DiagnosticPhonePreview() = Diagnostic(false, ExerciseState())

@Preview(name = "Assessment, answer held", widthDp = 600, showBackground = true)
@Composable
private fun AssessmentHeldPreview() = Assessment(false, sent(Outcome.Correct, "Esatto."), held = true)

@Preview(name = "Assessment, held, dark", widthDp = 600, showBackground = true)
@Composable
private fun AssessmentHeldDarkPreview() = Assessment(true, sent(Outcome.Correct, "Esatto."), held = true)

@Preview(name = "Assessment, released right", widthDp = 600, showBackground = true)
@Composable
private fun AssessmentRightPreview() = Assessment(false, sent(Outcome.Correct, "Esatto."), held = false)

@Preview(name = "Assessment, released wrong", widthDp = 600, showBackground = true)
@Composable
private fun AssessmentWrongPreview() =
    Assessment(false, sent(Outcome.Incorrect, "Il valore è passato a `b`."), held = false)

@Preview(name = "Assessment, released almost, dark", widthDp = 600, showBackground = true)
@Composable
private fun AssessmentPartialDarkPreview() =
    Assessment(true, sent(Outcome.Partial, "Manca il motivo del move."), held = false)

@Preview(name = "Integrated problem, before answering", widthDp = 600, showBackground = true)
@Composable
private fun IntegratedIdlePreview() = Assessment(false, ExerciseState(), held = true, block = INTEGRATED)

@Preview(name = "Integrated problem, released almost", widthDp = 600, showBackground = true)
@Composable
private fun IntegratedPartialPreview() =
    Assessment(false, sent(Outcome.Partial, "Manca il passaggio sulla lunghezza."), held = false, block = INTEGRATED)
