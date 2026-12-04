package com.teachme.feature.lesson

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.CardVariant
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachBottomSheet
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachCard
import com.teachme.core.designsystem.components.TeachDisclosure
import com.teachme.core.designsystem.components.TeachErrorState
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.model.FinalAssessmentStatus
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LoadError
import com.teachme.core.model.Skill
import com.teachme.core.model.SkillBranch
import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.SkillStructure
import com.teachme.core.model.TutoringMode
import kotlinx.coroutines.delay
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import com.teachme.core.ui.R as UiR

private const val SLOW_LOAD_MS = 8_000L
private val SKELETON_HEADER_HEIGHT = 72.dp

/** What the map can ask of its owner. */
@Immutable
class SkillMapActions(
    val onRetry: () -> Unit,
    val onRetryJob: () -> Unit,
    val onToggleBranch: (String, Boolean) -> Unit,
    /** "Cambia" and the note of a proposed map: the settings of the Topic (topic-settings.md section 2). */
    val onOpenSettings: () -> Unit,
    val onGoToLessons: () -> Unit,
    /** "Conferma le abilità": confirms the proposal on screen. */
    val onConfirm: () -> Unit,
    /** "Voglio cambiare qualcosa": to the chat, where a mission change is proposed. */
    val onChangeSomething: () -> Unit,
    /** "Come funziona il metodo": the introduction to the Socratic mode, re-read from the map. */
    val onOpenIntro: () -> Unit = {},
)

/** The font scale above which the switch stacks (skill-map.md section 11, StackAboveFontScale). */
internal const val STACK_ABOVE_FONT_SCALE = 1.3f

/**
 * The third voice of "Cosa sai" (docs/design/screens/skill-map.md). With [paneVisible] (>= 1100 dp) mode, target and legend
 * live in the context pane ([SkillMapPane]); otherwise they are the header row and a button at the end of the column.
 * Nothing is read from the backend while the Topic is not ready ([topicReady]).
 */
@Composable
fun SkillMapContent(
    state: SkillMapUiState,
    topicReady: Boolean,
    paneVisible: Boolean,
    actions: SkillMapActions,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(TeachTheme.layout.blockGap)) {
        val map = state.map
        when {
            !topicReady -> NotAvailable()
            map == null && state.error != null -> LoadFailed(state.error, actions.onRetry)
            map == null -> MapSkeleton(slowAfter = true)
            map.status == SkillMapStatus.Generating || map.status == SkillMapStatus.Unknown ->
                Generating(map, state, actions, paneVisible)
            map.branches.isEmpty() -> PrepareFailed(actions.onRetry)
            else -> {
                if (state.refreshFailed) RefreshFailed(actions.onRetry)
                MapBody(map, state, paneVisible, actions)
            }
        }
    }
}

@Composable
private fun NotAvailable() {
    TeachCard {
        Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
            TeachText(
                stringResource(R.string.skillmap_unavailable_title),
                Modifier.semantics { heading() },
                style = TeachTheme.typography.ui.title3,
            )
            TeachText(
                stringResource(R.string.skillmap_unavailable_body),
                style = TeachTheme.typography.ui.body,
                color = TeachTheme.colors.inkSoft,
            )
        }
    }
}

@Composable
private fun MapSkeleton(slowAfter: Boolean) {
    val description = stringResource(R.string.skillmap_loading_a11y)
    val loading = stringResource(R.string.progress_loading)
    var slow by remember { mutableStateOf(false) }
    LaunchedEffect(slowAfter) {
        if (slowAfter) {
            delay(SLOW_LOAD_MS)
            slow = true
        }
    }
    Column(
        Modifier.semantics(mergeDescendants = true) {
            contentDescription = description
            stateDescription = loading
        },
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md),
    ) {
        repeat(SKELETON_BRANCHES) {
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(SKELETON_HEADER_HEIGHT)
                    .background(TeachTheme.colors.surfaceSunken, TeachTheme.shapes.md),
            )
        }
        if (slow) {
            TeachText(
                stringResource(R.string.skillmap_loading_slow),
                style = TeachTheme.typography.ui.body,
                color = TeachTheme.colors.inkSoft,
            )
        }
    }
}

