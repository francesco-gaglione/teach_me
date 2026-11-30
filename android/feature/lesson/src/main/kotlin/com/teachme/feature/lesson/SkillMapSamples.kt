package com.teachme.feature.lesson

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.BranchStatus
import com.teachme.core.model.FinalAssessment
import com.teachme.core.model.FinalAssessmentStatus
import com.teachme.core.model.LoadError
import com.teachme.core.model.Skill
import com.teachme.core.model.SkillBranch
import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.SkillStatus
import com.teachme.core.model.SkillStructure
import com.teachme.core.model.TutoringMode

/** Fixtures shared by the previews and the tests of the skill map. */
internal fun sampleSkill(
    key: String,
    name: String = key,
    branch: String = "main",
    level: Int = 0,
    peak: Int = level,
    estimated: Boolean = false,
    target: Int = 4,
    status: SkillStatus = SkillStatus.Active,
    position: Int = 0,
) = Skill(
    key = key,
    branchKey = branch,
    name = name,
    description = "Che cosa significa: $name.",
    position = position,
    status = status,
    level = level,
    peakLevel = peak,
    estimated = estimated,
    percent = (100.0 * minOf(level, target) / target).let { Math.round(it).toInt() },
    belowTarget = level < target,
)

internal fun sampleBranch(
    key: String,
    name: String,
    position: Int,
    status: BranchStatus,
    skills: List<Skill>,
    weakest: String? = skills.filter { it.isActive }.minByOrNull { it.level }?.key,
    percent: Int = skills.filter { it.isActive }.let { s -> if (s.isEmpty()) 0 else s.sumOf { it.percent } / s.size },
) = SkillBranch(key, name, position, status, percent, weakest, skills)

internal fun sampleMap(
    branches: List<SkillBranch>,
    status: SkillMapStatus = SkillMapStatus.Confirmed,
    structure: SkillStructure = SkillStructure.Tree,
    mode: TutoringMode = TutoringMode.Socratic,
    completion: SkillCompletion = SkillCompletion.InProgress,
    average: Int = 62,
    finalStatus: FinalAssessmentStatus = FinalAssessmentStatus.Locked,
    jobId: String? = null,
    version: Int? = 1,
) = SkillMap(
    topicId = "T1",
    version = version,
    status = status,
    structure = structure,
    tutoringMode = mode,
    targetLevel = 4,
    completion = completion,
    branches = branches,
    averagePercent = average,
    finalAssessment = FinalAssessment(finalStatus, null),
    jobId = jobId,
)

internal fun sampleTreeMap(): SkillMap =
    sampleMap(
        listOf(
            sampleBranch(
                "fundamentals",
                "Fondamenti del linguaggio",
                0,
                BranchStatus.Learning,
                listOf(
                    sampleSkill("own", "Ownership e borrowing", "fundamentals", level = 4),
                    sampleSkill("ref", "Borrowing e riferimenti", "fundamentals", level = 2, peak = 3, position = 1),
                    sampleSkill("life", "Lifetimes", "fundamentals", level = 1, position = 2),
                ),
                weakest = "life",
                percent = 62,
            ),
            sampleBranch(
                "types",
                "Tipi e tratti",
                1,
                BranchStatus.NotStarted,
                listOf(
                    sampleSkill("traits", "Tratti", "types"),
                    sampleSkill("generics", "Generici", "types", position = 1),
                ),
                percent = 0,
            ),
        ),
    )

internal fun sampleFlatMap(): SkillMap =
    sampleMap(
        listOf(
            sampleBranch(
                "main",
                "Rust",
                0,
                BranchStatus.Learning,
                listOf(
                    sampleSkill("own", "Ownership e borrowing", level = 3),
                    sampleSkill("est", "Pattern matching", level = 2, estimated = true, position = 1),
                ),
            ),
        ),
        structure = SkillStructure.Flat,
        average = 62,
    )

@Composable
private fun MapPreviewHost(
    map: SkillMap,
    paneVisible: Boolean = false,
    state: SkillMapUiState = SkillMapUiState(map = map, loading = false),
) {
    Column(Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md)) {
        SkillMapContent(
            state,
            topicReady = true,
            paneVisible = paneVisible,
            actions = SkillMapActions({}, {}, { _, _ -> }, {}, {}, {}, {}),
        )
    }
}

@Preview(name = "Tree light", showBackground = true, widthDp = 600, heightDp = 900)
@Composable
private fun TreeLightPreview() = TeachTheme(darkTheme = false) { MapPreviewHost(sampleTreeMap()) }

@Preview(name = "Tree dark", showBackground = true, widthDp = 600, heightDp = 900)
@Composable
private fun TreeDarkPreview() = TeachTheme(darkTheme = true) { MapPreviewHost(sampleTreeMap()) }

@Preview(name = "Flat light", showBackground = true, widthDp = 360, heightDp = 700)
@Composable
private fun FlatLightPreview() = TeachTheme(darkTheme = false) { MapPreviewHost(sampleFlatMap()) }

@Preview(name = "Needs recheck dark", showBackground = true, widthDp = 600, heightDp = 900)
@Composable
private fun RecheckDarkPreview() =
    TeachTheme(darkTheme = true) {
        MapPreviewHost(sampleTreeMap().copy(completion = SkillCompletion.NeedsRecheck))
    }

@Preview(name = "Proposed light", showBackground = true, widthDp = 600, heightDp = 400)
@Composable
private fun ProposedLightPreview() =
    TeachTheme(darkTheme = false) {
        MapPreviewHost(sampleTreeMap().copy(status = SkillMapStatus.Proposed))
    }

@Preview(name = "Proposed dark", showBackground = true, widthDp = 600, heightDp = 700)
@Composable
private fun ProposedDarkPreview() =
    TeachTheme(darkTheme = true) {
        MapPreviewHost(sampleTreeMap().copy(status = SkillMapStatus.Proposed))
    }

@Preview(name = "Proposed confirming", showBackground = true, widthDp = 360, heightDp = 800)
@Composable
private fun ProposedConfirmingPreview() {
    val map = sampleTreeMap().copy(status = SkillMapStatus.Proposed)
    TeachTheme(darkTheme = false) {
        MapPreviewHost(map, state = SkillMapUiState(map = map, loading = false, confirming = true))
    }
}

@Preview(name = "Proposed failed", showBackground = true, widthDp = 360, heightDp = 800)
@Composable
private fun ProposedFailedPreview() {
    val map = sampleTreeMap().copy(status = SkillMapStatus.Proposed)
    TeachTheme(darkTheme = false) {
        MapPreviewHost(map, state = SkillMapUiState(map = map, loading = false, confirmError = LoadError.Network))
    }
}

@Preview(name = "Generating light", showBackground = true, widthDp = 600, heightDp = 400)
@Composable
private fun GeneratingLightPreview() =
    TeachTheme(darkTheme = false) {
        MapPreviewHost(sampleMap(emptyList(), status = SkillMapStatus.Generating, version = null, jobId = "J1"))
    }
