package com.teachme.core.designsystem.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.R
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme

/**
 * Synchronous, saveable state of a text field. The text lives in Compose, never in an asynchronously
 * collected flow, so the IME always talks to the latest value. Changing [resetKey] replaces the text
 * with [initial] (e.g. stored values finished loading, a form was normalized): that is the one and only
 * way for the caller to overwrite what the user typed.
 */
@Composable
fun rememberTextFieldValue(
    initial: String = "",
    resetKey: Any? = null,
): MutableState<TextFieldValue> =
    rememberSaveable(resetKey, stateSaver = TextFieldValue.Saver) {
        mutableStateOf(TextFieldValue(initial, TextRange(initial.length)))
    }

/**
 * Dictation of a field (dictation.md section 1): the host maps the controller state to [state]. [locked] makes the field
 * read-only (recording or transcribing); [below] draws the strip or notice under the field.
 */
@Immutable
class DictationConfig(
    val state: DictationButtonState,
    val onClick: () -> Unit,
    val locked: Boolean = false,
    val below: (@Composable () -> Unit)? = null,
    /** The 2 s background of the text just dictated (dictation.md section 5); none by default. */
    val highlight: VisualTransformation = VisualTransformation.None,
    /** For the input: the one undo step of a dictation insertion (Ctrl+Z). */
    val keys: Modifier = Modifier,
)

/** Least width the text keeps next to the microphone (dictation.md section 1.1); under it the mic moves below the field. */
val DictationMinTextWidth = 120.dp

/**
 * True when a field [rowWidth] wide still leaves [DictationMinTextWidth] for its text with the microphone beside it
 * (dictation.md section 1.1). The start padding, the 48 dp microphone and, when there is one, the 48 dp trailing slot are
 * taken off; the trailing slot is assumed to be an icon button of the minimum touch target.
 */
fun dictationFitsInline(
    rowWidth: Dp,
    hasTrailing: Boolean,
    startPadding: Dp,
    target: Dp,
): Boolean = rowWidth - startPadding - target - (if (hasTrailing) target else 0.dp) >= DictationMinTextWidth

private val NoDictationKeyboards =
    setOf(
        KeyboardType.Password,
        KeyboardType.NumberPassword,
        KeyboardType.Uri,
        KeyboardType.Number,
        KeyboardType.Email,
        KeyboardType.Phone,
        KeyboardType.Decimal,
    )

/** The hard rules of dictation.md section 1: never in masked, URL, number or e-mail fields, whatever the caller passes. */
internal fun dictationAllowed(
    keyboardOptions: KeyboardOptions,
    visualTransformation: VisualTransformation,
): Boolean = keyboardOptions.keyboardType !in NoDictationKeyboards && visualTransformation === VisualTransformation.None

/**
 * Text field (base-components section 2): label always visible above, 48 dp bordered input, optional
 * trailing slot, then an error (icon + text, never color alone) or a hint. The state is owned by the
 * caller as a [TextFieldValue], see [rememberTextFieldValue]. Masked fields: pass
 * `PasswordVisualTransformation()` and `KeyboardOptions` with keyboardType Password and
 * autoCorrectEnabled = false. [onFocusLost] fires only after the field had focus. [counter] is shown at the end of the hint/error row;
 * [counterIsError] paints it with the danger color. [readOnly] keeps the look but blocks edits.
 * [fieldModifier] applies to the input itself (e.g. a `focusRequester`). [dictation] is opt-in (off by default): the mic goes
 * inside the border at the bottom end, before [trailing]; it is ignored for masked, URL, number and e-mail fields.
 */
