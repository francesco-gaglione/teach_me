package com.teachme.feature.lesson.call

import android.Manifest
import androidx.activity.ComponentActivity
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.CallAvailability
import com.teachme.core.model.CallProviders
import com.teachme.core.model.DictationLanguage
import com.teachme.core.model.DictationPreferences
import com.teachme.core.model.LlmProvider
import com.teachme.core.model.SttEngine
import com.teachme.feature.lesson.CALL_BUTTON_TAG
import com.teachme.feature.lesson.LessonTopBar
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

private const val TAP = "call_tap"

private val cloud =
    CallProviders(
        stt = SttEngine("elevenlabs", external = true),
        llm = LlmProvider.OpenRouter,
        ttsEngineId = "elevenlabs",
    )

private class FakePreferences(
    seen: Boolean,
) : DictationPreferences {
    override val enabled = MutableStateFlow(true)
    override val language = MutableStateFlow(DictationLanguage.Automatic)
    override val engine = MutableStateFlow<String?>(null)
    override val introSeen = MutableStateFlow(false)
    override val permissionRequested = MutableStateFlow(false)
    override val callIntroSeen = MutableStateFlow(seen)

    override suspend fun setEnabled(enabled: Boolean) = Unit

    override suspend fun setLanguage(language: DictationLanguage) = Unit

    override suspend fun setEngine(id: String?) = Unit

    override suspend fun setIntroSeen() = Unit

    override suspend fun setPermissionRequested() = Unit

    override suspend fun setCallIntroSeen() {
        callIntroSeen.value = true
    }
}

