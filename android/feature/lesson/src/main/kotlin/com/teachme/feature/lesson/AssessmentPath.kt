package com.teachme.feature.lesson

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.model.BranchStatus
import com.teachme.core.model.SkillBranch
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillStructure

/**
 * The per-branch cycle, one wording everywhere (socratic-flow.md 6): Diagnosi, Lezioni, Verifica del ramo, ramo
 * successivo (flat: Diagnosi, Lezioni, Verifica finale). It names stages, never quantities.
 */
internal enum class PathStage { Diagnostic, Lessons, BranchCheck, NextBranch, FinalCheck }

internal enum class StageState { Done, Now, Later }

/** Which sentence the diagnostic summary says under the placement (assessment-lessons.md 6.2, variants A to D). */
internal enum class PathVariant {
    /** A: branched, not the last branch. */
    NextBranch,

    /** B: the last branch. */
    LastBranch,

    /** C: a flat map. */
    Flat,

    /** D: the map could not be read, or the branch is not in it. */
    Unknown,
}

internal data class DiagnosticPath(
    val variant: PathVariant,
    /** The branch that was just diagnosed (variants A and B). */
    val branchName: String?,
) {
    /** The strip: the diagnosis is done, the lessons are now. D, with no map, has no later branch to name. */
    val stages: List<PathStage>
        get() =
            when (variant) {
                PathVariant.NextBranch ->
                    listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.BranchCheck, PathStage.NextBranch)
                PathVariant.LastBranch ->
                    listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.BranchCheck, PathStage.FinalCheck)
                PathVariant.Flat -> listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.FinalCheck)
                PathVariant.Unknown -> listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.BranchCheck)
            }
}

/** The key of the single branch of a flat map (skills.md section 3): a lesson of it is not "of a branch" for the reader. */
internal const val FLAT_BRANCH_KEY = "main"

/** Whether a lesson with this `branch_key` belongs to a branched map: set, and not the key of a flat map. */
internal fun isBranchedKey(branchKey: String?): Boolean = branchKey != null && branchKey != FLAT_BRANCH_KEY

/**
 * The next branch as the backend picks it (next_step.rs, current branch): the first by position, other than [branch],
 * that is still open. Open means it has an active skill and either is not passed yet or has an active skill below
 * [target] (a passed branch reopens when the target is raised). It may sit before [branch] (an earlier one still open).
 * Null: no branch is left.
 */
private fun SkillMap.nextBranchAfter(
    branch: SkillBranch,
    target: Int,
): SkillBranch? =
    branches
        .sortedBy { it.position }
        .firstOrNull {
            it.key != branch.key &&
                it.activeSkills.isNotEmpty() &&
                (it.status != BranchStatus.Passed || it.activeSkills.any { s -> s.level < target })
        }

/** The variant of the diagnostic summary for the branch [branchKey] of [map] (null: not read). */
internal fun diagnosticPath(
    map: SkillMap?,
    branchKey: String?,
): DiagnosticPath {
    if (map == null) return DiagnosticPath(PathVariant.Unknown, null)
    if (map.structure == SkillStructure.Flat) return DiagnosticPath(PathVariant.Flat, null)
    val branch = map.branches.firstOrNull { it.key == branchKey } ?: return DiagnosticPath(PathVariant.Unknown, null)
    val next = map.nextBranchAfter(branch, map.targetLevel)
    val variant = if (next == null) PathVariant.LastBranch else PathVariant.NextBranch
    return DiagnosticPath(variant, branch.name)
}

/** What a passed branch says about what comes next (assessment-lessons.md 6.3). */
internal sealed interface PassedNext {
    /** The next branch begins with its own diagnosis. */
    data class Branch(
        val name: String,
    ) : PassedNext

    /** Only the final assessment is left. */
    data object FinalCheck : PassedNext

    /** The map could not be read, or the branch is not in it. */
    data object Unknown : PassedNext
}

internal fun passedNext(
    map: SkillMap?,
    branchKey: String?,
): PassedNext {
    if (map == null) return PassedNext.Unknown
    if (map.structure == SkillStructure.Flat) return PassedNext.FinalCheck
    val branch = map.branches.firstOrNull { it.key == branchKey } ?: return PassedNext.Unknown
    return map.nextBranchAfter(branch, map.targetLevel)?.let { PassedNext.Branch(it.name) } ?: PassedNext.FinalCheck
}

/** A stage is done before the lessons, now at the lessons, later after. */
internal fun List<PathStage>.states(): List<StageState> =
    map {
        when (it) {
            PathStage.Diagnostic -> StageState.Done
            PathStage.Lessons -> StageState.Now
            else -> StageState.Later
        }
    }

private val STRIP_HORIZONTAL_MIN_WIDTH = 480.dp