private const val SKELETON_BRANCHES = 2

@Composable
private fun LoadFailed(
    error: LoadError,
    onRetry: () -> Unit,
) {
    TeachErrorState(
        title = stringResource(R.string.skillmap_error_title),
        body =
            stringResource(
                when (error) {
                    LoadError.Network, LoadError.Unauthorized -> UiR.string.ui_load_network_body
                    LoadError.Server -> UiR.string.ui_load_server_body
                },
            ),
        primaryLabel = stringResource(R.string.skillmap_retry),
        onPrimary = onRetry,
    )
}

/** The map could not be prepared (no job after the reloads) or a confirmed map came back with no active skill. */
@Composable
private fun PrepareFailed(onRetry: () -> Unit) {
    TeachErrorState(
        title = stringResource(R.string.skillmap_error_prepare),
        body = stringResource(UiR.string.ui_load_server_body),
        primaryLabel = stringResource(R.string.skillmap_retry),
        onPrimary = onRetry,
    )
}

@Composable
private fun RefreshFailed(onRetry: () -> Unit) {
    TeachStatusPanel(StatusVariant.Danger, stringResource(R.string.skillmap_refresh_failed)) {
        TeachButton(stringResource(R.string.skillmap_retry), onRetry, variant = ButtonVariant.Text)
    }
}

// --- generating ---------------------------------------------------------------------------------------------------------

@Composable
private fun Generating(
    map: SkillMap,
    state: SkillMapUiState,
    actions: SkillMapActions,
    paneVisible: Boolean,
) {
    val job = state.job
    val hasLastMap = map.branches.isNotEmpty()
    when {
        job?.status == JobStatus.Failed -> {
            TeachStatusPanel(
                StatusVariant.Danger,
                stringResource(R.string.skillmap_job_failed_title),
                body = stringResource(R.string.skillmap_job_failed_body),
            ) {
                var details by rememberSaveable { mutableStateOf(false) }
                job.error?.message?.takeIf { it.isNotBlank() }?.let { message ->
                    TeachDisclosure(
                        title = stringResource(R.string.skillmap_job_failed_details),
                        expanded = details,
                        onToggle = { details = !details },
                    ) {
                        TeachText(message, style = TeachTheme.typography.ui.bodyS, color = TeachTheme.colors.ink)
                    }
                }
                TeachButton(
                    stringResource(if (state.retryingJob) R.string.skillmap_retrying else R.string.skillmap_retry),
                    actions.onRetryJob,
                    loading = state.retryingJob,
                )
            }
            if (hasLastMap) MapBody(map, state, paneVisible, actions)
        }
        state.gaveUp && !hasLastMap -> PrepareFailed(actions.onRetry)
        else -> {
            TeachStatusPanel(
                StatusVariant.Progress,
                stringResource(
                    if (hasLastMap) R.string.skillmap_regenerating_title else R.string.skillmap_generating_title,
                ),
                body = if (hasLastMap) null else stringResource(R.string.skillmap_generating_body),
            )
            if (hasLastMap) {
                MapBody(map, state, paneVisible, actions)
            } else {
                MapSkeleton(slowAfter = false)
            }
        }
    }
}

// --- the map ------------------------------------------------------------------------------------------------------------

