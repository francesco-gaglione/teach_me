package com.teachme.core.network

import com.teachme.core.model.AssessmentKind
import com.teachme.core.model.SessionLevelChange
import com.teachme.core.model.SessionOpenedFrom
import com.teachme.core.model.SessionResult
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionStatus
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.time.OffsetDateTime

@Serializable
internal data class LevelChangeDto(
    @SerialName("skill_key") val skillKey: String,
    val from: Int = 0,
    val to: Int = 0,
)

@Serializable
internal data class SessionResultDto(
    val passed: Boolean? = null,
    @SerialName("level_changes") val levelChanges: List<LevelChangeDto> = emptyList(),
    @SerialName("pending_count") val pendingCount: Int = 0,
)

/** Enums are read as strings so a value added later never fails the decoding (it maps to `Unknown`). */
@Serializable
internal data class TutorSessionDto(
    val id: String,
    @SerialName("topic_id") val topicId: String,
    @SerialName("created_at") val createdAt: String,
    @SerialName("finished_at") val finishedAt: String? = null,
    val mode: String? = null,
    @SerialName("assessment_kind") val assessmentKind: String? = null,
    @SerialName("branch_key") val branchKey: String? = null,
    @SerialName("opened_from") val openedFrom: String? = null,
    val status: String? = null,
    val result: SessionResultDto? = null,
    @SerialName("preparation_job_id") val preparationJobId: String? = null,
)

@Serializable
internal data class OpenTutorSessionRequest(
    @SerialName("opened_from") val openedFrom: String,
)

internal fun TutorSessionDto.toModel() =
    TutorSession(
        id = id,
        topicId = topicId,
        createdAt = OffsetDateTime.parse(createdAt).toInstant(),
        finishedAt = finishedAt?.let { OffsetDateTime.parse(it).toInstant() },
        mode = TutorSessionMode.fromWire(mode),
        assessmentKind = AssessmentKind.fromWire(assessmentKind),
        branchKey = branchKey,
        openedFrom = SessionOpenedFrom.fromWire(openedFrom),
        status = TutorSessionStatus.fromWire(status),
        preparationJobId = preparationJobId,
        result =
            result?.let { r ->
                SessionResult(
                    r.passed,
                    r.levelChanges.map { SessionLevelChange(it.skillKey, it.from, it.to) },
                    r.pendingCount,
                )
            },
    )
