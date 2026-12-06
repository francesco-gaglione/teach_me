package com.teachme.sdui.logic

import com.teachme.sdui.model.Block
import com.teachme.sdui.model.Exercise
import com.teachme.sdui.model.Prediction

/**
 * The local-only `prediction` block (docs/design/components/prediction.md): write a guess before the explanation, or skip.
 * Its state is an [ExerciseState] under the block id (draft and text in [ExerciseState.texts], fixed or skipped as
 * flags), so it is persisted with the rest of the lesson and never reaches the attempt queue. Pure.
 */
object PredictionLogic {
    /** UI rule only (prediction.md): the contract has no limit on what the learner writes. */
    const val MAX_CHARS = 400

    /** Key of the text in [ExerciseState.texts]. */
    const val TEXT_KEY = "prediction"

    fun isResolved(state: ExerciseState): Boolean = state.predictionFixed || state.predictionSkipped

    fun canFix(state: ExerciseState): Boolean = state.texts[TEXT_KEY].orEmpty().isNotBlank()

    fun setDraft(
        state: ExerciseState,
        text: String,
    ): ExerciseState =
        if (isResolved(state)) state else state.copy(texts = state.texts + (TEXT_KEY to text.take(MAX_CHARS)))

    /** "Fissa la previsione": needs at least one character after trimming. */
    fun fix(state: ExerciseState): ExerciseState =
        if (isResolved(state) || !canFix(state)) {
            state
        } else {
            state.copy(predictionFixed = true, texts = mapOf(TEXT_KEY to state.texts.getValue(TEXT_KEY).trim()))
        }

    /** "Non ne ho idea": counts as done, and keeps nothing (not even a draft). */
    fun skip(state: ExerciseState): ExerciseState =
        if (isResolved(state)) state else state.copy(predictionSkipped = true, texts = state.texts - TEXT_KEY)

    /** The text of a fixed prediction; null while it is a draft or when it was skipped. */
    fun fixedText(state: ExerciseState): String? =
        state
            .takeIf { it.predictionFixed }
            ?.texts
            ?.get(TEXT_KEY)
            ?.takeIf { it.isNotBlank() }

    /**
     * The prediction that hides the rest of [section] and locks "Continua" (prediction.md, Gating): the first one not fixed
     * or skipped. Null when the lock does not apply: [active] is false (a section already passed, a completed lesson), or
     * the local state was lost (an exercise after the prediction already has an answer, for example restored from the
     * backend): what the learner has seen is never hidden again.
     */
    fun pending(
        section: Section,
        active: Boolean,
        states: ExerciseLookup,
    ): Prediction? {
        if (!active) return null
        val index = section.items.indexOfFirst { it is Prediction && !isResolved(states(it.id)) }
        if (index < 0) return null
        val seenLater = section.items.drop(index + 1).any { it is Exercise && states(it.id).done }
        return if (seenLater) null else section.items[index] as Prediction
    }

    /** What is drawn of [section]: everything, or only up to its pending prediction. */
    fun shownItems(
        section: Section,
        active: Boolean,
        states: ExerciseLookup,
    ): List<Block> {
        val pending = pending(section, active, states) ?: return section.items
        return section.items.takeWhile { it !== pending } + pending
    }
}
