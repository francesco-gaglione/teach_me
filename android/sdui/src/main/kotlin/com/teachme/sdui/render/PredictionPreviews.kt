package com.teachme.sdui.render

import androidx.compose.runtime.Composable
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.PredictionLogic
import com.teachme.sdui.model.Prediction

private val PREDICTION =
    Prediction("p1", prompt = "Cosa pensi che succeda se `b` viene modificata dopo `let b = a;`?")

private val DRAFT = ExerciseState(texts = mapOf(PredictionLogic.TEXT_KEY to "Credo che cambi anche `a`."))
private val FIXED = DRAFT.copy(predictionFixed = true)
private val SKIPPED = ExerciseState(predictionSkipped = true)

@Composable
private fun PredictionSample(
    dark: Boolean,
    state: ExerciseState,
) = PreviewFrame(dark, mapOf(PREDICTION.id to state)) { PredictionBlock(PREDICTION) }

@Preview(name = "Prediction idle", showBackground = true)
@Composable
private fun PredictionIdlePreview() = PredictionSample(false, ExerciseState())

@Preview(name = "Prediction writing", showBackground = true)
@Composable
private fun PredictionWritingPreview() = PredictionSample(false, DRAFT)

@Preview(name = "Prediction fixed", showBackground = true)
@Composable
private fun PredictionFixedPreview() = PredictionSample(false, FIXED)

@Preview(name = "Prediction skipped", showBackground = true)
@Composable
private fun PredictionSkippedPreview() = PredictionSample(false, SKIPPED)

@Preview(name = "Prediction idle dark", showBackground = true)
@Composable
private fun PredictionIdleDarkPreview() = PredictionSample(true, ExerciseState())

@Preview(name = "Prediction fixed dark", showBackground = true)
@Composable
private fun PredictionFixedDarkPreview() = PredictionSample(true, FIXED)
