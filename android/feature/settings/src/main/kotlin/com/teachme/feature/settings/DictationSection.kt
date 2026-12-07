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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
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

/** Taps of the "Dettatura" section. */
data class DictationActions(
    val onEnabled: (Boolean) -> Unit = {},
    val onLanguage: (DictationLanguage) -> Unit = {},
)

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
            if (state.enabled) LanguageChoice(state.language, actions.onLanguage)
        }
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
                LanguageRow(stringResource(language.nameRes()), language == selected) { onSelect(language) }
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
private fun LanguageRow(
    label: String,
    selected: Boolean,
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
            ).padding(start = TeachTheme.spacing.sm),
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TeachIcon(
            if (selected) TeachIcons.CircleDot else TeachIcons.Circle,
            contentDescription = null,
            tint = if (selected) colors.accent else colors.border,
        )
        TeachText(label, style = TeachTheme.typography.ui.bodyL, color = colors.ink)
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

@Preview(name = "Dictation dark", showBackground = true)
@Composable
private fun PreviewDictationDark() = PreviewHost(DictationUiState(visible = true), dark = true)

@Preview(name = "Dictation font 1.5", showBackground = true, fontScale = 1.5f)
@Composable
private fun PreviewDictationLargeFont() = PreviewHost(DictationUiState(visible = true))

// endregion