@Composable
private fun MapBody(
    map: SkillMap,
    state: SkillMapUiState,
    paneVisible: Boolean,
    actions: SkillMapActions,
) {
    var legendOpen by rememberSaveable { mutableStateOf(false) }
    var sheetSkill by remember { mutableStateOf<Skill?>(null) }
    if (!paneVisible) ModeHeader(map, actions.onOpenSettings)
    val proposed = map.status == SkillMapStatus.Proposed
    if (proposed && map.tutoringMode == TutoringMode.Socratic) {
        SkillProposal(map, state, actions)
        return
    }
    if (proposed) UnconfirmedNote(actions.onOpenSettings)
    CompletionBanner(map)
    Summary(map)
    Branches(map, state, actions, onOpenSkill = { sheetSkill = it })
    if (map.status == SkillMapStatus.Confirmed) FinalAssessmentBlock(map, actions)
    if (map.tutoringMode == TutoringMode.Socratic) {
        TeachButton(stringResource(R.string.skillmap_how_it_works), actions.onOpenIntro, variant = ButtonVariant.Text)
    }
    if (!paneVisible) {
        TeachButton(
            stringResource(R.string.skillmap_legend_button),
            { legendOpen = true },
            variant = ButtonVariant.Text,
        )
    }
    if (legendOpen) {
        TeachBottomSheet(stringResource(R.string.skillmap_legend_title), { legendOpen = false }) {
            LevelsLegend(map.targetLevel, Modifier.padding(TeachTheme.spacing.md))
            TeachButton(
                stringResource(R.string.skillmap_sheet_close),
                { legendOpen = false },
                Modifier.padding(horizontal = TeachTheme.spacing.md),
                variant = ButtonVariant.Secondary,
            )
        }
    }
    sheetSkill?.let { open ->
        map.branches.firstOrNull { b -> b.skills.any { it.key == open.key } }?.let { branch ->
            SkillSheet(branch.skills.first { it.key == open.key }, map.targetLevel, branch) { sheetSkill = null }
        }
    }
}

@Composable
private fun UnconfirmedNote(onOpenSettings: () -> Unit) {
    TeachStatusPanel(
        StatusVariant.Info,
        stringResource(R.string.skillmap_unconfirmed_title),
        body = stringResource(R.string.skillmap_unconfirmed_body),
    ) {
        TeachButton(
            stringResource(R.string.skillmap_unconfirmed_settings),
            onOpenSettings,
            variant = ButtonVariant.Text,
        )
    }
}

@Composable
private fun ModeHeader(
    map: SkillMap,
    onOpenSettings: () -> Unit,
) {
    TeachCard(variant = CardVariant.Sunken) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            TeachText(
                stringResource(
                    if (map.tutoringMode == TutoringMode.Socratic) {
                        R.string.skillmap_mode_socratic
                    } else {
                        R.string.skillmap_mode_standard
                    },
                    map.targetLevel,
                ),
                Modifier.weight(1f),
                style = TeachTheme.typography.ui.body,
                color = TeachTheme.colors.ink,
            )
            TeachButton(stringResource(R.string.skillmap_change), onOpenSettings, variant = ButtonVariant.Text)
        }
    }
}

@Composable
private fun CompletionBanner(map: SkillMap) {
    when (map.completion) {
        SkillCompletion.InProgress -> Unit
        SkillCompletion.Completed ->
            TeachStatusPanel(
                StatusVariant.Tip,
                stringResource(R.string.skillmap_completed_title),
                body =
                    listOfNotNull(
                        stringResource(R.string.skillmap_completed_body),
                        stringResource(R.string.skillmap_completed_passed).takeIf {
                            map.tutoringMode == TutoringMode.Socratic &&
                                map.finalAssessment.status == FinalAssessmentStatus.Passed
                        },
                    ).joinToString(" "),
                icon = TeachIcons.CheckCircle,
            )
        // Never danger or warning: it is not a fault.
        SkillCompletion.NeedsRecheck ->
            TeachStatusPanel(
                StatusVariant.Info,
                stringResource(R.string.skillmap_recheck_title),
                body =
                    stringResource(
                        if (map.tutoringMode == TutoringMode.Standard) {
                            R.string.skillmap_recheck_body_standard
                        } else {
                            R.string.skillmap_recheck_body
                        },
                    ),
            )
    }
}

