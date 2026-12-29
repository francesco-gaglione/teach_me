package com.teachme.core.ui

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import com.teachme.core.designsystem.components.TeachConfirmDialog
import com.teachme.core.model.CallProviders
import com.teachme.core.model.ElevenLabsEngineId
import com.teachme.core.model.LlmProvider
import com.teachme.core.model.SttEngine

/** What the microphone is asked for: the dialogs say so (dictation.md section 8, lesson-call.md section 10). */
enum class MicPurpose { Dictation, Call }

/** Where the microphone permission flow stands (dictation.md section 8). */
internal enum class MicDialog { None, Intro, Rationale, Blocked }

/**
 * Asks for the microphone with the explanations the design requires. Use [request] from the tap on a microphone: it
 * calls [onGranted] at once when the permission is held, otherwise it walks the learner through the dialogs.
 */
@Stable
class MicrophonePermission internal constructor(
    private val context: Context,
    private val introSeen: () -> Boolean,
    private val wasRequested: () -> Boolean,
    private val onRequested: () -> Unit,
    private val onIntroAccepted: () -> Unit,
    private val launch: () -> Unit,
    private val purpose: MicPurpose = MicPurpose.Dictation,
) {
    internal var dialog by mutableStateOf(MicDialog.None)
        private set
    internal var pendingGranted: (() -> Unit)? = null
    internal var pendingDenied: (() -> Unit)? = null

    /** True while one of the explanation dialogs is on screen. */
    val hasDialog: Boolean
        get() = dialog != MicDialog.None

    /** True when `RECORD_AUDIO` is granted right now. */
    val isGranted: Boolean
        get() = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    /**
     * First tap ever: the in-context explanation, then the system dialog. Denied once: the rationale, then the system
     * dialog again. Denied for good: a dialog that opens the system settings. [onDenied] runs when the learner does not
     * go on (the microphone then goes back to idle); nothing starts by itself after the settings.
     */
    fun request(
        onGranted: () -> Unit,
        onDenied: () -> Unit = {},
    ) {
        // A call explains where the voice goes even when the microphone was already granted for dictation.
        if (isGranted && (purpose != MicPurpose.Call || introSeen())) {
            onGranted()
            return
        }
        pendingGranted = onGranted
        pendingDenied = onDenied
        dialog =
            when {
                !introSeen() -> MicDialog.Intro
                context.findActivity()?.shouldShowRequestPermissionRationale(
                    Manifest.permission.RECORD_AUDIO,
                ) == true ->
                    MicDialog.Rationale
                // Never asked yet (for example the intro was accepted but the system dialog was lost): ask now.
                !wasRequested() -> {
                    launchSystemDialog()
                    MicDialog.None
                }
                else -> MicDialog.Blocked
            }
    }

    private fun launchSystemDialog() {
        onRequested()
        launch()
    }

    internal fun continueIntro() {
        onIntroAccepted()
        dialog = MicDialog.None
        if (isGranted) onSystemResult(true) else launchSystemDialog()
    }

    internal fun allowAgain() {
        dialog = MicDialog.None
        launchSystemDialog()
    }

    internal fun dismiss() {
        dialog = MicDialog.None
        pendingDenied?.invoke()
        clearPending()
    }

    internal fun openSettings() {
        dialog = MicDialog.None
        val intent =
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        context.startActivity(intent)
        pendingDenied?.invoke()
        clearPending()
    }

    internal fun onSystemResult(granted: Boolean) {
        val onGranted = pendingGranted
        val onDenied = pendingDenied
        clearPending()
        if (granted) onGranted?.invoke() else onDenied?.invoke()
    }

    private fun clearPending() {
        pendingGranted = null
        pendingDenied = null
    }
}

/**
 * Remembers a [MicrophonePermission] and draws its dialogs where it is called, so call it once per screen (or per
 * field host). [introSeen] says whether the first-use explanation was already accepted; [onIntroAccepted] stores it.
 * [permissionRequested] says whether the system dialog was ever launched ([onRequested] stores it): before that, a
 * missing permission is never "blocked for good". [purpose] picks the wording of the dialogs; [callProviders] names
 * who receives the data in the first-call dialog.
 */
