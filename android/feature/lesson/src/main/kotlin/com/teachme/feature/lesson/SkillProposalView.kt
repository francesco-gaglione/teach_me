package com.teachme.feature.lesson

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachRowDivider
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.focusRing
import com.teachme.core.designsystem.components.rememberInteractionState
import com.teachme.core.model.LoadError
import com.teachme.core.model.Skill
import com.teachme.core.model.SkillBranch
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillStructure
import com.teachme.core.ui.R as UiR

private val BRANCH_NUMBER_SIZE = 32.dp

/**
 * The decomposition awaiting confirmation, socratic mode (docs/design/screens/skill-map.md section 3.3): the panel with the
 * one primary action, then the shape of the proposal first (a header per branch with name and count, one branch open at a
 * time) and, in the open one, every skill with its name and description in full.
 */
@Composable
internal fun SkillProposal(
    map: SkillMap,
    state: SkillMapUiState,
    actions: SkillMapActions,
) {
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.layout.blockGap)) {
        ProposalPanel(map, state, actions)
        ProposalBranches(map, state, actions)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ProposalPanel(
    map: SkillMap,
    state: SkillMapUiState,
    actions: SkillMapActions,
) {
    val skills = map.activeSkillCount
    val skillsText = pluralStringResource(R.plurals.skillmap_proposal_skills, skills, skills)
    val tree = map.structure == SkillStructure.Tree
    val body =
        if (tree) {
            val branches = map.branches.size
            stringResource(
                R.string.skillmap_proposal_body_tree,
                pluralStringResource(R.plurals.skillmap_proposal_branches, branches, branches),
                skillsText,
            )
        } else {
            stringResource(R.string.skillmap_proposal_body_flat, skillsText)
        }
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm)) {
        TeachStatusPanel(StatusVariant.Info, stringResource(R.string.skillmap_proposal_title), body = body) {
            TeachText(
                stringResource(if (tree) R.string.skillmap_proposal_after else R.string.skillmap_proposal_after_flat),
                style = TeachTheme.typography.ui.bodyS,
                color = TeachTheme.colors.inkSoft,
            )
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
                verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                val confirmLabel =
                    if (state.confirming) R.string.skillmap_proposal_confirming else R.string.skillmap_proposal_confirm
                TeachButton(
                    stringResource(confirmLabel),
                    actions.onConfirm,
                    loading = state.confirming,
                    enabled = map.version != null,
                )
                TeachButton(
                    stringResource(R.string.skillmap_proposal_change),
                    actions.onChangeSomething,
                    variant = ButtonVariant.Text,
                )
            }
        }
        state.confirmError?.let { ConfirmFailed(it) }
    }
}

/** Not a changed proposal (that is a toast and a reload): the request failed, the button stays to try again. */
@Composable
private fun ConfirmFailed(error: LoadError) {
    TeachStatusPanel(
        StatusVariant.Danger,
        stringResource(R.string.skillmap_proposal_failed_title),
        body =
            stringResource(
                when (error) {
                    LoadError.Network, LoadError.Unauthorized -> UiR.string.ui_load_network_body
                    LoadError.Server -> UiR.string.ui_load_server_body
                },
            ),
    )
}

@Composable
private fun ProposalBranches(
    map: SkillMap,
    state: SkillMapUiState,
    actions: SkillMapActions,
) {
    val defaultOpen = remember(map) { initialOpenBranches(map) }
    val showLevels = map.branches.any { b -> b.activeSkills.any { it.level > 0 || it.estimated } }
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md)) {
        if (map.structure == SkillStructure.Flat) {
            map.branches.firstOrNull()?.let { branch ->
                BranchCard { ProposalSkills(branch, map.targetLevel, showLevels) }
            }
        } else {
            map.branches.forEach { branch ->
                val open = state.isOpen(branch.key, defaultOpen)
                BranchCard {
                    Column {
                        ProposalBranchHeader(branch, open) {
                            if (open) {
                                actions.onToggleBranch(branch.key, false)
                            } else {
                                // One branch open at a time: opening this one closes the one that was open.
                                map.branches
                                    .filter { it.key != branch.key && state.isOpen(it.key, defaultOpen) }
                                    .forEach { actions.onToggleBranch(it.key, false) }
                                actions.onToggleBranch(branch.key, true)
                            }
                        }
                        if (open) ProposalSkills(branch, map.targetLevel, showLevels)
                    }
                }
            }
        }
    }
}

/** Number, name and count only: no percentage and no status on a list nobody has been measured on yet. */
@Composable
private fun ProposalBranchHeader(
    branch: SkillBranch,
    expanded: Boolean,
    onToggle: () -> Unit,
) {
    val colors = TeachTheme.colors
    val number = branch.position + 1
    val count = branch.activeSkills.size
    val countText = pluralStringResource(R.plurals.skillmap_proposal_skills, count, count)
    val a11y =
        stringResource(R.string.skillmap_proposal_branch_a11y, number, branch.name, countText) +
            " " +
            stringResource(
                if (expanded) R.string.skillmap_branch_state_open else R.string.skillmap_branch_state_closed,
            ) +
            "."
    val interaction = rememberInteractionState()
    Row(
        Modifier
            .fillMaxWidth()
            .focusRing(interaction.focused, TeachTheme.shapes.md)
            .heightIn(min = BranchHeaderMinHeight)
            .clickable(
                interactionSource = interaction.source,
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
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(BRANCH_NUMBER_SIZE).background(colors.surfaceSunken, TeachTheme.shapes.full),
            contentAlignment = Alignment.Center,
        ) {
            TeachText(number.toString(), style = TeachTheme.typography.ui.label, color = colors.ink)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
            TeachText(branch.name, style = TeachTheme.typography.ui.title3, color = colors.ink)
            TeachText(countText, style = TeachTheme.typography.ui.bodyS, color = colors.inkSoft)
        }
        TeachIcon(if (expanded) TeachIcons.ChevronUp else TeachIcons.ChevronDown, null, tint = colors.inkSoft)
    }
}

@Composable
private fun ProposalSkills(
    branch: SkillBranch,
    target: Int,
    showLevels: Boolean,
) {
    Column {
        branch.activeSkills.forEachIndexed { index, skill ->
            if (index > 0) TeachRowDivider()
            ProposalSkill(skill, branch, target, showLevels)
        }
    }
}

/** The skill is the content to judge: name and description in full. A level line only when some skill has one. */
@Composable
private fun ProposalSkill(
    skill: Skill,
    branch: SkillBranch,
    target: Int,
    showLevel: Boolean,
) {
    val colors = TeachTheme.colors
    Column(
        Modifier.fillMaxWidth().padding(TeachTheme.spacing.md),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs),
    ) {
        TeachText(skill.name, style = TeachTheme.typography.ui.label, color = colors.ink)
        TeachText(skill.description, style = TeachTheme.typography.ui.body, color = colors.inkSoft)
        if (showLevel) {
            TeachText(
                levelLine(skill, skillLevelDisplay(skill, branch), target),
                style = TeachTheme.typography.ui.bodyS,
                color = colors.inkSoft,
            )
        }
    }
}
