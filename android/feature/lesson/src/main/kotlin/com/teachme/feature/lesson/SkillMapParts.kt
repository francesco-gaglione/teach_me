package com.teachme.feature.lesson

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.TeachDisclosure
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachRowDivider
import com.teachme.core.designsystem.components.TeachSurface
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.focusRing
import com.teachme.core.designsystem.components.rememberInteractionState
import com.teachme.core.model.BranchStatus
import com.teachme.core.model.Skill
import com.teachme.core.model.SkillBranch

// Constants of skill-map.md section 11 (code, not tokens).
internal val SkillRowMinHeight = 72.dp
internal val BranchHeaderMinHeight = 72.dp
internal val LevelMeterSegmentHeight = 8.dp
internal val LevelMeterSegmentMinWidth = 16.dp
internal val LevelMeterSegmentGap = 2.dp
internal val LevelMeterWidth = 120.dp
private val BranchNumberSize = 32.dp
private val BranchBarHeight = 4.dp

@Composable
internal fun levelName(level: Int): String =
    stringResource(
        when (level) {
            0 -> R.string.skill_level_0
            1 -> R.string.skill_level_1
            2 -> R.string.skill_level_2
            3 -> R.string.skill_level_3
            4 -> R.string.skill_level_4
            else -> R.string.skill_level_5
        },
    )

/**
 * A segmented bar, one segment per level up to the target (skill-map.md section 4.1). Never alone: the same value is written
 * next to it, so the bar is hidden from the accessibility tree.
 */
@Composable
internal fun LevelMeter(
    level: Int,
    target: Int,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val filled = minOf(level, target)
    Row(
        modifier.width(LevelMeterWidth).clearAndSetSemantics { },
        horizontalArrangement = Arrangement.spacedBy(LevelMeterSegmentGap),
    ) {
        repeat(target) { index ->
            val shape = TeachTheme.shapes.sm
            Box(
                Modifier
                    .weight(1f)
                    .widthIn(min = LevelMeterSegmentMinWidth)
                    .height(LevelMeterSegmentHeight)
                    .then(
                        if (index < filled) {
                            Modifier.background(colors.accent, shape)
                        } else {
                            Modifier
                                .background(colors.surface, shape)
                                .border(TeachTheme.stroke.hairline, colors.border, shape)
                        },
                    ),
            )
        }
    }
}

/** A 4 dp bar for the average of a branch (the only bar besides the meters, P9 revised). */
@Composable
internal fun BranchBar(
    percent: Int,
    modifier: Modifier = Modifier,
) {
    val shape = TeachTheme.shapes.sm
    Box(
        modifier
            .fillMaxWidth()
            .height(BranchBarHeight)
            .background(TeachTheme.colors.surfaceSunken, shape)
            .clearAndSetSemantics { },
    ) {
        if (percent > 0) {
            Box(
                Modifier
                    .fillMaxWidth(percent.coerceIn(0, 100) / 100f)
                    .fillMaxHeight()
                    .background(TeachTheme.colors.accent, shape),
            )
        }
    }
}

@Composable
internal fun levelLine(
    skill: Skill,
    display: SkillLevelDisplay,
    target: Int,
): String {
    val name = levelName(skill.level)
    val base =
        when (display) {
            SkillLevelDisplay.NotPlaced -> return stringResource(R.string.skillmap_not_placed)
            SkillLevelDisplay.Estimated -> stringResource(R.string.skillmap_level_line_estimated, skill.level, name)
            SkillLevelDisplay.Measured -> stringResource(R.string.skillmap_level_line, skill.level, name)
        }
    return if (!skill.belowTarget) stringResource(R.string.skillmap_level_line_at_target, base) else base
}

