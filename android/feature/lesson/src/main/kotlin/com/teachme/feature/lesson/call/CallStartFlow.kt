package com.teachme.feature.lesson.call

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.core.content.ContextCompat
import com.teachme.core.designsystem.components.TeachConfirmDialog
import com.teachme.core.model.CallAvailability
import com.teachme.core.model.CallProviders
import com.teachme.core.model.DictationPreferences
import com.teachme.core.ui.MicPurpose
import com.teachme.core.ui.rememberMicrophonePermission
import com.teachme.core.ui.rememberNotificationPermissionRequest
import com.teachme.feature.lesson.R
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch

/**
 * The start flow of a call (`lesson-call.md` sections 1, 7 and 10): offline toast, then the microphone dialogs, then
 * the notification permission (Android 13+, asked once per lesson screen: without it the ongoing notification and its
 * «Termina chiamata» action are invisible, and a refusal never blocks the call), then (only above the monthly
 * threshold, once per lesson session) the warning, then [onStart]. No dialog and no bar when
 * the learner does not go on. «Richiama» and «Riprova» on the strips come through [request] too.
 */
@Stable
class CallStartFlow internal constructor(
    private val requestMicrophone: (onGranted: () -> Unit) -> Unit,
    private val availability: () -> CallAvailability,
    private val isOnline: () -> Boolean,
    private val onOffline: () -> Unit,
    private val onStart: () -> Unit,
    private val warningAccepted: () -> Boolean,
    private val setWarningAccepted: () -> Unit,
    /** Asks for the notification permission when still needed, then runs the continuation. A refusal never blocks. */
    private val ensureNotifications: (proceed: () -> Unit) -> Unit = { it() },
) {
    /** True while the monthly warning is on screen. */
    var warning by mutableStateOf(false)
        internal set

    /** Minutes of this month for the warning text. */
    val minutesUsed: Int get() = availability().minutesUsedThisMonth ?: 0

    /** Tap on the call control (or «Richiama»/«Riprova»). */
    fun request() {
        if (!isOnline()) {
            onOffline()
            return
        }
        requestMicrophone { ensureNotifications(::afterPermission) }
    }

    private fun afterPermission() {
        if (availability().overThreshold && !warningAccepted()) warning = true else onStart()
    }

    internal fun acceptWarning() {
        warning = false
        setWarningAccepted()
        onStart()
    }

    internal fun declineWarning() {
        warning = false
    }
}

/**
 * Remembers the [CallStartFlow] and draws its dialogs where it is called (once per lesson screen). [preferences] holds
 * the per-device flags (the first-call one is separate from the dictation one); without it (previews, tests) they live
 * in memory.
 */
@Composable
fun rememberCallStartFlow(
    availability: CallAvailability,
    preferences: DictationPreferences?,
    isOnline: () -> Boolean,
    onOffline: () -> Unit,
    onStart: () -> Unit,
    providers: CallProviders = CallProviders(),
): CallStartFlow {
    val scope = rememberCoroutineScope()
    val stored by remember(preferences) { preferences?.callIntroSeen ?: flowOf(false) }.collectAsState(false)
    val requestedStored by remember(preferences) { preferences?.permissionRequested ?: flowOf(false) }
        .collectAsState(false)
    var introLocal by remember { mutableStateOf(false) }
    var requestedLocal by remember { mutableStateOf(false) }
    val permission =
        rememberMicrophonePermission(
            introSeen = stored || introLocal,
            permissionRequested = requestedStored || requestedLocal,
            onRequested = {
                requestedLocal = true
                if (preferences != null) scope.launch { preferences.setPermissionRequested() }
            },
            onIntroAccepted = {
                introLocal = true
                if (preferences != null) scope.launch { preferences.setCallIntroSeen() }
            },
            purpose = MicPurpose.Call,
            callProviders = providers,
        )
    var accepted by rememberSaveable { mutableStateOf(false) }
    val context = LocalContext.current
    var notificationsAsked by rememberSaveable { mutableStateOf(false) }
    var afterNotifications by remember { mutableStateOf<(() -> Unit)?>(null) }
    val askNotifications =
        rememberNotificationPermissionRequest {
            // Granted or not, the call goes on.
            val proceed = afterNotifications
            afterNotifications = null
            proceed?.invoke()
        }
    val currentAvailability by rememberUpdatedState(availability)
    val currentOnline by rememberUpdatedState(isOnline)
    val currentOffline by rememberUpdatedState(onOffline)
    val currentStart by rememberUpdatedState(onStart)
    val flow =
        remember(permission) {
            CallStartFlow(
                requestMicrophone = { granted -> permission.request(onGranted = granted) },
                availability = { currentAvailability },
                isOnline = { currentOnline() },
                onOffline = { currentOffline() },
                onStart = { currentStart() },
                warningAccepted = { accepted },
                setWarningAccepted = { accepted = true },
                ensureNotifications = { proceed ->
                    if (notificationsAsked || notificationsGranted(context)) {
                        proceed()
                    } else {
                        notificationsAsked = true
                        afterNotifications = proceed
                        askNotifications()
                    }
                },
            )
        }
    if (flow.warning) {
        val minutes = flow.minutesUsed
        TeachConfirmDialog(
            title = stringResource(R.string.call_monthly_title),
            body = pluralStringResource(R.plurals.call_monthly_body, minutes, minutes),
            confirmLabel = stringResource(R.string.call_monthly_confirm),
            dismissLabel = stringResource(R.string.call_monthly_not_now),
            onConfirm = flow::acceptWarning,
            onDismiss = flow::declineWarning,
            focusConfirm = true,
        )
    }
    return flow
}

/** True when no notification permission is needed (before Android 13) or it is already granted. */
internal fun notificationsGranted(context: Context): Boolean =
    Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
        PackageManager.PERMISSION_GRANTED

/** True when the device has a network that reaches the internet (a call needs one). */
fun deviceIsOnline(context: Context): Boolean {
    val manager = context.getSystemService(ConnectivityManager::class.java) ?: return true
    val capabilities = manager.getNetworkCapabilities(manager.activeNetwork) ?: return false
    return capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
}

/** The call control is offered (`lesson-call.md` section 1): the server offers it and no call is on the bar. */
fun callButtonVisible(
    availability: CallAvailability,
    phase: CallPhase,
): Boolean =
    availability.available &&
        (phase == CallPhase.Idle || phase == CallPhase.Ended || phase == CallPhase.Error)
