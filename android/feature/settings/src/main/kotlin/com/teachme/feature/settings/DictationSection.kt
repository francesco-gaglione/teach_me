package com.teachme.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CollectionInfo
import androidx.compose.ui.semantics.CollectionItemInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.collectionInfo
import androidx.compose.ui.semantics.collectionItemInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.TeachCard
import com.teachme.core.designsystem.components.TeachIcon
import com.teachme.core.designsystem.components.TeachSwitchRow
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.designsystem.components.focusRing
import com.teachme.core.designsystem.components.rememberInteractionState
import com.teachme.core.model.DictationLanguage
import com.teachme.core.model.ElevenLabsEngineId
import com.teachme.core.model.LocalEngineId
import com.teachme.core.model.SttEngine

/** Taps of the "Dettatura" section. */
data class DictationActions(
    val onEnabled: (Boolean) -> Unit = {},
    val onLanguage: (DictationLanguage) -> Unit = {},
    val onEngine: (String) -> Unit = {},
)

@Composable
private fun SttEngine.label(): String =
    when {
        id == LocalEngineId -> stringResource(R.string.settings_dictation_engine_local)
        id == ElevenLabsEngineId -> stringResource(R.string.settings_dictation_engine_elevenlabs)
        external -> stringResource(R.string.settings_dictation_engine_unknown_cloud, id)
        else -> id
    }

/** What TalkBack reads for the row: the cloud rows say "external service" so the privacy meaning is not lost. */
@Composable
private fun SttEngine.spokenLabel(isDefault: Boolean): String {
    val name =
        when {
            id == LocalEngineId -> stringResource(R.string.settings_dictation_engine_local)
            id == ElevenLabsEngineId -> stringResource(R.string.settings_dictation_engine_elevenlabs_name)
            else -> id
        }
    val base = if (external) stringResource(R.string.settings_dictation_engine_external_cd, name) else name
    return if (isDefault) stringResource(R.string.settings_dictation_engine_default_cd, base) else base
}

@Composable
private fun engineNotice(state: DictationUiState): String {
    val engine = state.engines.firstOrNull { it.id == state.effectiveEngine }
    return when {
        engine == null || !engine.external -> stringResource(R.string.settings_dictation_notice_local)
        engine.id == ElevenLabsEngineId ->
            stringResource(
                if (state.hasLocalFallback) {
                    R.string.settings_dictation_notice_elevenlabs_fallback
                } else {
                    R.string.settings_dictation_notice_elevenlabs
                },
            )
        else ->
            stringResource(
                if (state.hasLocalFallback) {
                    R.string.settings_dictation_notice_external_fallback
                } else {
                    R.string.settings_dictation_notice_external
                },
            )
    }
}

private fun DictationLanguage.nameRes(): Int =
    when (this) {
        DictationLanguage.Automatic -> R.string.settings_dictation_lang_auto
        DictationLanguage.Italian -> R.string.settings_dictation_lang_it
        DictationLanguage.English -> R.string.settings_dictation_lang_en
        DictationLanguage.Spanish -> R.string.settings_dictation_lang_es
        DictationLanguage.French -> R.string.settings_dictation_lang_fr
        DictationLanguage.German -> R.string.settings_dictation_lang_de
        DictationLanguage.Portuguese -> R.string.settings_dictation_lang_pt
    }

/** Content of the "Dettatura" card: the switch, then (only while it is on) the language. The caller draws the title. */
@Composable
internal fun DictationCard(
    state: DictationUiState,
    actions: DictationActions,
) {
    TeachCard(Modifier.fillMaxWidth()) {
        Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm)) {
            TeachSwitchRow(
                label = stringResource(R.string.settings_dictation_switch),
                checked = state.enabled,
                onCheckedChange = actions.onEnabled,
                subtitle = stringResource(R.string.settings_dictation_switch_note),
            )
            if (state.enabled) {
                if (state.showEngineChoice) EngineChoice(state, actions.onEngine)
                if (state.effectiveEngine != null) EngineNotice(engineNotice(state))
                LanguageChoice(state.language, actions.onLanguage)
            }
        }
    }
}

@Composable
private fun EngineChoice(
    state: DictationUiState,
    onSelect: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm)) {
        TeachText(
            stringResource(R.string.settings_dictation_engine),
            modifier = Modifier.semantics { heading() },
            style = TeachTheme.typography.ui.label,
            color = TeachTheme.colors.ink,
        )
        Column(
            Modifier
                .selectableGroup()
                .semantics { collectionInfo = CollectionInfo(rowCount = state.engines.size, columnCount = 1) },
        ) {
            state.engines.forEachIndexed { index, engine ->
                val isDefault = engine.id == state.defaultEngine
                ChoiceRow(
                    label = engine.label(),
                    selected = engine.id == state.effectiveEngine,
                    spoken = engine.spokenLabel(isDefault),
                    index = index,
                    tag = if (isDefault) stringResource(R.string.settings_dictation_engine_default) else null,
                ) { onSelect(engine.id) }
            }
        }
    }
}

