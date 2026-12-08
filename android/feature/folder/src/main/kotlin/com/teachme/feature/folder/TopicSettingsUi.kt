package com.teachme.feature.folder

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.teachme.core.designsystem.LocalIsDark
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachConfirmDialog
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachIconButton
import com.teachme.core.designsystem.components.TeachSegmentedSwitch
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.TeachTopBar
import com.teachme.core.designsystem.components.focusRing
import com.teachme.core.designsystem.components.rememberInteractionState
import com.teachme.core.designsystem.components.teachScrim
import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillsState
import com.teachme.core.model.Topic
import com.teachme.core.model.TopicState
import com.teachme.core.model.TutoringMode
import kotlinx.coroutines.delay
import java.time.Instant

// Constants of topic-settings.md section 9 (code only, no change to tokens.json).
internal val ModeOptionMinHeight = 96.dp
internal const val CONSEQUENCES_DEBOUNCE_MS = 300L
internal val IntroIconCircle = 40.dp
internal val SettingsSheetWidth = 480.dp
private val ModeCheckIconSize = 18.dp
private val RadioSize = 24.dp
private val RadioDotSize = 12.dp
private const val PAGE_FROM_FONT_SCALE = 2f
private const val SHEET_MAX_HEIGHT_FRACTION = 0.9f

// --- shell -------------------------------------------------------------------------------------------------------------

/** A centred sheet on a wide window at normal font size, a full-window page otherwise (topic-settings.md section 3). */
@Composable
private fun rememberUseSheet(): Boolean {
    val density = LocalDensity.current
    val widthDp =
        with(density) {
            LocalWindowInfo.current.containerSize.width
                .toDp()
        }
    return widthDp >= TeachTheme.layout.compactMaxWidth && density.fontScale < PAGE_FROM_FONT_SCALE
}

/**
 * The shell shared by the settings and the introduction. With a [title] the header carries it; without one only the
 * close button. [footer] sits at the end of the content in the sheet and anchored above the keyboard on the page.
 */
@Composable
internal fun TopicOverlayShell(
    title: String?,
    paneTitle: String,
    onClose: () -> Unit,
    footer: (@Composable ColumnScope.() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val sheet = rememberUseSheet()
    val colors = TeachTheme.colors
    val closeLabel = stringResource(R.string.settings_close)
    Dialog(
        onDismissRequest = onClose,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        if (sheet) {
            val shape = TeachTheme.shapes.lg
            val shadow = TeachTheme.elevation.overlay
            val shadowAlpha = if (LocalIsDark.current) shadow.alphaDark else shadow.alphaLight
            BoxWithConstraints(
                Modifier
                    .fillMaxSize()
                    .teachScrim()
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = onClose,
                    ).windowInsetsPadding(WindowInsets.safeDrawing),
                contentAlignment = Alignment.Center,
            ) {
                Column(
                    Modifier
                        .widthIn(max = SettingsSheetWidth)
                        .heightIn(max = maxHeight * SHEET_MAX_HEIGHT_FRACTION)
                        .shadow(
                            shadow.blur,
                            shape,
                            ambientColor = Color.Black.copy(shadowAlpha),
                            spotColor = Color.Black.copy(shadowAlpha),
                        ).background(colors.surfaceRaised, shape)
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = {},
                        ).semantics { this.paneTitle = paneTitle },
                ) {
                    Row(
                        Modifier.fillMaxWidth().padding(start = TeachTheme.spacing.lg, end = TeachTheme.spacing.xs),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (title != null) {
                            TeachText(
                                title,
                                Modifier.weight(1f).semantics { heading() },
                                style = TeachTheme.typography.ui.title2,
                                color = colors.ink,
                            )
                        } else {
                            Box(Modifier.weight(1f))
                        }
                        TeachIconButton(TeachIcons.X, closeLabel, onClose)
                    }
                    Column(
                        Modifier
                            .weight(1f, fill = false)
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = TeachTheme.spacing.lg, vertical = TeachTheme.spacing.sm),
                        verticalArrangement = Arrangement.spacedBy(TeachTheme.layout.blockGapTight),
                    ) {
                        content()
                        footer?.invoke(this)
                    }
                }
            }
        } else {
            Column(
                Modifier
                    .fillMaxSize()
                    .background(colors.bg)
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .semantics { this.paneTitle = paneTitle },
            ) {
                if (title != null) {
                    TeachTopBar(
                        title,
                        navigation = {
                            TeachIconButton(
                                TeachIcons.ChevronLeft,
                                stringResource(R.string.settings_back),
                                onClose,
                                tint = colors.ink,
                            )
                        },
                    )
                } else {
                    Row(Modifier.fillMaxWidth().padding(horizontal = TeachTheme.spacing.xxs)) {
                        TeachIconButton(TeachIcons.X, closeLabel, onClose)
                    }
                }
                Column(
                    Modifier
                        .weight(1f)
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = TeachTheme.spacing.md, vertical = TeachTheme.spacing.sm),
                    verticalArrangement = Arrangement.spacedBy(TeachTheme.layout.blockGapTight),
                    content = content,
                )
                if (footer != null) {
                    Column(
                        Modifier
                            .windowInsetsPadding(WindowInsets.ime)
                            .padding(horizontal = TeachTheme.spacing.md, vertical = TeachTheme.spacing.sm),
                        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
                        content = footer,
                    )
                }
            }
        }
    }
}