/** One active skill (skill-map.md section 4.2): one target, opens the sheet; description spoken as a whole. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun SkillRow(
    skill: Skill,
    branch: SkillBranch,
    target: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val display = skillLevelDisplay(skill, branch)
    val line = levelLine(skill, display, target)
    val atTarget = display != SkillLevelDisplay.NotPlaced && !skill.belowTarget
    val spoken = levelName(skill.level).replaceFirstChar { it.lowercase() }
    val a11y =
        buildList {
            add(
                when {
                    display == SkillLevelDisplay.NotPlaced ->
                        stringResource(
                            R.string.skillmap_row_a11y_not_placed,
                            skill.name,
                        )
                    skill.level > target ->
                        stringResource(
                            R.string.skillmap_row_a11y_above,
                            skill.name,
                            skill.level,
                            spoken,
                        )
                    else -> stringResource(R.string.skillmap_row_a11y, skill.name, skill.level, target, spoken)
                },
            )
            if (display == SkillLevelDisplay.Estimated) add(stringResource(R.string.skillmap_row_a11y_estimated))
            if (atTarget) add(stringResource(R.string.skillmap_row_a11y_at_target))
            if (display != SkillLevelDisplay.NotPlaced && skill.hasPeakAboveLevel()) {
                add(stringResource(R.string.skillmap_peak_note, skill.peakLevel))
            }
        }.joinToString(" ")
    val state = rememberInteractionState()
    Column(
        modifier
            .fillMaxWidth()
            .focusRing(state.focused, TeachTheme.shapes.md)
            .heightIn(min = SkillRowMinHeight)
            .clickable(
                interactionSource = state.source,
                indication = null,
                role = Role.Button,
                onClickLabel = stringResource(R.string.skillmap_row_details),
                onClick = onClick,
            ).semantics { contentDescription = a11y }
            .padding(horizontal = TeachTheme.spacing.md, vertical = TeachTheme.spacing.sm),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            TeachText(skill.name, Modifier.weight(1f), style = TeachTheme.typography.ui.bodyL, color = colors.ink)
            TeachIcon(TeachIcons.ChevronRight, null, tint = colors.inkSoft)
        }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            LevelMeter(if (display == SkillLevelDisplay.NotPlaced) 0 else skill.level, target)
            Row(
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TeachText(line, style = TeachTheme.typography.ui.bodyS, color = colors.inkSoft)
                if (atTarget) {
                    TeachIcon(TeachIcons.Check, null, tint = colors.correct, size = TeachTheme.layout.iconSizeSmall)
                }
            }
        }
        if (display == SkillLevelDisplay.Estimated) {
            NoteLine(TeachIcons.HelpCircle, stringResource(R.string.skillmap_estimated_note), colors.inkSoft)
        }
        if (display != SkillLevelDisplay.NotPlaced && skill.hasPeakAboveLevel()) {
            NoteLine(TeachIcons.History, stringResource(R.string.skillmap_peak_note, skill.peakLevel), colors.inkMuted)
        }
    }
}

@Composable
internal fun NoteLine(
    icon: Int,
    text: String,
    color: androidx.compose.ui.graphics.Color,
) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
        verticalAlignment = Alignment.Top,
    ) {
        TeachIcon(icon, null, tint = color, size = TeachTheme.layout.iconSizeSmall)
        TeachText(text, style = TeachTheme.typography.ui.bodyS, color = color)
    }
}

@Composable
private fun branchStatus(status: BranchStatus): Triple<Int, String, androidx.compose.ui.graphics.Color> {
    val colors = TeachTheme.colors
    return when (status) {
        BranchStatus.NotStarted ->
            Triple(TeachIcons.Circle, stringResource(R.string.skillmap_branch_not_started), colors.inkSoft)
        BranchStatus.Diagnosing ->
            Triple(TeachIcons.Search, stringResource(R.string.skillmap_branch_diagnosing), colors.inkSoft)
        BranchStatus.Learning ->
            Triple(TeachIcons.CircleDot, stringResource(R.string.skillmap_branch_learning), colors.accent)
        BranchStatus.AssessmentReady ->
            Triple(TeachIcons.ListChecks, stringResource(R.string.skillmap_branch_assessment_ready), colors.inkSoft)
        BranchStatus.Passed ->
            Triple(TeachIcons.CheckCircle, stringResource(R.string.skillmap_branch_passed), colors.correct)
    }
}

/** The header of a branch (skill-map.md section 5.3): number, name, status, average with its bar, weakest skill. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun BranchHeader(
    branch: SkillBranch,
    expanded: Boolean,
    onToggle: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val (icon, word, iconTint) = branchStatus(branch.status)
    val reinforce = branch.skillToReinforce()?.name
    val number = branch.position + 1
    val a11y =
        listOfNotNull(
            stringResource(R.string.skillmap_branch_a11y, number, branch.name, word, branch.averagePercent),
            reinforce?.let { stringResource(R.string.skillmap_branch_a11y_reinforce, it) },
            stringResource(
                if (expanded) R.string.skillmap_branch_state_open else R.string.skillmap_branch_state_closed,
            ) +
                ".",
        ).joinToString(" ")
    val state = rememberInteractionState()
    Row(
        modifier
            .fillMaxWidth()
            .focusRing(state.focused, TeachTheme.shapes.md)
            .heightIn(min = BranchHeaderMinHeight)
            .clickable(
                interactionSource = state.source,
                indication = null,
                role = Role.Button,
                onClickLabel =
                    stringResource(if (expanded) R.string.skillmap_branch_close else R.string.skillmap_branch_open),
                onClick = onToggle,
            ).semantics {
                heading()
                contentDescription = a11y
            }.padding(TeachTheme.spacing.md),
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
        verticalAlignment = Alignment.Top,
    ) {
        Box(
            Modifier.size(BranchNumberSize).background(colors.surfaceSunken, TeachTheme.shapes.full),
            contentAlignment = Alignment.Center,
        ) {
            TeachText(number.toString(), style = TeachTheme.typography.ui.label, color = colors.ink)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
            TeachText(branch.name, style = TeachTheme.typography.ui.title3, color = colors.ink)
            FlowRow(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs),
            ) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TeachIcon(icon, null, tint = iconTint, size = TeachTheme.layout.iconSizeSmall)
                    TeachText(word, style = TeachTheme.typography.ui.bodyS, color = colors.inkSoft)
                }
                TeachText(
                    stringResource(R.string.skillmap_percent, branch.averagePercent),
                    style = TeachTheme.typography.ui.label,
                    color = colors.ink,
                )
            }
            BranchBar(branch.averagePercent)
            if (reinforce != null) {
                NoteLine(
                    TeachIcons.Target,
                    stringResource(R.string.skillmap_branch_reinforce, reinforce),
                    colors.inkSoft,
                )
            }
        }
        TeachIcon(
            if (expanded) TeachIcons.ChevronUp else TeachIcons.ChevronDown,
            null,
            tint = colors.inkSoft,
        )
    }
}

/** The framed container of one branch (or of the single branch of a flat map). */
@Composable
internal fun BranchCard(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    TeachSurface(
        modifier.fillMaxWidth(),
        border = BorderStroke(TeachTheme.stroke.hairline, TeachTheme.colors.line),
        content = content,
    )
}

