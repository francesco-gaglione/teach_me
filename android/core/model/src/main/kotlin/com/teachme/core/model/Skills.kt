package com.teachme.core.model

import java.time.Instant

/** `SkillMap.status` (docs/contracts/skills.md section 3). Anything else (e.g. `none`, section 10) is [Unknown]. */
enum class SkillMapStatus(
    val wire: String?,
) {
    Generating("generating"),
    Proposed("proposed"),
    Confirmed("confirmed"),
    Unknown(null),
    ;

    companion object {
        fun fromWire(value: String?): SkillMapStatus =
            entries.firstOrNull { it.wire != null && it.wire == value } ?: Unknown
    }
}

/** `flat`: one branch `main` whose header is not shown; `tree`: 2-5 branches. An unknown value is drawn as a tree. */
enum class SkillStructure { Flat, Tree }

enum class TutoringMode(
    val wire: String,
) {
    Socratic("socratic"),
    Standard("standard"),
    ;

    companion object {
        /** A lesson without the field, or with a value this app does not know, is [Standard]: it behaves as before. */
        fun lessonFromWire(value: String?): TutoringMode = entries.firstOrNull { it.wire == value } ?: Standard
    }
}

/** `SkillMap.completion` (folders-topics.md): an unknown value is drawn as in progress. */
enum class SkillCompletion { InProgress, Completed, NeedsRecheck }

enum class BranchStatus { NotStarted, Diagnosing, Learning, AssessmentReady, Passed }

enum class SkillStatus { Active, Retired }

/** `SkillMap.final_assessment.status`. An unknown value is drawn as [Locked]. */
enum class FinalAssessmentStatus { Locked, Available, Cooldown, Passed }

data class FinalAssessment(
    val status: FinalAssessmentStatus,
    val availableAt: Instant?,
)

/** One skill (contract section 5). `lastCheckedAt`, `levelChangedAt` and `recheckDueAt` are not read: they would cue surprise checks. */
data class Skill(
    val key: String,
    val branchKey: String,
    val name: String,
    val description: String,
    val position: Int,
    val status: SkillStatus,
    /** 0-5. */
    val level: Int,
    /** The highest level ever gained, 0-5. */
    val peakLevel: Int,
    /** The level comes from the estimate for existing topics (contract section 7.5). */
    val estimated: Boolean,
    /** 0-100, served by the backend: never recomputed on the device. */
    val percent: Int,
    val belowTarget: Boolean,
) {
    val isActive: Boolean get() = status == SkillStatus.Active
}

data class SkillBranch(
    val key: String,
    val name: String,
    val position: Int,
    val status: BranchStatus,
    /** 0-100, served by the backend. */
    val averagePercent: Int,
    val weakestSkillKey: String?,
    val skills: List<Skill>,
) {
    val activeSkills: List<Skill> get() = skills.filter { it.isActive }
    val retiredSkills: List<Skill> get() = skills.filter { !it.isActive }
    val weakestSkill: Skill? get() = weakestSkillKey?.let { key -> activeSkills.firstOrNull { it.key == key } }
}

/** `GET /topics/{id}/skills` (contract section 3). */
data class SkillMap(
    val topicId: String,
    /** Null while [status] is [SkillMapStatus.Generating]. */
    val version: Int?,
    val status: SkillMapStatus,
    val structure: SkillStructure,
    val tutoringMode: TutoringMode,
    val targetLevel: Int,
    val completion: SkillCompletion,
    val branches: List<SkillBranch>,
    /** 0-100, served by the backend: text only, never a bar. */
    val averagePercent: Int,
    val finalAssessment: FinalAssessment,
    val jobId: String?,
) {
    val activeSkillCount: Int get() = branches.sumOf { it.activeSkills.size }
    val hasEstimates: Boolean get() = branches.any { b -> b.activeSkills.any { it.estimated } }
    val allAtTarget: Boolean
        get() = activeSkillCount > 0 && branches.all { b -> b.activeSkills.none { it.belowTarget } }
}

/** The skills of a Topic (docs/contracts/skills.md). */
interface SkillsRepository {
    suspend fun getSkillMap(topicId: String): ApiResult<SkillMap>

    /** Confirms the proposed decomposition of [version]; `ApiFailure.Conflict` when it is not the open one. */
    suspend fun confirm(
        topicId: String,
        version: Int,
    ): ApiResult<SkillMap>
}