// --- settings ----------------------------------------------------------------------------------------------------------

/**
 * The settings of one Topic (topic-settings.md sections 3, 4, 6). [onClose] closes without saving: it is called after
 * "Scarta" when the draft differs from the saved values. The save itself is the owner's ([onSave]).
 */
@Composable
internal fun TopicSettingsOverlay(
    state: TopicSettingsUiState,
    onSelectMode: (TutoringMode) -> Unit,
    onSelectTarget: (Int) -> Unit,
    onSave: () -> Unit,
    onClose: () -> Unit,
    onOpenIntro: () -> Unit,
) {
    val saved = state.saved ?: return
    var confirmDiscard by rememberSaveable { mutableStateOf(false) }
    val requestClose = {
        if (!state.saving) {
            if (state.dirty) confirmDiscard = true else onClose()
        }
    }
    val title = stringResource(R.string.settings_title)
    val current = remember(saved, state.mode, state.target) { consequences(saved, state.mode, state.target) }
    // The panel updates live; the change is announced once the person stops choosing (300 ms).
    var shown by remember { mutableStateOf(current) }
    LaunchedEffect(current) {
        if (shown.isEmpty || current.isEmpty) {
            shown = current
        } else {
            delay(CONSEQUENCES_DEBOUNCE_MS)
            shown = current
        }
    }
    Box(
        Modifier.onPreviewKeyEvent { event ->
            val canSave = state.dirty && !state.saving
            if (canSave && event.type == KeyEventType.KeyDown && event.isCtrlPressed && event.key == Key.S) {
                onSave()
                true
            } else {
                false
            }
        },
    ) {
        TopicOverlayShell(
            title = title,
            paneTitle = title,
            onClose = requestClose,
            footer = { SaveBlock(state, onSave) },
        ) {
            SettingsBody(state, shown, onSelectMode, onSelectTarget, onOpenIntro)
        }
    }
    if (confirmDiscard) {
        TeachConfirmDialog(
            title = stringResource(R.string.settings_discard_title),
            body = stringResource(R.string.settings_discard_body),
            confirmLabel = stringResource(R.string.settings_discard_confirm),
            dismissLabel = stringResource(R.string.settings_discard_keep),
            onConfirm = {
                confirmDiscard = false
                onClose()
            },
            onDismiss = { confirmDiscard = false },
            destructive = true,
        )
    }
}

