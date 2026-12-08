package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The strip of the cycle (socratic-flow.md 6) at the widths and font sizes where it used to clip. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class PathStripUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(
        width: Int,
        fontScale: Float,
    ) = rule.setContent {
        TeachTheme {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale)) {
                Box(Modifier.width(width.dp)) {
                    PathStrip(
                        listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.BranchCheck, PathStage.NextBranch),
                    )
                }
            }
        }
    }

    private fun assertNothingClipped(
        width: Int,
        fontScale: Float,
    ) {
        show(width, fontScale)
        val strip = rule.onNodeWithTag("path-strip").fetchSemanticsNode().boundsInRoot
        val labels =
            listOf(
                R.string.assessment_path_diagnostic,
                R.string.assessment_path_lessons,
                R.string.assessment_path_branch,
                R.string.assessment_path_next,
            ).map { rule.activity.getString(it) }
        labels.forEach { label ->
            val node = rule.onAllNodesWithText(label, useUnmergedTree = true).fetchSemanticsNodes().single()
            val bounds: Rect = node.boundsInRoot
            assertTrue(
                "$label sticks out of the strip: $bounds in $strip",
                bounds.left >= strip.left && bounds.right <= strip.right,
            )
            val results = mutableListOf<TextLayoutResult>()
            node.config
                .getOrNull(SemanticsActions.GetTextLayoutResult)
                ?.action
                ?.invoke(results)
            val layout = results.single()
            assertFalse("$label overflows its width", layout.didOverflowWidth)
            assertFalse("$label overflows its height", layout.didOverflowHeight)
            assertEquals("$label wraps inside its stage", 1, layout.lineCount)
        }
    }

    @Test
    fun `four stages at 480 dp and a font scale of 1,3 are not clipped`() = assertNothingClipped(480, 1.3f)

    @Test
    fun `four stages at 480 dp and a font scale of 1,15 are not clipped`() = assertNothingClipped(480, 1.15f)

    @Test
    fun `four stages at 480 dp and the normal font are not clipped`() = assertNothingClipped(480, 1f)

    @Test
    fun `a narrow width stacks the stages and clips nothing`() = assertNothingClipped(320, 1.3f)
}