/** The percent of the whole topic: text only, never a bar (P9 revised); it is the backend's value. */
@Composable
private fun Summary(map: SkillMap) {
    val colors = TeachTheme.colors
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TeachText(
                stringResource(R.string.skillmap_summary_label),
                Modifier.semantics { heading() },
                style = TeachTheme.typography.ui.label,
                color = colors.ink,
            )
            val spoken = stringResource(R.string.skillmap_percent_a11y, map.averagePercent)
            TeachText(
                stringResource(R.string.skillmap_percent, map.averagePercent),
                Modifier.semantics { contentDescription = spoken },
                style = TeachTheme.typography.ui.title3,
                color = colors.ink,
            )
        }
        TeachText(
            stringResource(R.string.skillmap_summary_caption, map.targetLevel),
            style = TeachTheme.typography.ui.bodyS,
            color = colors.inkSoft,
        )
        if (map.allAtTarget) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TeachIcon(TeachIcons.CheckCircle, null, tint = colors.correct)
                TeachText(
                    stringResource(R.string.skillmap_all_at_target, map.targetLevel),
                    style = TeachTheme.typography.ui.body,
                    color = colors.ink,
                )
            }
        }
        if (map.hasEstimates) {
            TeachText(
                stringResource(R.string.skillmap_estimates_note),
                style = TeachTheme.typography.ui.body,
                color = colors.inkSoft,
            )
        }
        if (map.structure == SkillStructure.Tree) {
            TeachText(
                stringResource(
                    if (map.tutoringMode == TutoringMode.Socratic) {
                        R.string.skillmap_order_socratic
                    } else {
                        R.string.skillmap_order_standard
                    },
                ),
                style = TeachTheme.typography.ui.bodyS,
                color = colors.inkSoft,
            )
        }
    }
}

@Composable
private fun Branches(
    map: SkillMap,
    state: SkillMapUiState,
    actions: SkillMapActions,
    onOpenSkill: (Skill) -> Unit,
) {
    val defaultOpen = remember(map) { initialOpenBranches(map) }
    var retiredOpen by rememberSaveable { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md)) {
        if (map.structure == SkillStructure.Flat) {
            map.branches.firstOrNull()?.let { branch ->
                BranchCard {
                    BranchRows(branch, map.targetLevel, retiredOpen, { retiredOpen = !retiredOpen }, onOpenSkill)
                }
            }
        } else {
            map.branches.forEach { branch ->
                val open = state.isOpen(branch.key, defaultOpen)
                BranchCard {
                    Column {
                        BranchHeader(branch, open, onToggle = { actions.onToggleBranch(branch.key, !open) })
                        if (open) {
                            BranchRows(
                                branch,
                                map.targetLevel,
                                retiredOpen,
                                { retiredOpen = !retiredOpen },
                                onOpenSkill,
                            )
                        }
                    }
                }
            }
        }
    }
}

// --- skill sheet and legend -----------------------------------------------------------------------------------------------

@Composable
private fun SkillSheet(
    skill: Skill,
    target: Int,
    branch: SkillBranch,
    onDismiss: () -> Unit,
) {
    val colors = TeachTheme.colors
    val display = skillLevelDisplay(skill, branch)
    TeachBottomSheet(skill.name, onDismiss) {
        Column(
            Modifier.padding(TeachTheme.spacing.md),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
        ) {
            TeachText(skill.name, Modifier.semantics { heading() }, style = TeachTheme.typography.ui.title3)
            TeachText(skill.description, style = TeachTheme.typography.ui.bodyL, color = colors.ink)
            TeachText(levelLine(skill, display, target), style = TeachTheme.typography.ui.body, color = colors.inkSoft)
            if (display != SkillLevelDisplay.NotPlaced) {
                TeachText(
                    stringResource(R.string.skillmap_sheet_percent, skill.percent),
                    style = TeachTheme.typography.ui.body,
                    color = colors.inkSoft,
                )
            }
            if (display == SkillLevelDisplay.Estimated) {
                NoteLine(TeachIcons.HelpCircle, stringResource(R.string.skillmap_estimated_note), colors.inkSoft)
            }
            if (display != SkillLevelDisplay.NotPlaced && skill.hasPeakAboveLevel()) {
                NoteLine(
                    TeachIcons.History,
                    stringResource(R.string.skillmap_peak_note, skill.peakLevel),
                    colors.inkMuted,
                )
            }
            TeachText(
                stringResource(R.string.skillmap_legend_rule),
                style = TeachTheme.typography.ui.bodyS,
                color = colors.inkSoft,
            )
            TeachButton(stringResource(R.string.skillmap_sheet_close), onDismiss, variant = ButtonVariant.Secondary)
        }
    }
}