@Composable
private fun ColumnScope.SettingsBody(
    state: TopicSettingsUiState,
    consequences: Consequences,
    onSelectMode: (TutoringMode) -> Unit,
    onSelectTarget: (Int) -> Unit,
    onOpenIntro: () -> Unit,
) {
    val colors = TeachTheme.colors
    val saved = state.saved
    SectionHeading(stringResource(R.string.settings_section_mode))
    Column(
        Modifier.selectableGroup(),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
    ) {
        ModeOption(
            stringResource(R.string.mode_option_socratic_title),
            stringResource(R.string.mode_option_socratic_body),
            selected = state.mode == TutoringMode.Socratic,
            inUse = saved?.tutoringMode == TutoringMode.Socratic,
            onClick = { onSelectMode(TutoringMode.Socratic) },
        )
        ModeOption(
            stringResource(R.string.mode_option_standard_title),
            stringResource(R.string.mode_option_standard_body),
            selected = state.mode == TutoringMode.Standard,
            inUse = saved?.tutoringMode == TutoringMode.Standard,
            onClick = { onSelectMode(TutoringMode.Standard) },
        )
    }
    SectionHeading(stringResource(R.string.settings_section_target))
    TeachSegmentedSwitch(
        labels = listOf(TARGET_LEVEL_MIN.toString(), TARGET_LEVEL_MAX.toString()),
        selectedIndex = state.target - TARGET_LEVEL_MIN,
        onSelect = { onSelectTarget(TARGET_LEVEL_MIN + it) },
        descriptions =
            listOf(
                stringResource(R.string.settings_target_level_4),
                stringResource(R.string.settings_target_level_5),
            ),
        maxWidth = 240.dp,
    )
    TeachText(
        stringResource(
            if (state.target == TARGET_LEVEL_MAX) R.string.settings_target_line_5 else R.string.settings_target_line_4,
        ),
        style = TeachTheme.typography.ui.body,
        color = colors.ink,
    )
    if (!consequences.isEmpty) ConsequencesPanel(consequences)
    if (saved?.tutoringMode == TutoringMode.Socratic) {
        Box(Modifier.fillMaxWidth().size(width = 0.dp, height = TeachTheme.stroke.hairline).background(colors.border))
        TeachButton(
            stringResource(R.string.settings_how_it_works),
            onOpenIntro,
            variant = ButtonVariant.Text,
        )
    }
}

@Composable
private fun SectionHeading(text: String) {
    TeachText(
        text,
        Modifier.semantics { heading() },
        style = TeachTheme.typography.ui.title3,
        color = TeachTheme.colors.ink,
    )
}

/** "Cosa cambia": one idea per line, groups only when both controls changed (topic-settings.md section 4). */
@Composable
private fun ConsequencesPanel(consequences: Consequences) {
    val bothGroups = consequences.mode.isNotEmpty() && consequences.target.isNotEmpty()
    TeachStatusPanel(StatusVariant.Info, stringResource(R.string.consequence_title)) {
        Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
            if (consequences.nextLesson) Bullet(stringResource(R.string.consequence_next_lesson))
            if (consequences.mode.isNotEmpty()) {
                if (bothGroups) GroupLabel(stringResource(R.string.consequence_group_mode))
                consequences.mode.forEach { Bullet(stringResource(it)) }
            }
            if (consequences.target.isNotEmpty()) {
                if (bothGroups) GroupLabel(stringResource(R.string.consequence_group_target))
                consequences.target.forEach { Bullet(stringResource(it)) }
            }
        }
    }
}

@Composable
private fun GroupLabel(text: String) =
    TeachText(text, style = TeachTheme.typography.ui.label, color = TeachTheme.colors.ink)

@Composable
private fun Bullet(text: String) {
    Row(horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
        TeachText("•", style = TeachTheme.typography.ui.bodyL, color = TeachTheme.colors.ink)
        TeachText(text, Modifier.weight(1f), style = TeachTheme.typography.ui.bodyL, color = TeachTheme.colors.ink)
    }
}

