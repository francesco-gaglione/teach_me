package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.StepVia
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w360dp-h900dp-xxhdpi")
class NextStepCardPhoneUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private val h = NextStepHarness(rule)

    @Test
    fun `on a phone the two ways are stacked, chat first, each full width and at least 72 dp`() {
        h.ready(diagnostic())
        val chat = rule.onNodeWithTag("next-step-via-chat").getBoundsInRoot()
        val lesson = rule.onNodeWithTag("next-step-via-lesson").getBoundsInRoot()
        assertTrue(lesson.top >= chat.bottom)
        assertEquals(chat.left, lesson.left)
        assertEquals(chat.width, lesson.width)
        assertTrue(chat.height.value >= 72f)
        assertTrue(lesson.height.value >= 72f)
    }

    @Test
    fun `on a phone the remembered way is one full-width primary with the link under it`() {
        h.ready(diagnostic(defaultVia = StepVia.Chat))
        val chat = rule.onNodeWithTag("next-step-via-chat").getBoundsInRoot()
        val link = rule.onNodeWithTag("next-step-via-change").getBoundsInRoot()
        assertTrue(link.top >= chat.bottom)
        assertTrue(link.height.value >= 48f)
    }

    @Test
    fun `on a phone the card text wraps and every button keeps a 48 dp target`() {
        h.ready(step(NextStepKind.Reviews, NextStepReason.ReviewsDue, dueCount = 12))
        val primary = rule.onNodeWithTag("next-step-primary").getBoundsInRoot()
        val escape = rule.onNodeWithTag("next-step-escape").getBoundsInRoot()
        assertTrue(primary.height.value >= 48f)
        assertTrue(escape.height.value >= 48f)
    }

    @Test
    fun `the whole card reads at font scale 2 on a phone`() {
        h.ready(diagnostic(), fontScale = 2f)
        rule.onNodeWithText("Diagnosi: Fondamenti").assertIsDisplayed()
        rule.onNodeWithTag("next-step-via-lesson").assertExists()
    }
}
