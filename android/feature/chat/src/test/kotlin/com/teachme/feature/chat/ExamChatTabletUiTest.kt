package com.teachme.feature.chat

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Tablet landscape, 1280 x 800 dp (the reference size of chat.md section 2). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xhdpi")
class ExamChatTabletUiTest : ExamChatScenarios() {
    @Test
    fun `the strip stays inside the 600 dp reading column`() {
        h.show(readyState(diagnostic()))
        val chip = rule.onNodeWithText("Diagnosi in corso").getBoundsInRoot()
        val button = rule.onNodeWithContentDescription("Abbandona la diagnosi").getBoundsInRoot()
        rule.onNodeWithContentDescription("Abbandona la diagnosi").assertIsDisplayed()
        assertTrue((button.right - chip.left).value <= 600f)
    }
}