@Composable
private fun ColumnScope.SaveBlock(
    state: TopicSettingsUiState,
    onSave: () -> Unit,
) {
    val colors = TeachTheme.colors
    state.error?.let { error ->
        TeachStatusPanel(
            StatusVariant.Danger,
            stringResource(
                if (error == SettingsSaveError.Network) {
                    R.string.settings_error_network
                } else {
                    R.string.settings_error_generic
                },
            ),
        ) {
            if (error == SettingsSaveError.Network) {
                TeachButton(stringResource(R.string.settings_error_retry), onSave, variant = ButtonVariant.Text)
            }
        }
    }
    TeachButton(
        stringResource(if (state.saving) R.string.settings_saving else R.string.settings_save),
        onSave,
        Modifier.fillMaxWidth(),
        enabled = state.dirty,
        loading = state.saving,
    )
    if (!state.dirty) {
        TeachText(
            stringResource(R.string.settings_save_hint),
            style = TeachTheme.typography.ui.bodyS,
            color = colors.inkSoft,
        )
    }
}

/** A radio the size of a card (topic-settings.md section 3.2): the selected one is not told by colour alone. */
@Composable
internal fun ModeOption(
    title: String,
    description: String,
    selected: Boolean,
    inUse: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = TeachTheme.colors
    val shape = TeachTheme.shapes.md
    val interaction = rememberInteractionState()
    val fill =
        when {
            interaction.pressed -> colors.surfacePressed
            selected -> colors.accentSoft
            else -> colors.surface
        }
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = ModeOptionMinHeight)
            .focusRing(interaction.focused, shape)
            .background(fill, shape)
            .border(
                if (selected) TeachTheme.stroke.selected else TeachTheme.stroke.control,
                if (selected) colors.accent else colors.border,
                shape,
            ).selectable(
                selected = selected,
                interactionSource = interaction.source,
                indication = null,
                role = Role.RadioButton,
                onClick = onClick,
            ).padding(TeachTheme.spacing.md),
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
    ) {
        Box(
            Modifier
                .size(RadioSize)
                .border(
                    if (selected) TeachTheme.stroke.selected else TeachTheme.stroke.control,
                    if (selected) colors.accent else colors.border,
                    TeachTheme.shapes.full,
                ),
            contentAlignment = Alignment.Center,
        ) {
            if (selected) {
                Box(Modifier.size(RadioDotSize).clip(TeachTheme.shapes.full).background(colors.accent))
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
            ) {
                TeachText(title, style = TeachTheme.typography.ui.title3, color = colors.ink)
                if (selected) TeachIcon(TeachIcons.Check, null, tint = colors.accent, size = ModeCheckIconSize)
                Box(Modifier.weight(1f))
                if (inUse) {
                    TeachIcon(TeachIcons.CircleDot, null, tint = colors.inkSoft, size = ModeCheckIconSize)
                    TeachText(
                        stringResource(R.string.mode_option_in_use),
                        style = TeachTheme.typography.ui.labelS,
                        color = colors.inkSoft,
                    )
                }
            }
            TeachText(description, style = TeachTheme.typography.ui.body, color = colors.ink)
        }
    }
}

// --- introduction ------------------------------------------------------------------------------------------------------

/** One idea of the sheet: [body] is one paragraph, or several lines (the numbered path of item 1). */
private data class IntroItem(
    val icon: Int,
    val title: Int,
    val body: List<Int>,
    /** The last item takes the target level of the Topic. */
    val takesTarget: Boolean = false,
)

/**
 * The four ideas (topic-settings.md section 5). Item 1 is the path (socratic-flow.md 5): the cycle of a branch, or, on a flat
 * map, the plain sequence; a map still unknown is drawn as branched.
 */
