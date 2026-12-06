package com.teachme.sdui.render

import androidx.compose.runtime.Composable
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose

private val SURPRISE =
    OpenAnswer(
        "sc",
        question = "Che cosa succede a `a` dopo `let b = a;`?",
        purpose = OpenAnswerPurpose.SurpriseCheck,
    )

private fun graded(
    outcome: Outcome,
    feedback: String,
) = ExerciseState(
    submitted = true,
    texts = mapOf(ExerciseReducers.ANSWER_KEY to "Il valore passa a `b`."),
    outcome = outcome,
    feedback = feedback,
    firstOutcome = outcome,
)

@Composable
private fun SurpriseSample(
    dark: Boolean,
    state: ExerciseState,
) = PreviewFrame(dark, mapOf("sc" to state), socratic = true) { OpenAnswerBlock(SURPRISE) }

@Preview(name = "Surprise check, before answering", widthDp = 600, showBackground = true)
@Composable
private fun SurpriseIdlePreview() = SurpriseSample(false, ExerciseState())

@Preview(name = "Surprise check, right", widthDp = 600, showBackground = true)
@Composable
private fun SurpriseRightPreview() = SurpriseSample(false, graded(Outcome.Correct, "Esatto."))

@Preview(name = "Surprise check, almost", widthDp = 600, showBackground = true)
@Composable
private fun SurprisePartialPreview() =
    SurpriseSample(false, graded(Outcome.Partial, "Manca che `a` non si puo piu usare."))

@Preview(name = "Surprise check, wrong", widthDp = 600, showBackground = true)
@Composable
private fun SurpriseWrongPreview() = SurpriseSample(false, graded(Outcome.Incorrect, "Il valore e passato a `b`."))

@Preview(name = "Surprise check, almost, dark", widthDp = 600, showBackground = true)
@Composable
private fun SurprisePartialDarkPreview() =
    SurpriseSample(true, graded(Outcome.Partial, "Manca che `a` non si puo piu usare."))
