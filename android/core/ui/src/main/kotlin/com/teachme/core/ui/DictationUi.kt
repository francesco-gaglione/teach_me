package com.teachme.core.ui

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.teachme.core.designsystem.TeachIcons
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.ButtonVariant
import com.teachme.core.designsystem.components.DictationButtonState
import com.teachme.core.designsystem.components.DictationConfig
import com.teachme.core.designsystem.components.DictationRecordingStrip
import com.teachme.core.designsystem.components.DictationTranscribingStrip
import com.teachme.core.designsystem.components.DictationUndo
import com.teachme.core.designsystem.components.StatusVariant
import com.teachme.core.designsystem.components.TeachButton
import com.teachme.core.designsystem.components.TeachStatusPanel
import com.teachme.core.designsystem.components.TeachToastHost
import com.teachme.core.designsystem.components.TeachToastState
import com.teachme.core.designsystem.components.dictationHighlight
import com.teachme.core.designsystem.components.insertDictation
import com.teachme.core.model.DictationController
import com.teachme.core.model.DictationErrorKind
import com.teachme.core.model.DictationHaptic
import com.teachme.core.model.DictationPreferences
import com.teachme.core.model.DictationSelection
import com.teachme.core.model.DictationState
import com.teachme.core.model.InsertedHighlight
import com.teachme.core.model.dictationHapticFor
import com.teachme.core.model.isBusy
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.UUID

/**
 * What a free-text field needs of the one dictation of the app (dictation.md section 12). The app provides it with
 * [ProvideDictation]; without it ([LocalDictation] is null: previews, tests, other screens) no microphone is drawn.
 */
@Stable
interface DictationHost {
    val state: DictationState

    /** The server offers dictation and the user did not turn it off. */
    val micAvailable: Boolean

    /** A voice call is running: the microphone of every field is disabled. */
    val callActive: Boolean get() = false

    /** Starts recording for [fieldId]; asks for the microphone first when needed. */
    fun start(
        fieldId: String,
        selection: () -> DictationSelection,
    )

    fun stop()

    fun cancel()

    fun retry()

    fun dismissError()

    fun acknowledgeInserted()

    /** The field was composed again (rotation) while it records. */
    fun rebind(
        fieldId: String,
        selection: () -> DictationSelection,
    )

    /** The field left the composition for good: a recording of [fieldId] is dropped, an upload keeps going. */
    fun fieldLeft(fieldId: String)
}

private const val DOUBLE_TICK_GAP_MS = 90L

val LocalDictation = staticCompositionLocalOf<DictationHost?> { null }

/**
 * Says why a microphone disabled by a voice call cannot start. [ProvideDictation] gives an app-wide toast; a screen with
 * its own toast (the lesson, above its call bar) replaces it.
 */
val LocalDictationRefusal = staticCompositionLocalOf<() -> Unit> { {} }

/** The device preferences of the microphone flows, for the call start (null in previews and tests). */
val LocalDictationPreferences = staticCompositionLocalOf<DictationPreferences?> { null }

@Stable
private class ControllerDictationHost(
    private val controller: DictationController,
    private val permission: MicrophonePermission,
) : DictationHost {
    override var state: DictationState by mutableStateOf(controller.state.value)
    override var micAvailable: Boolean by mutableStateOf(controller.micAvailable.value)
    override var callActive: Boolean by mutableStateOf(controller.callActive.value)

    override fun start(
        fieldId: String,
        selection: () -> DictationSelection,
    ) {
        if (controller.state.value.isBusy || controller.callActive.value) return
        controller.beginPermissionRequest(fieldId)
        permission.request(
            onGranted = { controller.start(fieldId, selection) },
            onDenied = controller::permissionDenied,
        )
    }

    override fun stop() = controller.stop()

    override fun cancel() = controller.cancel()

    override fun retry() = controller.retry()

    override fun dismissError() = controller.dismissError()

    override fun acknowledgeInserted() = controller.acknowledgeInserted()

    override fun rebind(
        fieldId: String,
        selection: () -> DictationSelection,
    ) = controller.rebind(fieldId, selection)

    override fun fieldLeft(fieldId: String) = controller.fieldLeft(fieldId)
}

/**
 * Makes [controller] available to every field below, draws the microphone permission dialogs, and drops a recording
 * when the app leaves the screen (ON_STOP; a rotation is not leaving).
 */
