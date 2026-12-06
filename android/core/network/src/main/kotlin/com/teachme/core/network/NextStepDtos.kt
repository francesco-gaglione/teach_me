package com.teachme.core.network

import com.teachme.core.model.NextStep
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.time.OffsetDateTime

/** `skill_key` is not declared on purpose: it is never read (it would cue a recheck). Unknown fields are ignored. */
@Serializable
internal data class NextStepDto(
    val kind: String? = null,
    val reason: String? = null,
    @SerialName("branch_key") val branchKey: String? = null,
    @SerialName("lesson_id") val lessonId: String? = null,
    @SerialName("job_id") val jobId: String? = null,
    @SerialName("available_at") val availableAt: String? = null,
    @SerialName("due_count") val dueCount: Int? = null,
    val via: List<String> = emptyList(),
    @SerialName("default_via") val defaultVia: String? = null,
)

@Serializable
internal data class StartStepRequest(
    val kind: String,
    @SerialName("branch_key") val branchKey: String?,
    val via: String,
)

/** `202 {via: "lesson", job}` or `201 {via: "chat", session}`. */
@Serializable
internal data class StartStepResponseDto(
    val via: String? = null,
    val job: JobDto? = null,
    val session: TutorSessionDto? = null,
)

/** Unknown values in `via` are dropped; `default_via` counts only when it is one of them (section 9). */
internal fun NextStepDto.toModel(): NextStep {
    val ways = via.mapNotNull(StepVia::fromWire).distinct()
    return NextStep(
        kind = NextStepKind.fromWire(kind),
        reason = NextStepReason.fromWire(reason),
        branchKey = branchKey,
        lessonId = lessonId,
        jobId = jobId,
        availableAt = availableAt?.let { runCatching { OffsetDateTime.parse(it).toInstant() }.getOrNull() },
        dueCount = dueCount,
        via = ways,
        defaultVia = StepVia.fromWire(defaultVia)?.takeIf { it in ways },
    )
}

/** A body that is neither a lesson job nor a chat session is a malformed answer: the caller sees an unexpected failure. */
internal fun StartStepResponseDto.toModel(): StartedStep =
    when {
        via == "chat" && session != null -> StartedStep.Chat(session.toModel())
        job != null -> StartedStep.Lesson(job.toModel())
        else -> error("start answered neither a job nor a session")
    }
