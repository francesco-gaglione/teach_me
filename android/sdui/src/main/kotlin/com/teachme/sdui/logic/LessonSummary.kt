package com.teachme.sdui.logic

import com.teachme.sdui.inline.InlineMarkdown
import com.teachme.sdui.model.Exercise
import com.teachme.sdui.model.FillBlank
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import com.teachme.sdui.model.OrderSteps
import com.teachme.sdui.model.QuizMulti
import com.teachme.sdui.model.QuizSingle

/** How a section went, judged on first attempts only (docs/design/screens/lesson.md section 7). */
enum class SectionResult { CorrectFirstTry, CorrectSecondTry, Review }

data class SectionSummary(
    val sectionIndex: Int,
    val title: String?,
    val result: SectionResult,
)

/** An exercise whose first attempt was not fully right: offered under "Da rivedere". */
data class ReviewItem(
    val blockId: String,
    val sectionIndex: Int,
    /** Plain text of the question, markup removed. */
    val question: String,
)

/** How an open answer stands (lesson.md section 7.1). */
enum class OpenStatus {
    Correct,

    /** Socratic practice: right after at least one follow-up ("Corretto dopo un rilancio", open_answer.md S2.9). */
    CorrectAfterFollowUp,

    /** Socratic practice: the fourth error, the Grader explained ("Spiegato"); also listed under "Da rivedere". */
    Explained,
    Review,
    Pending,
}

data class OpenAnswerSummary(
    val blockId: String,
    val sectionIndex: Int,
    /** Plain text of the question, markup removed. */
    val question: String,
    val status: OpenStatus,
)

data class LessonSummary(
    val sections: List<SectionSummary>,
    val toReview: List<ReviewItem>,
    val openAnswers: List<OpenAnswerSummary> = emptyList(),
    /** Text of the first prediction the learner fixed (never a skipped one): the recap row "All'inizio avevi pensato". */
    val prediction: String? = null,
)

/**
 * Local part of the summary (lesson.md section 7.1), computed at once from the learner's own results. Closed exercises
 * with a verdict are summed up per section; open answers get their own row (graded, to review, or "registered");
 * flashcards have no verdict and optional exercises the learner skipped are ignored.
 */
object SummaryBuilder {
    fun build(
        sections: LessonSections,
        states: ExerciseLookup,
        /** Lesson with `tutoring_mode = socratic`: practice open answers can be "after a follow-up" or "explained". */
        socratic: Boolean = false,
        termText: (String) -> String? = { null },
    ): LessonSummary {
        val summaries = mutableListOf<SectionSummary>()
        val review = mutableListOf<ReviewItem>()
        val open = mutableListOf<OpenAnswerSummary>()
        var prediction: String? = null
        for (section in sections.sections) {
            if (prediction == null) {
                prediction =
                    section.items
                        .filterIsInstance<com.teachme.sdui.model.Prediction>()
                        .firstNotNullOfOrNull { PredictionLogic.fixedText(states(it.id)) }
            }
            section.exercises.filterIsInstance<OpenAnswer>().filter { states(it.id).submitted }.forEach {
                val state = states(it.id)
                val question = questionOf(it, termText)
                val loop = socratic && it.purpose == OpenAnswerPurpose.Practice
                val status =
                    when {
                        loop && state.explained -> OpenStatus.Explained
                        state.outcome == null -> OpenStatus.Pending
                        state.outcome == Outcome.Correct ->
                            if (loop && state.openAttempt >= 2) OpenStatus.CorrectAfterFollowUp else OpenStatus.Correct
                        else -> OpenStatus.Review
                    }
                open += OpenAnswerSummary(it.id, section.index, question, status)
                // Partial and incorrect answers are offered under "Da rivedere" with "Rivedi".
                if (status == OpenStatus.Review ||
                    status == OpenStatus.Explained
                ) {
                    review += ReviewItem(it.id, section.index, question)
                }
            }
            val graded = section.exercises.filter { it.hasVerdict() && states(it.id).firstOutcome != null }
            if (graded.isEmpty()) continue
            val results = graded.map { resultOf(states(it.id)) }
            val overall =
                when {
                    results.any { it == SectionResult.Review } -> SectionResult.Review
                    results.any { it == SectionResult.CorrectSecondTry } -> SectionResult.CorrectSecondTry
                    else -> SectionResult.CorrectFirstTry
                }
            summaries += SectionSummary(section.index, section.title, overall)
            graded
                .filter { states(it.id).firstOutcome != Outcome.Correct }
                .forEach { review += ReviewItem(it.id, section.index, questionOf(it, termText)) }
        }
        return LessonSummary(summaries, review, open, prediction)
    }

    private fun Exercise.hasVerdict() =
        this is QuizSingle || this is QuizMulti || this is FillBlank || this is OrderSteps

    private fun resultOf(state: ExerciseState): SectionResult =
        when {
            state.firstOutcome == Outcome.Correct -> SectionResult.CorrectFirstTry
            state.attempts >= 2 && state.outcome == Outcome.Correct -> SectionResult.CorrectSecondTry
            else -> SectionResult.Review
        }

    private fun questionOf(
        exercise: Exercise,
        termText: (String) -> String?,
    ): String {
        val raw =
            when (exercise) {
                is QuizSingle -> exercise.question
                is QuizMulti -> exercise.question
                is FillBlank -> exercise.text.replace(Regex("""\{\{[a-z0-9_-]+\}\}"""), "...")
                is OrderSteps -> exercise.prompt
                is OpenAnswer -> exercise.question
                else -> ""
            }
        return InlineMarkdown.plainText(raw, termText)
    }
}
