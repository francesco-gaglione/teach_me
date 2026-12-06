package com.teachme.feature.lesson

import com.teachme.core.model.AssessmentResult
import com.teachme.core.model.FinalAssessmentStatus
import com.teachme.core.model.LessonKind
import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.Skill
import com.teachme.core.model.SkillMap
import com.teachme.sdui.inline.InlineMarkdown
import com.teachme.sdui.logic.ExerciseLookup
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.LessonSections
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import java.time.Instant

/** The skills of the Topic as the summary of a diagnostic or assessment needs them (assessment-lessons.md section 6). */
sealed interface SummarySkills {
    /** Not asked yet. */
    data object Idle : SummarySkills

    data object Loading : SummarySkills

    /** The request failed: "Il punto di partenza è sulla mappa." */
    data object Failed : SummarySkills

    data class Loaded(
        val map: SkillMap,
    ) : SummarySkills
}

/** Whether the lesson was read again because the closing job is done but `assessment_result` is null. */
enum class ResultCheck { Idle, Checking, Checked }

/** When a failed branch assessment can be repeated, read from the next step (`wait` with `assessment_cooldown`). */
sealed interface SummaryRepeat {
    data object Idle : SummaryRepeat

    data object Loading : SummaryRepeat

    /** [at] is null when the next step does not say (the summary then gives the 24 hours line). */
    data class Known(
        val at: Instant?,
    ) : SummaryRepeat
}

/** The end of the cooldown when this step is `wait` for `assessment_cooldown`; null otherwise. */
internal fun NextStep.repeatTime(): Instant? =
    availableAt.takeIf { kind == NextStepKind.Wait && reason == NextStepReason.AssessmentCooldown }

/** How one question of an assessment stands once the closing job is over. */
internal enum class AssessmentVerdict { Correct, Review, Pending }

/**
 * One row of "Cosa hai fatto" of a branch or final assessment. [skillKey] gives the name (null: "Domanda [number]"). The
 * integrated problem has no skill and its verdict comes from `assessment_result.integrated_passed`.
 */
internal data class AssessmentRow(
    val blockId: String,
    val number: Int,
    val skillKey: String?,
    val integrated: Boolean,
    val verdict: AssessmentVerdict,
)

/**
 * One row per question in document order, not only the answered ones: a question left unanswered counts as failed
 * (lessons.md section 6). Only the first attempt counts. The integrated problem is a row only when the backend says it was
 * part of the result ([integratedPassed] not null); it never reads the attempt (a partial answer is a fail there).
 */
internal fun assessmentRows(
    sections: LessonSections,
    states: ExerciseLookup,
    integratedPassed: Boolean?,
): List<AssessmentRow> {
    val rows = mutableListOf<AssessmentRow>()
    var number = 0
    sections.sections
        .flatMap { it.exercises }
        .filterIsInstance<OpenAnswer>()
        .forEach { block ->
            number++
            if (block.purpose == OpenAnswerPurpose.Integrated) {
                if (integratedPassed != null) {
                    val verdict = if (integratedPassed) AssessmentVerdict.Correct else AssessmentVerdict.Review
                    rows += AssessmentRow(block.id, number, null, true, verdict)
                }
                return@forEach
            }
            val state = states(block.id)
            val verdict =
                when {
                    !state.submitted -> AssessmentVerdict.Review
                    state.serverPending -> AssessmentVerdict.Pending
                    else ->
                        when (state.firstOutcome ?: state.outcome) {
                            null -> AssessmentVerdict.Pending
                            Outcome.Correct -> AssessmentVerdict.Correct
                            else -> AssessmentVerdict.Review
                        }
                }
            rows += AssessmentRow(block.id, number, block.skill, false, verdict)
        }
    return rows
}

/** One answered question of the diagnostic, as listed by "Rivedi le tue risposte" (read-only, no difficulty). */
internal data class ReviewedAnswer(
    val blockId: String,
    val question: String,
    val answer: String,
    val verdict: AssessmentVerdict,
    val feedback: String?,
)