private fun introItems(flat: Boolean) =
    listOf(
        if (flat) {
            IntroItem(
                TeachIcons.Route,
                R.string.method_intro_item_1_title_flat,
                listOf(R.string.method_intro_item_1_body_flat),
            )
        } else {
            IntroItem(
                TeachIcons.Route,
                R.string.method_intro_item_1_title_branched,
                listOf(
                    R.string.method_intro_item_1_branched_lead,
                    R.string.method_intro_item_1_branched_step_1,
                    R.string.method_intro_item_1_branched_step_2,
                    R.string.method_intro_item_1_branched_step_3,
                    R.string.method_intro_item_1_branched_outro,
                ),
            )
        },
        IntroItem(
            TeachIcons.CornerDownRight,
            R.string.method_intro_item_2_title,
            listOf(R.string.method_intro_item_2_body),
        ),
        IntroItem(TeachIcons.Zap, R.string.method_intro_item_3_title, listOf(R.string.method_intro_item_3_body)),
        IntroItem(
            TeachIcons.Signal,
            R.string.method_intro_item_4_title,
            listOf(R.string.method_intro_item_4_body),
            true,
        ),
    )

/**
 * The introduction to the Socratic method (topic-settings.md section 5). Close, Back and the main button are the same
 * act ([onDone]); the way back to standard is offered only when it was opened by the switch ([IntroOrigin.canRevert]).
 */
@Composable
internal fun MethodIntroOverlay(
    targetLevel: Int,
    origin: IntroOrigin,
    onDone: () -> Unit,
    onRevert: () -> Unit,
    /** The map has one branch with no key: item 1 is "Il percorso" and says the plain sequence. */
    flat: Boolean = false,
) {
    val title = stringResource(R.string.method_intro_title)
    TopicOverlayShell(
        title = null,
        paneTitle = title,
        onClose = onDone,
        footer = { IntroFooter(origin, onDone, onRevert) },
    ) {
        IntroBody(title, targetLevel, flat)
    }
}

@Composable
private fun ColumnScope.IntroBody(
    title: String,
    targetLevel: Int,
    flat: Boolean = false,
) {
    val colors = TeachTheme.colors
    TeachText(
        title,
        Modifier.semantics { heading() },
        style = TeachTheme.typography.ui.title1,
        color = colors.ink,
    )
    TeachText(
        stringResource(R.string.method_intro_subtitle),
        style = TeachTheme.typography.ui.bodyL,
        color = colors.inkSoft,
    )
    val items = introItems(flat)
    items.forEachIndexed { index, item ->
        Row(
            Modifier.padding(top = TeachTheme.spacing.xs),
            horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
        ) {
            Box(
                Modifier.size(IntroIconCircle).clip(TeachTheme.shapes.full).background(colors.accentSoft),
                contentAlignment = Alignment.Center,
            ) {
                TeachIcon(item.icon, null, tint = colors.accent)
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
                TeachText(
                    "${index + 1}  ${stringResource(item.title)}",
                    Modifier.semantics { heading() },
                    style = TeachTheme.typography.ui.title3,
                    color = colors.ink,
                )
                item.body.forEach { body ->
                    TeachText(
                        if (item.takesTarget) stringResource(body, targetLevel) else stringResource(body),
                        style = TeachTheme.typography.reading.body,
                        color = colors.ink,
                    )
                }
            }
        }
    }
}

@Composable
private fun ColumnScope.IntroFooter(
    origin: IntroOrigin,
    onDone: () -> Unit,
    onRevert: () -> Unit,
) {
    TeachButton(
        stringResource(
            if (origin ==
                IntroOrigin.Reopened
            ) {
                R.string.method_intro_close
            } else {
                R.string.method_intro_continue
            },
        ),
        onDone,
        Modifier.fillMaxWidth().padding(top = TeachTheme.spacing.xs),
    )
    TeachText(
        stringResource(R.string.method_intro_note),
        style = TeachTheme.typography.ui.body,
        color = TeachTheme.colors.inkSoft,
    )
    if (origin.canRevert) {
        TeachButton(stringResource(R.string.method_intro_revert), onRevert, variant = ButtonVariant.Text)
    }
}

