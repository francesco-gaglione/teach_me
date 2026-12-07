package com.teachme.feature.lesson

import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.StepVia

/**
 * One row of the table of `next-step.md` section 3. The card is drawn from the `kind` and `reason` the backend sent;
 * nothing is derived from the skill map or from the lessons list.
 */
internal enum class StepRow(
    /** The reasons this row is written for; any other reason gets the generic sentence (a pair not in the table). */
    val reasons: Set<NextStepReason>,
) {
    SkillsGenerating(setOf(NextStepReason.SkillsGenerating)),
    ConfirmSkills(setOf(NextStepReason.SkillsToConfirm)),
    Reviews(setOf(NextStepReason.ReviewsDue)),
    Recheck(setOf(NextStepReason.RecheckDue)),
    LessonGenerating(setOf(NextStepReason.LessonGenerating)),
    Completed(setOf(NextStepReason.AllDone)),
    Diagnostic(setOf(NextStepReason.BranchStart, NextStepReason.EstimatesToConfirm)),
    Lesson(setOf(NextStepReason.SkillsBelowTarget)),
    BranchAssessment(setOf(NextStepReason.BranchReady)),
    Cooldown(setOf(NextStepReason.AssessmentCooldown)),
    FinalAssessment(setOf(NextStepReason.TopicReady)),
    FinalAssessmentRecheck(setOf(NextStepReason.NeedsRecheck)),

    /** An unknown `kind`: "Aggiorna l'app per vedere il prossimo passo.", no action. */
    Unknown(emptySet()),
}

/**
 * Whether drawing this card is the fallback trigger of the method sheet (socratic-flow.md 5, point 3): every real step
 * except the waiting card of the decomposition and the one asking to confirm the skills, which come before the method
 * becomes actionable. The old trigger ("the first card of any kind") fired on those two.
 */
internal fun StepRow.opensMethodSheet(): Boolean =
    this != StepRow.Unknown && this != StepRow.SkillsGenerating && this != StepRow.ConfirmSkills

/** [opensMethodSheet] for the host, which holds the step and not its row. */
fun NextStep.opensMethodSheet(): Boolean = rowOf(this).opensMethodSheet()

/**
 * The card takes focus and says "Nuovo passo: {titolo}." for these rows: a recheck is never announced (an announcement
 * would cue the check), and a step this app cannot read has no title worth saying (next-step.md 8).
 */
internal fun StepRow.announcesNewStep(): Boolean = this != StepRow.Unknown && this != StepRow.Recheck

/** The row of [step]: by `kind` (and, for `wait` and the final assessment, by `reason`). */
internal fun rowOf(step: NextStep): StepRow =
    when (step.kind) {
        NextStepKind.ConfirmSkills -> StepRow.ConfirmSkills
        NextStepKind.Reviews -> StepRow.Reviews
        NextStepKind.Recheck -> StepRow.Recheck
        NextStepKind.Diagnostic -> StepRow.Diagnostic
        NextStepKind.Lesson -> StepRow.Lesson
        NextStepKind.BranchAssessment -> StepRow.BranchAssessment
        NextStepKind.FinalAssessment ->
            if (step.reason == NextStepReason.NeedsRecheck) StepRow.FinalAssessmentRecheck else StepRow.FinalAssessment
        NextStepKind.Wait ->
            when (step.reason) {
                NextStepReason.SkillsGenerating -> StepRow.SkillsGenerating
                NextStepReason.LessonGenerating -> StepRow.LessonGenerating
                NextStepReason.AssessmentCooldown -> StepRow.Cooldown
                else -> StepRow.Unknown
            }
        NextStepKind.Completed -> StepRow.Completed
        NextStepKind.Unguided, NextStepKind.Unknown -> StepRow.Unknown
    }

/** The reason sentence is written from the `reason` code: a code the row was not written for gets the generic one. */
internal fun StepRow.knowsReason(step: NextStep): Boolean = this != StepRow.Unknown && step.reason in reasons

/** What the action area of a card shows, built from `via` and not from the `kind` (section 3, rules). */
internal sealed interface StepActions {
    /** `via = []` and nothing to start: the card explains why, or the action navigates (see the row). */
    data object None : StepActions

    /** `via = ["chat","lesson"]`: [defaultVia] set means one primary and a link, null two equal buttons. */
    data class Choice(
        val defaultVia: StepVia?,
        val resumeLesson: Boolean,
    ) : StepActions

    /** One way only. */
    data class Single(
        val via: StepVia,
        val resumeLesson: Boolean,
    ) : StepActions
}

internal fun actionsOf(step: NextStep): StepActions {
    val resume = step.lessonId != null
    val ways = step.via
    return when {
        StepVia.Chat in ways && StepVia.Lesson in ways -> StepActions.Choice(step.defaultVia, resume)
        StepVia.Chat in ways -> StepActions.Single(StepVia.Chat, resumeLesson = false)
        StepVia.Lesson in ways -> StepActions.Single(StepVia.Lesson, resume)
        else -> StepActions.None
    }
}

/** The blocking cards carry one quiet line to the settings of the Topic ("Preferisci scegliere tu?"). */
internal fun StepRow.hasEscapeLine(): Boolean = this == StepRow.Reviews || this == StepRow.Recheck

/** Rows drawn on `Surface static` (nothing to emphasise): waiting and completed. */
internal fun StepRow.isStatic(): Boolean =
    this == StepRow.SkillsGenerating ||
        this == StepRow.LessonGenerating ||
        this == StepRow.Cooldown ||
        this == StepRow.Completed

/** The rows whose title names the branch ("Diagnosi: {ramo}"): the ViewModel resolves the name only for them. */
internal fun StepRow.namesBranch(): Boolean =
    this == StepRow.Diagnostic || this == StepRow.Lesson || this == StepRow.BranchAssessment || this == StepRow.Cooldown
