package com.teachme.sdui.render

import androidx.compose.runtime.Composable
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.OpenTurn
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.model.OpenAnswer

private val QUESTION =
    OpenAnswer("oa", question = "Spiega con parole tue perche `a` non e piu valida dopo `let b = a;`.", maxChars = 600)

private fun answer(text: String) = mapOf(ExerciseReducers.ANSWER_KEY to text)

private val FIRST_TURN =
    OpenTurn(1, "Perche e stata spostata.", Outcome.Partial, "Hai scritto che `a` e stata spostata in `b`.")

private val FOLLOW_UP_OPEN =
    ExerciseState(
        submitted = true,
        texts = answer("Perche `a` e stata spostata in `b`."),
        outcome = Outcome.Partial,
        feedback = "Hai scritto che `a` e stata spostata in `b`.",
        firstOutcome = Outcome.Partial,
        followUp = "Dopo `let b = a;`, che cosa succede se scrivi `println!(\"{}\", a);`?",
    )

private val SECOND_FOLLOW_UP =
    FOLLOW_UP_OPEN.copy(
        openAttempt = 2,
        turns = listOf(FIRST_TURN),
        outcome = Outcome.Incorrect,
        feedback = "Non si puo usare dopo il move.",
    )

private val EXPLAINED =
    ExerciseState(
        submitted = true,
        texts = answer("Non lo so."),
        outcome = Outcome.Incorrect,
        feedback = "Dopo `let b = a;` il valore passa a `b`: `a` non e piu valida, quindi il compilatore la rifiuta.",
        firstOutcome = Outcome.Partial,
        openAttempt = 4,
        explained = true,
        turns = (1..3).map { FIRST_TURN.copy(attemptNumber = it) },
    )

private val CORRECT_AFTER =
    ExerciseState(
        submitted = true,
        texts = answer("Il valore e passato a `b`, quindi `a` non si puo usare."),
        outcome = Outcome.Correct,
        feedback = "Esatto: il valore e di `b`.",
        firstOutcome = Outcome.Partial,
        openAttempt = 2,
        turns = listOf(FIRST_TURN),
    )

private val QUEUED =
    ExerciseState(
        submitted = true,
        texts = answer("Seconda risposta."),
        firstOutcome = Outcome.Partial,
        openAttempt = 2,
        turns = listOf(FIRST_TURN),
    )

@Composable
private fun ThreadState(
    dark: Boolean,
    state: ExerciseState,
) = PreviewFrame(dark, states = mapOf("oa" to state), socratic = true) { OpenAnswerBlock(QUESTION) }

@Preview(name = "Follow-up open", widthDp = 600, showBackground = true)
@Composable
private fun FollowUpOpenPreview() = ThreadState(false, FOLLOW_UP_OPEN)

@Preview(name = "Follow-up open, dark", widthDp = 600, showBackground = true)
@Composable
private fun FollowUpOpenDarkPreview() = ThreadState(true, FOLLOW_UP_OPEN)

@Preview(name = "Second follow-up, earlier turn collapsed", widthDp = 600, showBackground = true)
@Composable
private fun SecondFollowUpPreview() = ThreadState(false, SECOND_FOLLOW_UP)

@Preview(name = "Explained", widthDp = 600, showBackground = true)
@Composable
private fun ExplainedPreview() = ThreadState(false, EXPLAINED)

@Preview(name = "Explained, dark", widthDp = 600, showBackground = true)
@Composable
private fun ExplainedDarkPreview() = ThreadState(true, EXPLAINED)

@Preview(name = "Correct after a follow-up", widthDp = 600, showBackground = true)
@Composable
private fun CorrectAfterPreview() = ThreadState(false, CORRECT_AFTER)

@Preview(name = "Correct after a follow-up, dark", widthDp = 600, showBackground = true)
@Composable
private fun CorrectAfterDarkPreview() = ThreadState(true, CORRECT_AFTER)

@Preview(name = "Follow-up answer registered", widthDp = 600, showBackground = true)
@Composable
private fun QueuedPreview() = ThreadState(false, QUEUED.copy(serverPending = true))

@Preview(name = "Grading a follow-up answer", widthDp = 360, showBackground = true)
@Composable
private fun GradingPreview() = ThreadState(false, QUEUED.copy(evaluating = true))

@Preview(name = "Follow-up open, phone", widthDp = 360, showBackground = true)
@Composable
private fun FollowUpPhonePreview() = ThreadState(false, FOLLOW_UP_OPEN)

@Preview(name = "Follow-up open, font 200%", widthDp = 360, fontScale = 2f, showBackground = true)
@Composable
private fun FollowUpLargeFontPreview() = ThreadState(false, FOLLOW_UP_OPEN)