/** Six lines "0 Non lo conosci" ... "5 Sai insegnarlo", the target marked, and the rule of the demotion. */
@Composable
internal fun LevelsLegend(
    target: Int,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    Column(
        modifier,
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        TeachText(
            stringResource(R.string.skillmap_legend_title),
            Modifier.semantics { heading() },
            style = TeachTheme.typography.ui.label,
            color = colors.ink,
        )
        (0..MAX_LEVEL).forEach { level ->
            TeachText(
                stringResource(
                    if (level == target) R.string.skillmap_legend_target else R.string.skillmap_legend_line,
                    level,
                    levelName(level),
                ),
                style = TeachTheme.typography.ui.bodyS,
                color = if (level > target) colors.inkMuted else colors.inkSoft,
            )
        }
        TeachText(
            stringResource(R.string.skillmap_legend_rule),
            style = TeachTheme.typography.ui.bodyS,
            color = colors.inkSoft,
        )
    }
}

private const val MAX_LEVEL = 5

/** The context pane of the map (>= 1100 dp, skill-map.md section 5.4): mode and target, then the legend. */
@Composable
fun SkillMapPane(
    map: SkillMap?,
    onOpenSettings: () -> Unit,
    modifier: Modifier = Modifier,
    onOpenIntro: () -> Unit = {},
) {
    if (map == null || map.branches.isEmpty()) return
    val colors = TeachTheme.colors
    Column(modifier, verticalArrangement = Arrangement.spacedBy(TeachTheme.layout.blockGap)) {
        Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
            TeachText(
                stringResource(R.string.skillmap_pane_modes_title),
                Modifier.semantics { heading() },
                style = TeachTheme.typography.ui.label,
                color = colors.ink,
            )
            TeachText(
                stringResource(
                    if (map.tutoringMode == TutoringMode.Socratic) {
                        R.string.skillmap_pane_mode_socratic
                    } else {
                        R.string.skillmap_pane_mode_standard
                    },
                ),
                style = TeachTheme.typography.ui.body,
                color = colors.inkSoft,
            )
            TeachText(
                stringResource(R.string.skillmap_pane_target, map.targetLevel),
                style = TeachTheme.typography.ui.body,
                color = colors.inkSoft,
            )
            TeachButton(stringResource(R.string.skillmap_change), onOpenSettings, variant = ButtonVariant.Text)
            if (map.tutoringMode == TutoringMode.Socratic) {
                TeachButton(stringResource(R.string.skillmap_how_it_works), onOpenIntro, variant = ButtonVariant.Text)
            }
        }
        LevelsLegend(map.targetLevel)
    }
}

// --- final assessment --------------------------------------------------------------------------------------------------