/** The answered questions in document order, with the Grader's verdict and feedback. */
internal fun reviewedAnswers(
    sections: LessonSections,
    states: ExerciseLookup,
    termText: (String) -> String? = { null },
): List<ReviewedAnswer> =
    sections.sections
        .flatMap { it.exercises }
        .filterIsInstance<OpenAnswer>()
        .mapNotNull { block ->
            val state = states(block.id)
            if (!state.submitted) return@mapNotNull null
            val verdict =
                when (state.outcome) {
                    null -> AssessmentVerdict.Pending
                    Outcome.Correct -> AssessmentVerdict.Correct
                    else -> AssessmentVerdict.Review
                }
            ReviewedAnswer(
                block.id,
                InlineMarkdown.plainText(block.question, termText),
                state.texts[ExerciseReducers.ANSWER_KEY].orEmpty(),
                verdict,
                state.feedback?.takeIf { verdict != AssessmentVerdict.Pending },
            )
        }

/**
 * The skills the diagnostic placed: those of `Lesson.skill_keys`, or (when empty) the active skills of the branch
 * `Lesson.branch_key`, in the order of the map.
 */
internal fun placedSkills(
    map: SkillMap,
    skillKeys: List<String>,
    branchKey: String?,
): List<Skill> {
    val active = map.branches.flatMap { it.activeSkills }
    return when {
        skillKeys.isNotEmpty() -> active.filter { it.key in skillKeys }
        branchKey != null ->
            map.branches
                .firstOrNull { it.key == branchKey }
                ?.activeSkills
                .orEmpty()
        else -> emptyList()
    }
}

/** Name of a skill of the map; null when the key is unknown (the row then says "Domanda k"). */
internal fun SkillMap.skillName(key: String?): String? =
    key?.let { k -> branches.firstNotNullOfOrNull { b -> b.skills.firstOrNull { it.key == k } } }?.name

/** The name of the branch of an assessment lesson, when the map is known. */
internal fun SkillMap.branchName(branchKey: String?): String? = branches.firstOrNull { it.key == branchKey }?.name

/** The time the final assessment can be repeated, when the map says it is still ahead of [now]. */
internal fun SkillMap.finalAvailableAt(now: Instant): Instant? =
    finalAssessment.availableAt?.takeIf {
        finalAssessment.status == FinalAssessmentStatus.Cooldown && it.isAfter(now)
    }

/** Words of the skill level for the placement: "Un livello 0 non è un voto" shows when some skill is at 0. */
internal fun List<Skill>.anyAtZero(): Boolean = any { it.level == 0 }

/** What the hero of the summary is for [kind] and [result]. */
internal enum class AssessmentHero { Progress, Placement, Passed, Failed, Missing }

/**
 * The hero of the summary of a diagnostic or assessment (assessment-lessons.md section 6). A diagnostic waits for the skills
 * (the placement is read from the map); an assessment waits for `assessment_result`, which stays null until the
 * `assessing` step succeeds. Anything not ready is the progress panel: nothing partial is ever shown.
 */
internal fun assessmentHero(
    kind: LessonKind,
    done: Boolean,
    result: AssessmentResult?,
    skills: SummarySkills,
    /** The lesson was read once more and the result is still null: no spinner, a neutral panel with "Riprova". */
    resultChecked: Boolean = false,
): AssessmentHero =
    when {
        !done -> AssessmentHero.Progress
        // The names (skills, branch) come from the map: wait for it, so the hero does not change under the reader's eyes.
        skills !is SummarySkills.Loaded && skills !is SummarySkills.Failed -> AssessmentHero.Progress
        kind == LessonKind.Diagnostic -> AssessmentHero.Placement
        result == null -> if (resultChecked) AssessmentHero.Missing else AssessmentHero.Progress
        result.status == com.teachme.core.model.AssessmentStatus.Passed -> AssessmentHero.Passed
        else -> AssessmentHero.Failed
    }
