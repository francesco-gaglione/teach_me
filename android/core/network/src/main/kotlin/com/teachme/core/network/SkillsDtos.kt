package com.teachme.core.network

import com.teachme.core.model.BranchStatus
import com.teachme.core.model.FinalAssessment
import com.teachme.core.model.FinalAssessmentStatus
import com.teachme.core.model.Skill
import com.teachme.core.model.SkillBranch
import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.SkillStatus
import com.teachme.core.model.SkillStructure
import com.teachme.core.model.TutoringMode
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.time.Instant
import java.time.OffsetDateTime

private const val MAX_LEVEL = 5
private const val MAX_PERCENT = 100

@Serializable
internal data class ConfirmSkillsRequest(
    val version: Int,
)

@Serializable
internal data class SkillDto(
    val key: String,
    @SerialName("branch_key") val branchKey: String = "",
    val name: String,
    val description: String = "",
    val position: Int = 0,
    val status: String? = null,
    val level: Int = 0,
    @SerialName("peak_level") val peakLevel: Int? = null,
    val estimated: Boolean = false,
    val percent: Int = 0,
    @SerialName("below_target") val belowTarget: Boolean = false,
)

@Serializable
internal data class SkillBranchDto(
    val key: String,
    val name: String,
    val position: Int = 0,
    val status: String? = null,
    @SerialName("average_percent") val averagePercent: Int,
    @SerialName("weakest_skill_key") val weakestSkillKey: String? = null,
    val skills: List<SkillDto> = emptyList(),
)

@Serializable
internal data class FinalAssessmentDto(
    val status: String? = null,
    @SerialName("available_at") val availableAt: String? = null,
)

@Serializable
internal data class SkillMapDto(
    @SerialName("topic_id") val topicId: String,
    val version: Int? = null,
    val status: String,
    val structure: String? = null,
    @SerialName("tutoring_mode") val tutoringMode: String? = null,
    @SerialName("target_level") val targetLevel: Int,
    val completion: String? = null,
    val branches: List<SkillBranchDto> = emptyList(),
    @SerialName("average_percent") val averagePercent: Int,
    @SerialName("final_assessment") val finalAssessment: FinalAssessmentDto? = null,
    @SerialName("job_id") val jobId: String? = null,
)

/** An unknown status is drawn as a retired skill would be: never as a row to work on. */
internal fun SkillDto.toModel() =
    Skill(
        key = key,
        branchKey = branchKey,
        name = name,
        description = description,
        position = position,
        status = if (status == null || status == "active") SkillStatus.Active else SkillStatus.Retired,
        level = level.coerceIn(0, MAX_LEVEL),
        peakLevel = (peakLevel ?: level).coerceIn(0, MAX_LEVEL),
        estimated = estimated,
        percent = percent.coerceIn(0, MAX_PERCENT),
        belowTarget = belowTarget,
    )

/** An unknown branch status is read as `not_started` (skill-map.md section 5.3). */
internal fun SkillBranchDto.toModel() =
    SkillBranch(
        key = key,
        name = name,
        position = position,
        status =
            when (status) {
                "diagnosing" -> BranchStatus.Diagnosing
                "learning" -> BranchStatus.Learning
                "assessment_ready" -> BranchStatus.AssessmentReady
                "passed" -> BranchStatus.Passed
                else -> BranchStatus.NotStarted
            },
        averagePercent = averagePercent.coerceIn(0, MAX_PERCENT),
        weakestSkillKey = weakestSkillKey,
        skills = skills.map { it.toModel() }.sortedWith(compareBy({ !it.isActive }, { it.position })),
    )

internal fun SkillMapDto.toModel() =
    SkillMap(
        topicId = topicId,
        version = version,
        status = SkillMapStatus.fromWire(status),
        structure = if (structure == "flat") SkillStructure.Flat else SkillStructure.Tree,
        tutoringMode = if (tutoringMode == "standard") TutoringMode.Standard else TutoringMode.Socratic,
        targetLevel = targetLevel.coerceIn(1, MAX_LEVEL),
        completion =
            when (completion) {
                "completed" -> SkillCompletion.Completed
                "needs_recheck" -> SkillCompletion.NeedsRecheck
                else -> SkillCompletion.InProgress
            },
        branches = branches.map { it.toModel() }.sortedBy { it.position },
        averagePercent = averagePercent.coerceIn(0, MAX_PERCENT),
        finalAssessment =
            FinalAssessment(
                status =
                    when (finalAssessment?.status) {
                        "available" -> FinalAssessmentStatus.Available
                        "cooldown" -> FinalAssessmentStatus.Cooldown
                        "passed" -> FinalAssessmentStatus.Passed
                        else -> FinalAssessmentStatus.Locked
                    },
                availableAt = finalAssessment?.availableAt?.let(::parseSkillInstant),
            ),
        jobId = jobId,
    )

private fun parseSkillInstant(value: String): Instant? =
    runCatching {
        OffsetDateTime.parse(value).toInstant()
    }.getOrNull()