@Composable
private fun FinalAssessmentBlock(
    map: SkillMap,
    actions: SkillMapActions,
) {
    val colors = TeachTheme.colors
    val assessment = map.finalAssessment
    val socratic = map.tutoringMode == TutoringMode.Socratic
    val optional = stringResource(R.string.skillmap_final_optional)
    val (icon, tint) =
        when (assessment.status) {
            FinalAssessmentStatus.Locked -> TeachIcons.Lock to colors.inkSoft
            FinalAssessmentStatus.Available -> TeachIcons.ListChecks to colors.ink
            FinalAssessmentStatus.Cooldown -> TeachIcons.Clock to colors.inkSoft
            FinalAssessmentStatus.Passed -> TeachIcons.CheckCircle to colors.correct
        }
    // A cooldown that has already ended: the state may have changed, read the map again (section 6.1).
    val ended =
        assessment.status == FinalAssessmentStatus.Cooldown && assessment.availableAt?.isBefore(Instant.now()) == true
    LaunchedEffect(assessment.availableAt, ended) { if (ended) actions.onRetry() }
    TeachCard(
        variant =
            if (assessment.status ==
                FinalAssessmentStatus.Available
            ) {
                CardVariant.Emphasis
            } else {
                CardVariant.Static
            },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TeachIcon(icon, null, tint = tint)
                TeachText(
                    stringResource(R.string.skillmap_final_title),
                    Modifier.semantics { heading() },
                    style = TeachTheme.typography.ui.title3,
                )
            }
            val body =
                when (assessment.status) {
                    FinalAssessmentStatus.Locked ->
                        listOfNotNull(
                            stringResource(R.string.skillmap_final_locked, map.targetLevel),
                            stringResource(R.string.skillmap_final_locked_branches)
                                .takeIf { socratic && map.structure == SkillStructure.Tree },
                            optional.takeIf { !socratic },
                        ).joinToString(" ")
                    FinalAssessmentStatus.Available ->
                        listOfNotNull(
                            stringResource(
                                if (map.structure == SkillStructure.Tree) {
                                    R.string.skillmap_final_available_tree
                                } else {
                                    R.string.skillmap_final_available_flat
                                },
                            ),
                            stringResource(R.string.skillmap_final_available_standard).takeIf { !socratic },
                        ).joinToString(" ")
                    FinalAssessmentStatus.Cooldown ->
                        listOfNotNull(
                            assessment.availableAt?.let {
                                stringResource(R.string.skillmap_final_cooldown, formatAvailableAt(it))
                            },
                            stringResource(R.string.skillmap_final_cooldown_note),
                        ).joinToString(" ")
                    FinalAssessmentStatus.Passed ->
                        listOf(
                            stringResource(R.string.skillmap_final_passed),
                            stringResource(R.string.skillmap_final_passed_note),
                        ).joinToString(" ")
                }
            TeachText(body, style = TeachTheme.typography.ui.body, color = colors.ink)
            // Socratic: informational, the assessment starts from the next step. Standard: the choice of how to start it
            // comes with the next-step stage.
            if (assessment.status == FinalAssessmentStatus.Available && socratic) {
                TeachButton(
                    stringResource(R.string.skillmap_final_next_step),
                    actions.onGoToLessons,
                    variant = ButtonVariant.Text,
                )
            }
        }
    }
}

/** "oggi alle 18:30", "domani alle 09:00", "il 3 dicembre alle 09:00": absolute, local zone, never a countdown. */
@Composable
internal fun formatAvailableAt(
    at: Instant,
    now: Instant = Instant.now(),
    zone: ZoneId = ZoneId.systemDefault(),
): String {
    val locale = LocalConfiguration.current.locales[0]
    val time = ZonedDateTime.ofInstant(at, zone).format(DateTimeFormatter.ofPattern("HH:mm", locale))
    return when (availableDay(at, now, zone)) {
        AvailableDay.Today -> stringResource(R.string.skillmap_when_today, time)
        AvailableDay.Tomorrow -> stringResource(R.string.skillmap_when_tomorrow, time)
        AvailableDay.Other ->
            stringResource(
                R.string.skillmap_when_date,
                ZonedDateTime.ofInstant(at, zone).format(DateTimeFormatter.ofPattern("d MMMM", locale)),
                time,
            )
    }
}