@Composable
private fun PathStage.label() =
    stringResource(
        when (this) {
            PathStage.Diagnostic -> R.string.assessment_path_diagnostic
            PathStage.Lessons -> R.string.assessment_path_lessons
            PathStage.BranchCheck -> R.string.assessment_path_branch
            PathStage.NextBranch -> R.string.assessment_path_next
            PathStage.FinalCheck -> R.string.assessment_path_final
        },
    )

@Composable
private fun StageState.word() =
    stringResource(
        when (this) {
            StageState.Done -> R.string.assessment_path_done
            StageState.Now -> R.string.assessment_path_now
            StageState.Later -> R.string.assessment_path_later
        },
    )

/**
 * The strip of the cycle: words plus icon, never a bar or a count. Horizontal with a chevron between stages when the width
 * allows (480 dp inner), wrapping onto a second line when a larger font needs it, otherwise a vertical list. TalkBack reads one description for the whole strip:
 * "Diagnosi, fatta. Lezioni, ora. …"
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PathStrip(
    stages: List<PathStage>,
    modifier: Modifier = Modifier,
) {
    val states = stages.states()
    val labels = stages.map { it.label() }
    val words = states.map { it.word() }
    val read = labels.indices.joinToString(" ") { "${labels[it]}, ${words[it]}." }
    BoxWithConstraints(
        modifier
            .fillMaxWidth()
            .testTag("path-strip")
            .clearAndSetSemantics { contentDescription = read },
    ) {
        val horizontal = maxWidth >= STRIP_HORIZONTAL_MIN_WIDTH
        Column {
            if (horizontal) {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                    verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    stages.forEachIndexed { i, stage ->
                        // The chevron follows its stage, so a wrapped line never starts with one.
                        StageItem(stage, states[i])
                        if (i <
                            stages.lastIndex
                        ) {
                            TeachIcon(TeachIcons.ChevronRight, null, tint = TeachTheme.colors.inkSoft)
                        }
                    }
                }
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
                    stages.forEachIndexed { i, stage -> StageItem(stage, states[i]) }
                }
            }
        }
    }
}

@Composable
private fun StageItem(
    stage: PathStage,
    state: StageState,
) {
    val colors = TeachTheme.colors
    val ink = if (state == StageState.Later) colors.inkSoft else colors.ink
    Row(
        Modifier.testTag("path-stage-${stage.name}"),
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TeachIcon(
            when (state) {
                StageState.Done -> TeachIcons.Check
                StageState.Now -> TeachIcons.CircleDot
                StageState.Later -> TeachIcons.Circle
            },
            null,
            tint = ink,
            size = TeachTheme.layout.iconSizeSmall,
        )
        Column {
            TeachText(stage.label(), style = TeachTheme.typography.ui.bodyS, color = ink)
            TeachText(state.word(), style = TeachTheme.typography.ui.bodyS, color = colors.inkSoft)
        }
    }
}

/** The sentence under the strip, by variant (A to D). */
@Composable
internal fun DiagnosticPath.sentence(): String =
    when (variant) {
        PathVariant.NextBranch -> stringResource(R.string.assessment_path_a, branchName.orEmpty())
        PathVariant.LastBranch -> stringResource(R.string.assessment_path_b, branchName.orEmpty())
        PathVariant.Flat -> stringResource(R.string.assessment_path_c)
        PathVariant.Unknown -> stringResource(R.string.assessment_path_d)
    }

/** The strip and its sentence, drawn under "Le prossime lezioni partono da qui." (assessment-lessons.md 6.2). */
@Composable
internal fun DiagnosticPathBlock(path: DiagnosticPath) {
    Column(
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        modifier = Modifier.testTag("path-block"),
    ) {
        PathStrip(path.stages)
        TeachText(path.sentence(), style = TeachTheme.typography.ui.body, color = TeachTheme.colors.inkSoft)
    }
}

@Composable
private fun PathSamples(dark: Boolean) =
    TeachTheme(darkTheme = dark) {
        Column(
            Modifier.fillMaxWidth().background(TeachTheme.colors.surface).padding(TeachTheme.spacing.md),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md),
        ) {
            DiagnosticPathBlock(DiagnosticPath(PathVariant.NextBranch, "Fondamenti"))
            DiagnosticPathBlock(DiagnosticPath(PathVariant.LastBranch, "Tipi e tratti"))
            DiagnosticPathBlock(DiagnosticPath(PathVariant.Flat, null))
            DiagnosticPathBlock(DiagnosticPath(PathVariant.Unknown, null))
        }
    }

@Preview(name = "Path strip wide", widthDp = 600, showBackground = true)
@Composable
private fun PathWidePreview() = PathSamples(false)

@Preview(name = "Path strip narrow", widthDp = 360, showBackground = true)
@Composable
private fun PathNarrowPreview() = PathSamples(false)

@Preview(name = "Path strip dark", widthDp = 600, showBackground = true)
@Composable
private fun PathDarkPreview() = PathSamples(true)