@Composable
fun ProvideDictation(
    controller: DictationController,
    preferences: DictationPreferences,
    content: @Composable () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val introSeen by preferences.introSeen.collectAsStateWithLifecycle(false)
    val requested by preferences.permissionRequested.collectAsStateWithLifecycle(false)
    val engine by controller.effectiveEngine.collectAsStateWithLifecycle()
    val permission =
        rememberMicrophonePermission(
            introSeen,
            requested,
            onRequested = { scope.launch { preferences.setPermissionRequested() } },
            onIntroAccepted = { scope.launch { preferences.setIntroSeen() } },
            effectiveEngine = engine,
        )
    val host = remember(controller, permission) { ControllerDictationHost(controller, permission) }
    // A rotation loses the pending permission callbacks: never stay in "requesting" with no dialog on screen.
    LaunchedEffect(host) { if (!permission.hasDialog) controller.permissionDenied() }
    LaunchedEffect(host) { controller.state.collect { host.state = it } }
    LaunchedEffect(host) { controller.micAvailable.collect { host.micAvailable = it } }
    LaunchedEffect(host) { controller.callActive.collect { host.callActive = it } }
    val activity = LocalContext.current.findActivity()
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) {
        if (activity?.isChangingConfigurations != true) controller.onLeftScreen()
    }
    val toast = remember { TeachToastState() }
    val paused = stringResource(R.string.dictation_paused_call)
    CompositionLocalProvider(
        LocalDictation provides host,
        LocalDictationPreferences provides preferences,
        LocalDictationRefusal provides { scope.launch { toast.show(paused) } },
    ) {
        Box(Modifier.fillMaxSize()) {
            content()
            TeachToastHost(toast, Modifier.align(Alignment.BottomCenter))
        }
    }
}

private fun Context.findActivity(): Activity? {
    var c: Context? = this
    while (c is ContextWrapper) {
        if (c is Activity) return c
        c = c.baseContext
    }
    return null
}

private fun DictationState.fieldIdOrNull(): String? =
    when (this) {
        is DictationState.RequestingPermission -> fieldId
        is DictationState.Recording -> fieldId
        is DictationState.Transcribing -> fieldId
        is DictationState.Inserted -> fieldId
        is DictationState.Error -> fieldId
        DictationState.Idle -> null
    }

private fun DictationState.recordsOrTranscribes(fieldId: String): Boolean =
    (this is DictationState.Recording && this.fieldId == fieldId) ||
        (this is DictationState.Transcribing && this.fieldId == fieldId)

/**
 * True while the field [fieldId] records or transcribes: its host disables the primary action (Send, Submit). Recomposes
 * only when the answer changes.
 */
@Composable
fun dictationBusy(fieldId: String): Boolean {
    val host = LocalDictation.current ?: return false
    val busy by remember(host, fieldId) { derivedStateOf { host.state.recordsOrTranscribes(fieldId) } }
    return busy
}

/** True while any field records or transcribes: the "Ascolta" controls are disabled (dictation.md section 9). */
@Composable
fun dictationBusyAnywhere(): Boolean {
    val host = LocalDictation.current ?: return false
    val busy by remember(host) {
        derivedStateOf { host.state.let { it is DictationState.Recording || it is DictationState.Transcribing } }
    }
    return busy
}

/** The dictation of one field: build it with [rememberDictationField]. */
@Stable
class DictationField internal constructor(
    /** The microphone is drawn: dictation is available and on, and the field is not locked. */
    val visible: Boolean,
    val buttonState: DictationButtonState,
    /** Recording or transcribing: the field is read-only and the primary action of the host is disabled. */
    val busy: Boolean,
    val onMicClick: () -> Unit,
    private val panels: @Composable () -> Unit,
    /** The text just dictated painted for 2 s (a static background): give it to the input's `visualTransformation`. */
    val highlight: VisualTransformation = VisualTransformation.None,
    /** Ctrl+Z right after an insertion undoes all of it: add it to the input's modifier. */
    val keys: Modifier = Modifier,
) {
    /** The strip, the notice or the info line, under the field. */
    @Composable
    fun Panels() = panels()

    /** For [com.teachme.core.designsystem.components.TeachTextField]; null when the microphone is hidden. */
    fun config(): DictationConfig? =
        if (visible) {
            DictationConfig(
                buttonState,
                onMicClick,
                locked = busy,
                below = panels,
                highlight = highlight,
                keys = keys,
            )
        } else {
            null
        }
}

/**
 * Wires one free-text field to the dictation of the app (dictation.md sections 2 to 7). [fieldId] names the field
 * (stable across rotation); null gives it a saved random one. The transcript is inserted at the caret captured when the
 * recording stopped ([insertDictation]); [maxChars] cuts it to the limit. Pass [enabled] false for a locked field.
 */