@Composable
fun TeachTextField(
    value: TextFieldValue,
    onValueChange: (TextFieldValue) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    fieldModifier: Modifier = Modifier,
    placeholder: String? = null,
    supportingText: String? = null,
    errorText: String? = null,
    counter: String? = null,
    counterIsError: Boolean = false,
    enabled: Boolean = true,
    readOnly: Boolean = false,
    singleLine: Boolean = true,
    maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    trailing: (@Composable () -> Unit)? = null,
    onFocusLost: (() -> Unit)? = null,
    dictation: DictationConfig? = null,
) {
    val dictationConfig = dictation?.takeIf { dictationAllowed(keyboardOptions, visualTransformation) }
    val colors = TeachTheme.colors
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    var hadFocus by remember { mutableStateOf(false) }
    val hasError = errorText != null

    val borderColor =
        when {
            !enabled -> colors.disabledFill
            hasError -> colors.danger
            focused -> colors.focus
            else -> colors.border
        }
    val borderWidth = if (focused || hasError) TeachTheme.stroke.selected else TeachTheme.stroke.control
    val fill = if (enabled) colors.surface else colors.disabledFill

    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xxs)) {
        TeachText(label, style = TeachTheme.typography.ui.label, color = colors.inkSoft)
        val fieldBody: @Composable (Boolean) -> Unit = { inline ->
            Column {
                Row(
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = TeachTheme.layout.controlHeight)
                            .background(fill, TeachTheme.shapes.sm)
                            .border(borderWidth, borderColor, TeachTheme.shapes.sm)
                            .padding(start = TeachTheme.spacing.sm),
                    verticalAlignment =
                        if (dictationConfig != null &&
                            !singleLine
                        ) {
                            Alignment.Bottom
                        } else {
                            Alignment.CenterVertically
                        },
                ) {
                    BasicTextField(
                        value = value,
                        onValueChange = onValueChange,
                        enabled = enabled,
                        readOnly = readOnly || dictationConfig?.locked == true,
                        modifier =
                            fieldModifier
                                .weight(1f)
                                .padding(vertical = TeachTheme.spacing.sm)
                                .onFocusChanged {
                                    if (it.isFocused) {
                                        hadFocus = true
                                    } else if (hadFocus) {
                                        hadFocus = false
                                        onFocusLost?.invoke()
                                    }
                                }.then(dictationConfig?.keys ?: Modifier)
                                .semantics {
                                    if (errorText != null) error(errorText)
                                },
                        textStyle =
                            TeachTheme.typography.ui.bodyL.copy(
                                color = if (enabled) colors.ink else colors.disabledInk,
                            ),
                        cursorBrush = SolidColor(colors.accent),
                        singleLine = singleLine,
                        maxLines = maxLines,
                        keyboardOptions = keyboardOptions,
                        keyboardActions = keyboardActions,
                        visualTransformation = dictationConfig?.highlight ?: visualTransformation,
                        interactionSource = source,
                        decorationBox = { inner ->
                            Box(contentAlignment = Alignment.CenterStart) {
                                if (value.text.isEmpty() && placeholder != null) {
                                    TeachText(
                                        placeholder,
                                        style = TeachTheme.typography.ui.bodyL,
                                        color = colors.inkMuted,
                                    )
                                }
                                inner()
                            }
                        },
                    )
                    if (dictationConfig != null &&
                        inline
                    ) {
                        DictationButton(dictationConfig.state, dictationConfig.onClick)
                    }
                    trailing?.invoke()
                }
                if (dictationConfig != null && !inline) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                        DictationButton(dictationConfig.state, dictationConfig.onClick)
                    }
                }
            }
        }
        if (dictationConfig == null) {
            fieldBody(true)
        } else {
            // Only a dictation field measures its width: the others keep the plain layout.
            BoxWithConstraints(Modifier.fillMaxWidth()) {
                fieldBody(
                    dictationFitsInline(
                        maxWidth,
                        trailing != null,
                        TeachTheme.spacing.sm,
                        TeachTheme.layout.minTouchTarget,
                    ),
                )
            }
        }
        dictationConfig?.below?.invoke()
        if (errorText != null || supportingText != null || counter != null) {
            Row(horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
                Box(Modifier.weight(1f)) {
                    if (errorText != null) {
                        Row(horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
                            TeachIcon(
                                TeachIcons.AlertCircle,
                                stringResource(R.string.teach_state_error_icon),
                                tint = colors.danger,
                                size = TeachTheme.layout.iconSizeSmall,
                            )
                            TeachText(errorText, style = TeachTheme.typography.ui.bodyS, color = colors.danger)
                        }
                    } else if (supportingText != null) {
                        TeachText(supportingText, style = TeachTheme.typography.ui.bodyS, color = colors.inkSoft)
                    }
                }
                if (counter != null) {
                    TeachText(
                        counter,
                        style = TeachTheme.typography.ui.bodyS,
                        color = if (counterIsError) colors.danger else colors.inkSoft,
                    )
                }
            }
        }
    }
}

@Composable
private fun FieldsSample() {
    Column(
        modifier =
            Modifier
                .background(TeachTheme.colors.bg)
                .padding(TeachTheme.spacing.md),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.md),
    ) {
        val url = rememberTextFieldValue("https://teach.local")
        TeachTextField(url.value, { url.value = it }, "URL del backend", supportingText = "Es. https://teach.local")
        val token = rememberTextFieldValue("0123456789")
        TeachTextField(
            value = token.value,
            onValueChange = { token.value = it },
            label = "Token",
            visualTransformation = PasswordVisualTransformation(),
            errorText = "Il token sembra troppo corto.",
            trailing = { TeachIconButton(TeachIcons.Eye, "Mostra token", {}) },
        )
        val empty = rememberTextFieldValue()
        TeachTextField(empty.value, { empty.value = it }, "Vuoto", placeholder = "Segnaposto")
        TeachTextField(TextFieldValue("Non modificabile"), {}, "Disabilitato", enabled = false)
    }
}

@Preview(name = "Fields light", showBackground = true)
@Composable
private fun FieldsLightPreview() = TeachTheme(darkTheme = false) { FieldsSample() }

@Preview(name = "Fields dark", showBackground = true)
@Composable
private fun FieldsDarkPreview() = TeachTheme(darkTheme = true) { FieldsSample() }

@Preview(name = "Fields font 2.0", showBackground = true, fontScale = 2f)
@Composable
private fun FieldsLargeFontPreview() = TeachTheme(darkTheme = false) { FieldsSample() }