/** The start flow of the call (lesson-call.md sections 1, 7 and 10) and the call control of the top bar. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class CallStartFlowTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private var starts = 0
    private var offlineToasts = 0

    @Before fun grantMicrophone() {
        shadowOf(ApplicationProvider.getApplicationContext<android.app.Application>())
            .grantPermissions(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS)
    }

    private fun availability(
        over: Boolean,
        minutes: Int = 130,
    ) = CallAvailability(
        available = true,
        minutesUsedThisMonth = minutes,
        monthlyThresholdMinutes = 120,
        overThreshold = over,
        maxDurationSeconds = 1800,
    )

    private fun show(
        availability: CallAvailability,
        online: Boolean = true,
        providers: CallProviders = CallProviders(),
        introSeen: Boolean = true,
    ) {
        val preferences = FakePreferences(introSeen)
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val flow =
                    rememberCallStartFlow(
                        availability = availability,
                        preferences = preferences,
                        isOnline = { online },
                        onOffline = { offlineToasts++ },
                        onStart = { starts++ },
                        providers = providers,
                    )
                Box(Modifier.size(48.dp).testTag(TAP).clickable { flow.request() })
            }
        }
    }

    @Test fun `below the threshold the call starts with no dialog`() {
        show(availability(over = false))
        rule.onNodeWithTag(TAP).performClick()
        assertEquals(1, starts)
        rule.onNodeWithText("Hai già parlato molto questo mese").assertDoesNotExist()
    }

    @Test fun `over the threshold the warning comes first and Chiama lo stesso starts the call`() {
        show(availability(over = true))
        rule.onNodeWithTag(TAP).performClick()
        assertEquals(0, starts)
        rule.onNodeWithText("Hai già parlato molto questo mese").assertIsDisplayed()
        rule.onNodeWithText("Questo mese hai usato 130 minuti", substring = true).assertIsDisplayed()
        rule.onNodeWithText("Chiama lo stesso").performClick()
        assertEquals(1, starts)
        rule.onNodeWithText("Hai già parlato molto questo mese").assertDoesNotExist()
    }

    @Test fun `Non ora does not start the call and the warning comes back next time`() {
        show(availability(over = true))
        rule.onNodeWithTag(TAP).performClick()
        rule.onNodeWithText("Non ora").performClick()
        assertEquals(0, starts)
        rule.onNodeWithText("Hai già parlato molto questo mese").assertDoesNotExist()
        rule.onNodeWithTag(TAP).performClick()
        rule.onNodeWithText("Hai già parlato molto questo mese").assertIsDisplayed()
    }

    @Test fun `once accepted the warning is not shown again in the same lesson`() {
        show(availability(over = true))
        rule.onNodeWithTag(TAP).performClick()
        rule.onNodeWithText("Chiama lo stesso").performClick()
        rule.onNodeWithTag(TAP).performClick()
        assertEquals(2, starts)
        rule.onNodeWithText("Hai già parlato molto questo mese").assertDoesNotExist()
    }

    @Test fun `the minutes are in the singular for one`() {
        show(availability(over = true, minutes = 1))
        rule.onNodeWithTag(TAP).performClick()
        rule.onNodeWithText("Questo mese hai usato 1 minuto di chiamata", substring = true).assertIsDisplayed()
    }

    @Test fun `offline says it and starts nothing`() {
        show(availability(over = true), online = false)
        rule.onNodeWithTag(TAP).performClick()
        assertEquals(1, offlineToasts)
        assertEquals(0, starts)
        rule.onNodeWithText("Hai già parlato molto questo mese").assertDoesNotExist()
    }

    @Test fun `without the microphone permission nothing starts and no bar is asked for`() {
        shadowOf(ApplicationProvider.getApplicationContext<android.app.Application>())
            .denyPermissions(Manifest.permission.RECORD_AUDIO)
        show(availability(over = false), introSeen = false)
        rule.onNodeWithTag(TAP).performClick()
        assertEquals(0, starts)
        // First call ever: the explanation of lesson-call.md section 10.1 comes first.
        rule.onNodeWithText("Chiamare il professore").assertIsDisplayed()
        rule.onNodeWithText("Non ora").performClick()
        assertEquals(0, starts)
    }

    @Test fun `the first call explains itself even when the microphone is already granted`() {
        show(availability(over = false), providers = cloud, introSeen = false)
        rule.onNodeWithTag(TAP).performClick()
        assertEquals(0, starts)
        rule.onNodeWithText("Chiamare il professore").assertIsDisplayed()
        rule.onNodeWithText("Continua").performClick()
        rule.waitForIdle()
        assertEquals(1, starts)
    }

    @Test fun `the first call dialog names the speech, model and voice providers`() {
        show(availability(over = false), providers = cloud, introSeen = false)
        rule.onNodeWithTag(TAP).performClick()
        rule.onNodeWithText("la tua voce va a ElevenLabs, che la trascrive", substring = true).assertIsDisplayed()
        rule.onNodeWithText("i risultati degli esercizi vanno a OpenRouter", substring = true).assertIsDisplayed()
        rule.onNodeWithText("vanno a ElevenLabs, che le legge", substring = true).assertIsDisplayed()
    }

    @Test fun `with a transcription on the server the dialog does not say the voice leaves it`() {
        val local = cloud.copy(stt = SttEngine("local", external = false), llm = LlmProvider.Anthropic)
        show(availability(over = false), providers = local, introSeen = false)
        rule.onNodeWithTag(TAP).performClick()
        rule.onNodeWithText("La tua voce viene trascritta sul tuo server", substring = true).assertIsDisplayed()
        rule.onNodeWithText("vanno a Anthropic", substring = true).assertIsDisplayed()
    }

    @Test fun `unknown providers are described, not guessed`() {
        show(availability(over = false), introSeen = false)
        rule.onNodeWithTag(TAP).performClick()
        rule.onNodeWithText("va a un servizio di trascrizione configurato", substring = true).assertIsDisplayed()
        rule.onNodeWithText("un servizio di intelligenza artificiale", substring = true).assertIsDisplayed()
        rule.onNodeWithText("un servizio di sintesi vocale configurato", substring = true).assertIsDisplayed()
        rule.onNodeWithText("ElevenLabs", substring = true).assertDoesNotExist()
    }

    private fun flow(ensure: (() -> Unit) -> Unit): CallStartFlow {
        val context = ApplicationProvider.getApplicationContext<android.app.Application>()
        return CallStartFlow(
            requestMicrophone = { it() },
            availability = { availability(over = false) },
            isOnline = { true },
            onOffline = { offlineToasts++ },
            onStart = { starts++ },
            warningAccepted = { false },
            setWarningAccepted = {},
            ensureNotifications = ensure,
        )
    }

    @Test fun `the notification permission is asked after the microphone and before the call starts`() {
        var proceed: (() -> Unit)? = null
        val flow = flow { proceed = it }
        flow.request()
        assertEquals(0, starts)
        proceed!!.invoke()
        assertEquals(1, starts)
    }

    @Test fun `without the microphone the notification permission is not asked`() {
        var asked = 0
        val context = ApplicationProvider.getApplicationContext<android.app.Application>()
        val flow =
            CallStartFlow(
                requestMicrophone = {},
                availability = { availability(over = false) },
                isOnline = { true },
                onOffline = {},
                onStart = { starts++ },
                warningAccepted = { false },
                setWarningAccepted = {},
                ensureNotifications = { asked++ },
            )
        flow.request()
        assertEquals(0, asked)
        assertEquals(0, starts)
    }

    @Test fun `the notification permission is reported granted before Android 13 or when held`() {
        val context = ApplicationProvider.getApplicationContext<android.app.Application>()
        shadowOf(context).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        assertTrue(notificationsGranted(context))
        shadowOf(context).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
        assertFalse(notificationsGranted(context))
    }

    @Test fun `the call control is in the top bar only when offered`() {
        var offered by mutableStateOf(false)
        rule.setContent {
            TeachTheme(darkTheme = false) {
                LessonTopBar(
                    title = "Lezione",
                    subtitle = null,
                    progress = 0f,
                    showIndexButton = false,
                    onClose = {},
                    onIndex = {},
                    onCall = if (offered) ({ starts++ }) else null,
                )
            }
        }
        rule.onNodeWithTag(CALL_BUTTON_TAG).assertDoesNotExist()
        offered = true
        rule.onNodeWithTag(CALL_BUTTON_TAG).assertIsDisplayed()
        rule.onNodeWithTag(CALL_BUTTON_TAG).performClick()
        assertEquals(1, starts)
    }

    @Test fun `the control is hidden while a call is on the bar and back after it ends`() {
        val on = availability(over = false)
        assertTrue(callButtonVisible(on, CallPhase.Idle))
        assertFalse(callButtonVisible(on, CallPhase.Connecting))
        assertFalse(callButtonVisible(on, CallPhase.Active))
        assertFalse(callButtonVisible(on, CallPhase.Paused))
        assertTrue(callButtonVisible(on, CallPhase.Ended))
        assertTrue(callButtonVisible(on, CallPhase.Error))
        assertFalse(callButtonVisible(CallAvailability.Unavailable, CallPhase.Idle))
    }
}