@Composable
fun rememberDictationField(
    value: TextFieldValue,
    onValueChange: (TextFieldValue) -> Unit,
    fieldId: String? = null,
    singleLine: Boolean = false,
    maxChars: Int? = null,
    enabled: Boolean = true,
): DictationField {
    val host = LocalDictation.current
    val id = fieldId ?: rememberSaveable { "field-" + UUID.randomUUID() }
    val latestValue by rememberUpdatedState(value)
    val latestChange by rememberUpdatedState(onValueChange)
    var infoRes by remember { mutableStateOf<Int?>(null) }
    var highlighted by remember { mutableStateOf<TextRange?>(null) }
    var undo by remember { mutableStateOf<DictationUndo?>(null) }
    val haptics = LocalHapticFeedback.current
    val accentSoft = TeachTheme.colors.accentSoft
    val keyboard = LocalSoftwareKeyboardController.current
    val activity = LocalContext.current.findActivity()
    val selection = remember { { latestValue.selection.let { DictationSelection(it.start, it.end) } } }

    if (host != null) {
        val inserted by remember(host, id) {
            derivedStateOf { (host.state as? DictationState.Inserted)?.takeIf { it.fieldId == id } }
        }
        val recording by remember(host, id) {
            derivedStateOf { (host.state as? DictationState.Recording)?.fieldId == id }
        }
        var insertedText by remember { mutableStateOf<String?>(null) }
        LaunchedEffect(inserted) {
            val done = inserted ?: return@LaunchedEffect
            val result =
                insertDictation(
                    latestValue,
                    TextRange(done.selection.start, done.selection.end),
                    done.text,
                    singleLine = singleLine,
                    maxChars = maxChars,
                )
            insertedText = result.value.text
            if (!result.insertedRange.collapsed) {
                undo = DictationUndo(latestValue, result.value)
                highlighted = result.insertedRange
                haptics.performHapticFeedback(HapticFeedbackType.Confirm)
            }
            infoRes =
                when {
                    result.truncated -> R.string.dictation_info_limit_chars
                    done.reachedLimit -> R.string.dictation_info_two_minutes
                    else -> null
                }
            latestChange(result.value)
            host.acknowledgeInserted()
        }
        // The next edit drops the info line and a pending notice (dictation.md sections 5 and 7).
        var seenText by remember { mutableStateOf(value.text) }
        LaunchedEffect(value.text) {
            // Only a real edit counts: composing the field again (rotation) keeps the notice and the audio.
            if (value.text == seenText) return@LaunchedEffect
            seenText = value.text
            if (value.text == insertedText) return@LaunchedEffect
            infoRes = null
            highlighted = null
            undo = null
            val s = host.state
            if (s is DictationState.Error && s.fieldId == id) host.dismissError()
        }
        LaunchedEffect(recording) { if (recording) keyboard?.hide() }
        // The 2 s background of the dictated text, then gone (dictation.md section 5).
        LaunchedEffect(highlighted) {
            if (highlighted == null) return@LaunchedEffect
            delay(InsertedHighlight)
            highlighted = null
        }
        // Start, 1:45, stop and limit ticks follow the state, so they come once and only when it really changed.
        LaunchedEffect(host, id) {
            var previous = host.state
            snapshotFlow { host.state }.collect { next ->
                val cue = dictationHapticFor(previous, next, id)
                previous = next
                when (cue) {
                    DictationHaptic.Tick -> haptics.performHapticFeedback(HapticFeedbackType.ContextClick)
                    DictationHaptic.DoubleTick -> {
                        haptics.performHapticFeedback(HapticFeedbackType.ContextClick)
                        delay(DOUBLE_TICK_GAP_MS)
                        haptics.performHapticFeedback(HapticFeedbackType.ContextClick)
                    }
                    else -> Unit
                }
            }
        }
        LaunchedEffect(host, id) { host.rebind(id, selection) }
        LaunchedEffect(enabled) { if (!enabled && host.state.recordsOrTranscribes(id)) host.cancel() }
        DisposableEffect(host, id) {
            onDispose { if (activity?.isChangingConfigurations != true) host.fieldLeft(id) }
        }
    }

    if (host == null) return remember { DictationField(false, DictationButtonState.Idle, false, {}, {}) }
    val highlight = remember(highlighted, accentSoft) { dictationHighlight(highlighted, accentSoft) }
    val keys =
        Modifier.onPreviewKeyEvent { event ->
            val restored =
                if (event.type == KeyEventType.KeyDown &&
                    event.key == Key.Z &&
                    event.isCtrlPressed &&
                    !event.isShiftPressed
                ) {
                    undo?.undo(latestValue)
                } else {
                    null
                }
            if (restored == null) {
                false
            } else {
                undo = null
                highlighted = null
                infoRes = null
                latestChange(restored)
                true
            }
        }
    val micAvailable = host.micAvailable
    val buttonState by remember(host, id) {
        derivedStateOf {
            when (val s = host.state) {
                is DictationState.Recording ->
                    if (s.fieldId ==
                        id
                    ) {
                        DictationButtonState.Recording
                    } else {
                        DictationButtonState.BusyElsewhere
                    }
                is DictationState.Transcribing ->
                    if (s.fieldId == id) DictationButtonState.Transcribing else DictationButtonState.BusyElsewhere
                is DictationState.RequestingPermission ->
                    if (s.fieldId == id) DictationButtonState.Idle else DictationButtonState.BusyElsewhere
                else -> if (host.callActive) DictationButtonState.CallActive else DictationButtonState.Idle
            }
        }
    }
    val busy = dictationBusy(id)
    val refusal = LocalDictationRefusal.current
    val onClick: () -> Unit = {
        if (host.state.let { it is DictationState.Recording && it.fieldId == id }) {
            host.stop()
        } else if (host.callActive) {
            refusal()
        } else {
            infoRes = null
            host.start(id, selection)
        }
    }
    val currentInfo = infoRes
    return DictationField(
        visible = micAvailable && enabled,
        buttonState = buttonState,
        busy = busy,
        onMicClick = onClick,
        panels = { DictationPanels(host, id, currentInfo) },
        highlight = highlight,
        keys = keys,
    )
}