/** Where the audio goes now (follows the effective engine). Info, never a warning; a polite live region. */
@Composable
internal fun EngineNotice(text: String) {
    Row(
        Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs),
    ) {
        TeachIcon(
            TeachIcons.Info,
            contentDescription = null,
            tint = TeachTheme.colors.inkSoft,
            size = TeachTheme.layout.iconSizeSmall,
        )
        TeachText(text, style = TeachTheme.typography.ui.bodyS, color = TeachTheme.colors.inkSoft)
    }
}

@Composable
private fun LanguageChoice(
    selected: DictationLanguage,
    onSelect: (DictationLanguage) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm)) {
        TeachText(
            stringResource(R.string.settings_dictation_language),
            modifier = Modifier.semantics { heading() },
            style = TeachTheme.typography.ui.label,
            color = TeachTheme.colors.ink,
        )
        Column(Modifier.selectableGroup()) {
            DictationLanguage.entries.forEach { language ->
                ChoiceRow(stringResource(language.nameRes()), language == selected) { onSelect(language) }
            }
        }
        TeachText(
            stringResource(R.string.settings_dictation_language_note),
            style = TeachTheme.typography.ui.bodyS,
            color = TeachTheme.colors.inkSoft,
        )
    }
}

/** Selected is shown by the radio icon, an `accentSoft` fill and the spoken state, not by color alone. */
@Composable
internal fun ChoiceRow(
    label: String,
    selected: Boolean,
    spoken: String? = null,
    index: Int? = null,
    tag: String? = null,
    onSelect: () -> Unit,
) {
    val colors = TeachTheme.colors
    val shape = TeachTheme.shapes.md
    val interaction = rememberInteractionState()
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = TeachTheme.layout.choiceMinHeight)
            .background(if (selected) colors.accentSoft else Color.Transparent, shape)
            .focusRing(interaction.focused, shape)
            .selectable(
                selected = selected,
                interactionSource = interaction.source,
                indication = null,
                role = Role.RadioButton,
                onClick = onSelect,
            ).semantics {
                if (spoken != null) contentDescription = spoken
                if (index != null) collectionItemInfo = CollectionItemInfo(index, 1, 0, 1)
            }.padding(start = TeachTheme.spacing.sm, end = TeachTheme.spacing.sm),
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TeachIcon(
            if (selected) TeachIcons.CircleDot else TeachIcons.Circle,
            contentDescription = null,
            tint = if (selected) colors.accent else colors.border,
        )
        TeachText(label, modifier = Modifier.weight(1f), style = TeachTheme.typography.ui.bodyL, color = colors.ink)
        if (tag != null) TeachText(tag, style = TeachTheme.typography.ui.label, color = colors.inkSoft)
    }
}

// region Previews

@Composable
private fun PreviewHost(
    state: DictationUiState,
    dark: Boolean = false,
) {
    TeachTheme(darkTheme = dark) {
        Box(Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md)) {
            DictationCard(state, DictationActions())
        }
    }
}

@Preview(name = "Dictation on", showBackground = true)
@Composable
private fun PreviewDictationOn() = PreviewHost(DictationUiState(visible = true))

@Preview(name = "Dictation on, Italian", showBackground = true)
@Composable
private fun PreviewDictationItalian() =
    PreviewHost(DictationUiState(visible = true, language = DictationLanguage.Italian))

@Preview(name = "Dictation off", showBackground = true)
@Composable
private fun PreviewDictationOff() = PreviewHost(DictationUiState(visible = true, enabled = false))

private val TwoEngines = listOf(SttEngine(LocalEngineId, false), SttEngine(ElevenLabsEngineId, true))

private fun twoEngines(effective: String) =
    DictationUiState(
        visible = true,
        engines = TwoEngines,
        defaultEngine = LocalEngineId,
        effectiveEngine = effective,
        effectiveIsExternal = effective == ElevenLabsEngineId,
        hasLocalFallback = true,
    )

@Preview(name = "Engine local (default)", showBackground = true)
@Composable
private fun PreviewEngineLocal() = PreviewHost(twoEngines(LocalEngineId))

@Preview(name = "Engine cloud chosen", showBackground = true)
@Composable
private fun PreviewEngineCloud() = PreviewHost(twoEngines(ElevenLabsEngineId).copy(selectedEngine = ElevenLabsEngineId))

@Preview(name = "Engine cloud dark", showBackground = true)
@Composable
private fun PreviewEngineCloudDark() = PreviewHost(twoEngines(ElevenLabsEngineId), dark = true)

@Preview(name = "Engine cloud only", showBackground = true)
@Composable
private fun PreviewEngineCloudOnly() =
    PreviewHost(
        DictationUiState(
            visible = true,
            engines = listOf(SttEngine(ElevenLabsEngineId, true)),
            defaultEngine = ElevenLabsEngineId,
            effectiveEngine = ElevenLabsEngineId,
            effectiveIsExternal = true,
        ),
    )

@Preview(name = "Dictation dark", showBackground = true)
@Composable
private fun PreviewDictationDark() = PreviewHost(DictationUiState(visible = true), dark = true)

@Preview(name = "Dictation font 1.5", showBackground = true, fontScale = 1.5f)
@Composable
private fun PreviewDictationLargeFont() = PreviewHost(DictationUiState(visible = true))

// endregion