/** The active rows of a branch with hairlines between them, then the collapsed retired skills (section 4.5). */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun BranchRows(
    branch: SkillBranch,
    target: Int,
    retiredOpen: Boolean,
    onToggleRetired: () -> Unit,
    onOpenSkill: (Skill) -> Unit,
) {
    Column(Modifier.fillMaxWidth()) {
        branch.activeSkills.forEachIndexed { index, skill ->
            if (index > 0) TeachRowDivider()
            SkillRow(skill, branch, target, onClick = { onOpenSkill(skill) })
        }
        val retired = branch.retiredSkills
        if (retired.isNotEmpty()) {
            TeachRowDivider()
            Column(Modifier.padding(horizontal = TeachTheme.spacing.md, vertical = TeachTheme.spacing.xs)) {
                TeachDisclosure(
                    title = stringResource(R.string.skillmap_retired_title, retired.size),
                    expanded = retiredOpen,
                    onToggle = onToggleRetired,
                ) {
                    Column(Modifier.padding(top = TeachTheme.spacing.xs)) {
                        retired.forEach { skill -> RetiredRow(skill) }
                    }
                }
            }
        }
    }
}

@Composable
private fun RetiredRow(skill: Skill) {
    val colors = TeachTheme.colors
    Column(
        Modifier.fillMaxWidth().padding(vertical = TeachTheme.spacing.xs),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs),
    ) {
        TeachText(skill.name, style = TeachTheme.typography.ui.body, color = colors.inkSoft)
        TeachText(
            stringResource(R.string.skillmap_level_line, skill.level, levelName(skill.level)),
            style = TeachTheme.typography.ui.bodyS,
            color = colors.inkSoft,
        )
        TeachText(
            stringResource(R.string.skillmap_retired_note),
            style = TeachTheme.typography.ui.bodyS,
            color = colors.inkMuted,
        )
    }
}