@Composable
private fun DictationPanels(
    host: DictationHost,
    fieldId: String,
    infoRes: Int?,
    modifier: Modifier = Modifier,
) {
    when (val s = host.state) {
        is DictationState.Recording ->
            if (s.fieldId == fieldId) {
                DictationRecordingStrip(s.elapsedMs, s.level, s.silent, s.remainingSeconds, host::cancel, modifier)
            }
        is DictationState.Transcribing ->
            if (s.fieldId == fieldId) DictationTranscribingStrip(s.slow, host::cancel, modifier)
        is DictationState.Error ->
            if (s.fieldId == fieldId) {
                DictationNotice(s.kind, s.canRetry, host::retry, host::dismissError, modifier)
            }
        else ->
            if (infoRes != null) {
                TeachStatusPanel(
                    StatusVariant.Info,
                    "",
                    modifier.padding(top = TeachTheme.spacing.xxs),
                    body = stringResource(infoRes),
                    icon = TeachIcons.Info,
                )
            }
    }
}

/** The compact notice under a field (dictation.md section 7): calm wording, never danger, the typed text untouched. */
@Composable
fun DictationNotice(
    kind: DictationErrorKind,
    canRetry: Boolean,
    onRetry: () -> Unit,
    onDiscard: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val (variant, icon, text) =
        when (kind) {
            DictationErrorKind.NothingRecognised ->
                Triple(StatusVariant.Info, TeachIcons.Info, R.string.dictation_notice_nothing)
            DictationErrorKind.Network ->
                Triple(StatusVariant.Warning, TeachIcons.CloudOff, R.string.dictation_notice_network)
            DictationErrorKind.Timeout ->
                Triple(StatusVariant.Warning, TeachIcons.Clock, R.string.dictation_notice_timeout)
            DictationErrorKind.EngineUnavailable ->
                Triple(StatusVariant.Warning, TeachIcons.AlertCircle, R.string.dictation_notice_engine)
            DictationErrorKind.Other ->
                Triple(StatusVariant.Warning, TeachIcons.AlertCircle, R.string.dictation_notice_other)
            DictationErrorKind.NoLongerAvailable ->
                Triple(StatusVariant.Info, TeachIcons.Info, R.string.dictation_notice_gone)
            DictationErrorKind.MicBusy ->
                Triple(StatusVariant.Warning, TeachIcons.MicOff, R.string.dictation_notice_mic_busy)
            DictationErrorKind.LeftScreen ->
                Triple(StatusVariant.Info, TeachIcons.Info, R.string.dictation_notice_left)
        }
    TeachStatusPanel(
        variant,
        "",
        modifier.padding(top = TeachTheme.spacing.xxs),
        body = stringResource(text),
        icon = icon,
    ) {
        if (canRetry) {
            Row(horizontalArrangement = Arrangement.spacedBy(TeachTheme.spacing.xs)) {
                TeachButton(stringResource(R.string.dictation_notice_retry), onRetry, variant = ButtonVariant.Secondary)
                TeachButton(stringResource(R.string.dictation_notice_discard), onDiscard, variant = ButtonVariant.Text)
            }
        }
    }
}
