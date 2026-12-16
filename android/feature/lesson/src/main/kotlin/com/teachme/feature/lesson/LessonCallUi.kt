package com.teachme.feature.lesson

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachRadii
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.teachTween
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/** Gap between the exercise block and its ring, drawn in the margin so nothing reflows (lesson-call.md section 5). */
private val RING_GAP = 4.dp

private const val ITEM_WAIT_MS = 2_000L

/**
 * The closed ring around the exercise the teacher sent the learner to (lesson-call.md section 5, point 2): `stroke.selected`
 * in `accent`, outside the block. No fill: that stays free for the learner's own highlights. It fades out in
 * `motion.base` when [focused] ends. The block also says it in words, for TalkBack.
 */
@Composable
internal fun Modifier.callFocus(focused: Boolean): Modifier {
    val color = TeachTheme.colors.accent
    val stroke = TeachTheme.stroke.selected
    val radius = TeachRadii().md
    val alpha by animateFloatAsState(
        if (focused) 1f else 0f,
        teachTween(TeachTheme.motion.feedbackAppear),
        label = "callFocus",
    )
    val description = if (focused) stringResource(R.string.lesson_call_exercise_state) else null
    return this
        .then(if (description != null) Modifier.semantics { stateDescription = description } else Modifier)
        .drawBehind {
            if (alpha > 0f) {
                val outset = (RING_GAP + stroke / 2).toPx()
                drawRoundRect(
                    color = color,
                    topLeft = Offset(-outset, -outset),
                    size = Size(size.width + 2 * outset, size.height + 2 * outset),
                    cornerRadius = CornerRadius((radius + RING_GAP).toPx()),
                    style = Stroke(stroke.toPx()),
                    alpha = alpha,
                )
            }
        }
}

/**
 * Runs the scroll commands of the call (`show_block`, `start_exercise`): the block top goes [scrollGap] px below the top,
 * after a section revealed for it is in the list. The learner's own scroll stops an animation; the next command scrolls again.
 */
@Composable
internal fun CallScrollEffect(
    vm: LessonViewModel,
    listState: LazyListState,
    latestItems: State<List<LessonItem>>,
    scrollGap: Int,
) {
    val reducedMotion = TeachTheme.reducedMotion
    LaunchedEffect(vm) {
        vm.callScrollRequests.collect { request ->
            val key = blockKey(request.blockId)
            withTimeoutOrNull(ITEM_WAIT_MS) {
                snapshotFlow { indexOfKey(latestItems.value, key) }.first { it >= 0 }
            } ?: return@collect
            // The reveal of a new section scrolls to its title in the same frame: this scroll comes after it.
            withFrameNanos { }
            val index = indexOfKey(latestItems.value, key)
            if (index < 0) return@collect
            if (reducedMotion) {
                listState.scrollToItem(index, -scrollGap)
            } else {
                listState.animateScrollToItem(index, -scrollGap)
            }
        }
    }
}
