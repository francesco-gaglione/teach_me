package com.teachme.core.designsystem.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.R
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme

// Switch geometry fixed by docs/design/components/dictation.md section 11.
private val TRACK_WIDTH = 52.dp
private val TRACK_HEIGHT = 32.dp
private val THUMB_OFF = 16.dp
private val THUMB_ON = 24.dp
private val THUMB_ICON = 16.dp
private val THUMB_INSET = 4.dp

/**
 * A settings row with a switch at the end (dictation.md section 11): the whole row is the target (`toggleable`,
 * [Role.Switch]), at least `choiceMinHeight` (56 dp) tall. On is told by the `accent` track, the larger thumb and a
 * check icon inside it, not by color alone; the spoken state is "Attiva" / "Disattivata". Saves on tap.
 */
@Composable
fun TeachSwitchRow(
    label: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
) {
    val colors = TeachTheme.colors
    val shape = TeachTheme.shapes.md
    val interaction = rememberInteractionState()
    val stateText = stringResource(if (checked) R.string.teach_switch_on else R.string.teach_switch_off)
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = TeachTheme.layout.choiceMinHeight)
            .focusRing(interaction.focused, shape)
            .toggleable(
                value = checked,
                interactionSource = interaction.source,
                indication = null,
                role = Role.Switch,
                onValueChange = onCheckedChange,
            ).semantics { stateDescription = stateText }
            .padding(vertical = TeachTheme.spacing.xs),
        horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
            TeachText(label, style = TeachTheme.typography.ui.bodyL, color = colors.ink)
            if (subtitle != null) {
                TeachText(subtitle, style = TeachTheme.typography.ui.bodyS, color = colors.inkSoft)
            }
        }
        SwitchVisual(checked)
    }
}

@Composable
private fun SwitchVisual(checked: Boolean) {
    val colors = TeachTheme.colors
    val track = TeachTheme.shapes.full
    Box(
        Modifier
            .size(TRACK_WIDTH, TRACK_HEIGHT)
            .then(
                if (checked) {
                    Modifier.background(colors.accent, track)
                } else {
                    Modifier
                        .background(colors.surface, track)
                        .border(TeachTheme.stroke.selected, colors.border, track)
                },
            ).padding(horizontal = THUMB_INSET),
        contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        if (checked) {
            Box(
                Modifier.size(THUMB_ON).background(colors.onAccent, TeachTheme.shapes.full),
                contentAlignment = Alignment.Center,
            ) {
                TeachIcon(
                    TeachIcons.Check,
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(THUMB_ICON),
                )
            }
        } else {
            Box(Modifier.size(THUMB_OFF).background(colors.inkSoft, TeachTheme.shapes.full))
        }
    }
}

// region Previews

@Composable
private fun PreviewHost(
    dark: Boolean,
    content: @Composable () -> Unit,
) {
    TeachTheme(darkTheme = dark) {
        Column(
            Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md),
            verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
        ) { content() }
    }
}

@Composable
private fun Rows() {
    TeachSwitchRow("Dettatura vocale", checked = true, onCheckedChange = {}, subtitle = "Mostra il microfono")
    TeachSwitchRow("Dettatura vocale", checked = false, onCheckedChange = {}, subtitle = "Mostra il microfono")
}

@Preview(name = "Switch on and off", showBackground = true)
@Composable
private fun PreviewSwitch() = PreviewHost(dark = false) { Rows() }

@Preview(name = "Switch dark", showBackground = true)
@Composable
private fun PreviewSwitchDark() = PreviewHost(dark = true) { Rows() }

@Preview(name = "Switch font 1.5", showBackground = true, fontScale = 1.5f)
@Composable
private fun PreviewSwitchLargeFont() = PreviewHost(dark = false) { Rows() }

// endregion
