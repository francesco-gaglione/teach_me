package com.teachme.feature.settings

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.SttEngine
import com.teachme.core.ui.MicIntroDialog
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

private val Local = SttEngine("local", external = false)
private val Cloud = SttEngine("elevenlabs", external = true)

private fun state(
    engines: List<SttEngine>,
    default: String,
    effective: String = default,
    fallback: Boolean = engines.any { it.id == "local" },
) = DictationUiState(
    visible = true,
    engines = engines,
    defaultEngine = default,
    selectedEngine = effective.takeIf { it != default },
    effectiveEngine = effective,
    effectiveIsExternal = engines.first { it.id == effective }.external,
    hasLocalFallback = fallback,
)

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xhdpi")
class DictationSectionUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val picked = mutableListOf<String>()

    private fun show(state: DictationUiState) {
        rule.setContent {
            TeachTheme { DictationCard(state, DictationActions(onEngine = { picked += it })) }
        }
    }

    private val localNotice = "L'audio viene inviato al tuo server per essere trascritto."
    private val cloudStart = "L'audio viene inviato a ElevenLabs, un servizio esterno"
    private val fallbackSentence = "Se non risponde, la trascrizione passa al tuo server."

    @Test
    fun `the engine row is hidden with a single engine but the notice stays`() {
        show(state(listOf(Cloud), default = "elevenlabs", fallback = false))

        rule.onNodeWithText("Motore").assertDoesNotExist()
        rule.onNodeWithText("Sul tuo server").assertDoesNotExist()
        rule.onNodeWithText(cloudStart, substring = true).assertIsDisplayed()
    }

    @Test
    fun `two engines show the group, the default tag and the selected default`() {
        show(state(listOf(Local, Cloud), default = "local"))

        rule.onNodeWithText("Motore").assertIsDisplayed()
        rule.onNodeWithText("Predefinito").assertIsDisplayed()
        rule.onNodeWithContentDescription("Sul tuo server, predefinito").assertIsSelected()
        rule.onNodeWithText(localNotice).assertIsDisplayed()
    }

    @Test
    fun `the cloud row is read as an external service`() {
        show(state(listOf(Local, Cloud), default = "local"))
        rule.onNodeWithContentDescription("ElevenLabs, servizio esterno nel cloud").assertIsDisplayed()
    }

    @Test
    fun `tapping a row reports its id`() {
        show(state(listOf(Local, Cloud), default = "local"))
        rule.onNodeWithText("ElevenLabs (cloud)").performClick()
        assertEquals(listOf("elevenlabs"), picked)
    }

    @Test
    fun `the notice follows the effective engine and the fallback sentence needs local`() {
        show(state(listOf(Local, Cloud), default = "local", effective = "elevenlabs"))
        rule.onNodeWithText(cloudStart, substring = true).assertIsDisplayed()
        rule.onNodeWithText(fallbackSentence, substring = true).assertIsDisplayed()
        rule.onNodeWithContentDescription("ElevenLabs, servizio esterno nel cloud").assertIsSelected()
    }

    @Test
    fun `no fallback sentence without a local engine`() {
        show(state(listOf(Cloud), default = "elevenlabs", fallback = false))
        val text =
            rule
                .onNodeWithText(cloudStart, substring = true)
                .fetchSemanticsNode()
                .config
                .getOrNull(SemanticsProperties.Text)
                .orEmpty()
                .joinToString { it.text }
        assertEquals(false, text.contains(fallbackSentence))
    }

    @Test
    fun `the first-use dialog says local by default and names the cloud service otherwise`() {
        rule.setContent { TeachTheme { MicIntroDialog(Local, {}, {}) } }
        rule.onNodeWithText("lo invia al tuo server di casa", substring = true).assertIsDisplayed()
    }

    @Test
    fun `the first-use dialog for an external engine drops the not-kept promise`() {
        rule.setContent { TeachTheme { MicIntroDialog(Cloud, {}, {}) } }
        rule.onNodeWithText("lo invia a ElevenLabs, un servizio esterno", substring = true).assertIsDisplayed()
        rule.onNodeWithText("Impostazioni › Dettatura", substring = true).assertIsDisplayed()
    }
}