// --- previews ----------------------------------------------------------------------------------------------------------

private fun sampleTopic(
    mode: TutoringMode = TutoringMode.Standard,
    target: Int = 4,
) = Topic(
    "t1",
    "f1",
    "Rust",
    TopicState.Ready,
    Instant.EPOCH,
    Instant.EPOCH,
    tutoringMode = mode,
    targetLevel = target,
    completion = SkillCompletion.Completed,
    skillsState = SkillsState.Confirmed,
)

@Composable
private fun SettingsPreviewBody(state: TopicSettingsUiState) {
    val saved = state.saved ?: return
    Column(
        Modifier.background(TeachTheme.colors.surfaceRaised).padding(TeachTheme.spacing.lg),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.layout.blockGapTight),
    ) {
        SettingsBody(state, consequences(saved, state.mode, state.target), {}, {}, {})
        SaveBlock(state, {})
    }
}

private val unchangedPreview = TopicSettingsUiState(sampleTopic(), TutoringMode.Standard, 4)
private val changedPreview = TopicSettingsUiState(sampleTopic(), TutoringMode.Socratic, 5)

@Preview(name = "Settings unchanged light", showBackground = true, widthDp = 480)
@Composable
private fun SettingsUnchangedLightPreview() = TeachTheme(darkTheme = false) { SettingsPreviewBody(unchangedPreview) }

@Preview(name = "Settings changed light", showBackground = true, widthDp = 480, heightDp = 1200)
@Composable
private fun SettingsChangedLightPreview() = TeachTheme(darkTheme = false) { SettingsPreviewBody(changedPreview) }

@Preview(name = "Settings changed dark", showBackground = true, widthDp = 480, heightDp = 1200)
@Composable
private fun SettingsChangedDarkPreview() = TeachTheme(darkTheme = true) { SettingsPreviewBody(changedPreview) }

@Preview(name = "Settings error dark", showBackground = true, widthDp = 480, heightDp = 1200)
@Composable
private fun SettingsErrorDarkPreview() =
    TeachTheme(darkTheme = true) { SettingsPreviewBody(changedPreview.copy(error = SettingsSaveError.Network)) }

@Composable
private fun ModeOptionSamples() {
    Column(
        Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
    ) {
        ModeOption("Socratica", "Ti guido passo per passo.", selected = true, inUse = true, onClick = {})
        ModeOption("Standard", "Nessun percorso imposto.", selected = false, inUse = false, onClick = {})
    }
}

@Preview(name = "ModeOption light", showBackground = true, widthDp = 432)
@Composable
private fun ModeOptionLightPreview() = TeachTheme(darkTheme = false) { ModeOptionSamples() }

@Preview(name = "ModeOption dark", showBackground = true, widthDp = 432)
@Composable
private fun ModeOptionDarkPreview() = TeachTheme(darkTheme = true) { ModeOptionSamples() }

@Composable
private fun IntroPreviewBody(flat: Boolean = false) {
    Column(
        Modifier.background(TeachTheme.colors.surfaceRaised).padding(TeachTheme.spacing.lg),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.layout.blockGapTight),
    ) {
        IntroBody(stringResource(R.string.method_intro_title), 4, flat)
        IntroFooter(IntroOrigin.Switch, {}, {})
    }
}

@Preview(name = "Intro light", showBackground = true, widthDp = 480, heightDp = 1400)
@Composable
private fun IntroLightPreview() = TeachTheme(darkTheme = false) { IntroPreviewBody() }

@Preview(name = "Intro dark", showBackground = true, widthDp = 480, heightDp = 1400)
@Composable
private fun IntroDarkPreview() = TeachTheme(darkTheme = true) { IntroPreviewBody() }

@Preview(name = "Intro flat map light", showBackground = true, widthDp = 480, heightDp = 1400)
@Composable
private fun IntroFlatLightPreview() = TeachTheme(darkTheme = false) { IntroPreviewBody(flat = true) }