@Composable
fun rememberMicrophonePermission(
    introSeen: Boolean,
    permissionRequested: Boolean,
    onRequested: () -> Unit,
    onIntroAccepted: () -> Unit,
    effectiveEngine: SttEngine? = null,
    purpose: MicPurpose = MicPurpose.Dictation,
    callProviders: CallProviders = CallProviders(),
): MicrophonePermission {
    val context = LocalContext.current
    val currentIntroSeen by rememberUpdatedState(introSeen)
    val currentAccepted by rememberUpdatedState(onIntroAccepted)
    val currentRequested by rememberUpdatedState(permissionRequested)
    val currentOnRequested by rememberUpdatedState(onRequested)
    var holder: MicrophonePermission? = null
    val launcher =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { holder?.onSystemResult(it) }
    val permission =
        remember(context) {
            MicrophonePermission(
                context,
                introSeen = { currentIntroSeen },
                wasRequested = { currentRequested },
                onRequested = { currentOnRequested() },
                onIntroAccepted = { currentAccepted() },
                launch = { launcher.launch(Manifest.permission.RECORD_AUDIO) },
                purpose = purpose,
            )
        }
    holder = permission
    when (permission.dialog) {
        MicDialog.None -> Unit
        MicDialog.Intro ->
            if (purpose == MicPurpose.Call) {
                TeachConfirmDialog(
                    title = stringResource(R.string.mic_call_intro_title),
                    body = callIntroBody(callProviders),
                    confirmLabel = stringResource(R.string.mic_intro_continue),
                    dismissLabel = stringResource(R.string.mic_intro_not_now),
                    onConfirm = permission::continueIntro,
                    onDismiss = permission::dismiss,
                )
            } else {
                MicIntroDialog(effectiveEngine, permission::continueIntro, permission::dismiss)
            }
        MicDialog.Rationale ->
            TeachConfirmDialog(
                title = stringResource(R.string.mic_rationale_title),
                body =
                    stringResource(
                        if (purpose ==
                            MicPurpose.Call
                        ) {
                            R.string.mic_call_rationale_body
                        } else {
                            R.string.mic_rationale_body
                        },
                    ),
                confirmLabel = stringResource(R.string.mic_rationale_allow),
                dismissLabel = stringResource(R.string.mic_intro_not_now),
                onConfirm = permission::allowAgain,
                onDismiss = permission::dismiss,
            )
        MicDialog.Blocked ->
            TeachConfirmDialog(
                title = stringResource(R.string.mic_blocked_title),
                body =
                    stringResource(
                        if (purpose == MicPurpose.Call) R.string.mic_call_blocked_body else R.string.mic_blocked_body,
                    ),
                confirmLabel = stringResource(R.string.mic_blocked_open_settings),
                dismissLabel = stringResource(R.string.mic_blocked_cancel),
                onConfirm = permission::openSettings,
                onDismiss = permission::dismiss,
            )
    }
    return permission
}

/** Where the learner's voice and the lesson go during a call, naming the server's providers. */
@Composable
private fun callIntroBody(providers: CallProviders): String {
    val stt = providers.stt
    val llm =
        when (providers.llm) {
            LlmProvider.Anthropic -> "Anthropic"
            LlmProvider.OpenRouter -> "OpenRouter"
            LlmProvider.Unknown -> stringResource(R.string.mic_call_provider_llm)
        }
    val tts = providers.ttsEngineId?.let(::engineName) ?: stringResource(R.string.mic_call_provider_tts)
    return if (stt != null && !stt.external) {
        stringResource(R.string.mic_call_intro_body_local_stt, llm, tts)
    } else {
        val sttName = stt?.id?.let(::engineName) ?: stringResource(R.string.mic_call_provider_stt)
        stringResource(R.string.mic_call_intro_body, sttName, llm, tts)
    }
}

/** A proper name for a known engine; any other external id is shown as is. */
private fun engineName(id: String): String = if (id == ElevenLabsEngineId) "ElevenLabs" else id

/** The first-use dialog; the body changes when the audio leaves the home server (dictation.md section 8). */
@Composable
fun MicIntroDialog(
    effectiveEngine: SttEngine?,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    val body =
        when {
            effectiveEngine?.external != true -> R.string.mic_intro_body
            effectiveEngine.id == ElevenLabsEngineId -> R.string.mic_intro_body_elevenlabs
            else -> R.string.mic_intro_body_external
        }
    TeachConfirmDialog(
        title = stringResource(R.string.mic_intro_title),
        body = stringResource(body),
        confirmLabel = stringResource(R.string.mic_intro_continue),
        dismissLabel = stringResource(R.string.mic_intro_not_now),
        onConfirm = onConfirm,
        onDismiss = onDismiss,
    )
}

private fun Context.findActivity(): Activity? {
    var c: Context? = this
    while (c is ContextWrapper) {
        if (c is Activity) return c
        c = c.baseContext
    }
    return null
}
