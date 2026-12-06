package com.teachme.core.model

import java.time.Instant

/** `NextStep.kind` (docs/contracts/skills.md section 9). A value this app does not know is [Unknown]. */
enum class NextStepKind(
    val wire: String?,
) {
    ConfirmSkills("confirm_skills"),
    Reviews("reviews"),
    Recheck("recheck"),
    Diagnostic("diagnostic"),
    Lesson("lesson"),
    BranchAssessment("branch_assessment"),
    FinalAssessment("final_assessment"),
    Wait("wait"),
    Completed("completed"),
    Unguided("unguided"),
    Unknown(null),
    ;

    companion object {
        fun fromWire(value: String?): NextStepKind =
            entries.firstOrNull { it.wire != null && it.wire == value } ?: Unknown
    }
}

/** `NextStep.reason` (section 9): the card writes its sentence from this code, never from the kind alone. */
enum class NextStepReason(
    val wire: String?,
) {
    SkillsToConfirm("skills_to_confirm"),
    SkillsGenerating("skills_generating"),
    ReviewsDue("reviews_due"),
    RecheckDue("recheck_due"),
    BranchStart("branch_start"),
    EstimatesToConfirm("estimates_to_confirm"),
    SkillsBelowTarget("skills_below_target"),
    BranchReady("branch_ready"),
    TopicReady("topic_ready"),
    LessonGenerating("lesson_generating"),
    AssessmentCooldown("assessment_cooldown"),
    NeedsRecheck("needs_recheck"),
    AllDone("all_done"),
    StandardMode("standard_mode"),
    Unknown(null),
    ;

    companion object {
        fun fromWire(value: String?): NextStepReason =
            entries.firstOrNull { it.wire != null && it.wire == value } ?: Unknown
    }
}

/** A way to do a step (`via`): chat with the Tutor or a fixed lesson. */
enum class StepVia(
    val wire: String,
) {
    Chat("chat"),
    Lesson("lesson"),
    ;

    companion object {
        fun fromWire(value: String?): StepVia? = entries.firstOrNull { it.wire == value }
    }
}

/**
 * `GET /topics/{id}/next-step` (skills.md section 9). The backend is the only source of the step. `skill_key` of a
 * recheck is deliberately not read: showing or logging it would cue the check.
 */
data class NextStep(
    val kind: NextStepKind,
    val reason: NextStepReason,
    val branchKey: String?,
    /** A lesson already generated and not completed: opened directly, `start` is not called to resume it. */
    val lessonId: String?,
    /** The job to wait for when [kind] is [NextStepKind.Wait]; opened directly like [lessonId]. */
    val jobId: String?,
    /** End of the cooldown when [kind] is [NextStepKind.Wait]. */
    val availableAt: Instant?,
    val dueCount: Int?,
    val via: List<StepVia>,
    /** The remembered choice; only ever one of [via] (or null). */
    val defaultVia: StepVia?,
)

/** The answer of `POST /topics/{id}/next-step/start`. */
sealed interface StartedStep {
    /** `202`: the lesson of the step is being generated. */
    data class Lesson(
        val job: TopicJob,
    ) : StartedStep

    /** `201`: a Tutor session was opened (or resumed); the chat shows it. */
    data class Chat(
        val session: TutorSession,
    ) : StartedStep
}

/**
 * Why the backend refused a call of the guided flow (skills.md sections 10 and 11). These answers arrive as
 * [ApiFailure.Unexpected] with the error `code` kept, so the 409s do not collapse into a generic conflict.
 */
enum class NextStepRefusal(
    val code: String,
) {
    NotNextStep("not_next_step"),
    SessionActive("session_active"),
    SkillsNotConfirmed("skills_not_confirmed"),
    AttemptPending("attempt_pending"),
    AssessmentLocked("assessment_locked"),
    NoActiveSkills("no_active_skills"),

    /** Temporary `501`: the step cannot be started yet (diagnostic, assessments, chat, recheck). */
    NotImplemented("not_implemented"),
    ;

    companion object {
        fun of(failure: ApiFailure): NextStepRefusal? {
            val unexpected = failure as? ApiFailure.Unexpected ?: return null
            val code = unexpected.error?.code ?: return null
            return entries.firstOrNull { it.code == code }
        }
    }
}

/** The guided flow of a Topic (skills.md sections 9 and 10). */
interface NextStepRepository {
    suspend fun getNextStep(topicId: String): ApiResult<NextStep>

    /** Always sends the [kind] and [branchKey] of the step shown; the backend refuses (409 not_next_step) a stale one. */
    suspend fun start(
        topicId: String,
        kind: NextStepKind,
        branchKey: String?,
        via: StepVia,
    ): ApiResult<StartedStep>
}
