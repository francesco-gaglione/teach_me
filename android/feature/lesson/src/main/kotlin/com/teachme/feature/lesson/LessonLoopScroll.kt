package com.teachme.feature.lesson

import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.WindowWidthClass
import com.teachme.core.designsystem.currentWindowWidthClass
import com.teachme.sdui.logic.LoopScroll
import com.teachme.sdui.render.LoopAnchors
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.abs

/** Where the list sits on screen (root coordinates), for [LoopScroller]. Not state. */
internal class ListViewport {
    var top: Float = 0f
    var bottom: Float = 0f
}

internal fun Modifier.trackViewport(viewport: ListViewport): Modifier =
    onGloballyPositioned {
        val bounds = it.boundsInRoot()
        viewport.top = bounds.top
        viewport.bottom = bounds.bottom
    }

private const val IME_WAIT_MS = 600L
private const val SETTLE_FRAMES = 2
private const val STABLE_FRAMES = 3
private const val MAX_SETTLE_FRAMES = 40
private const val IME_SETTLE_FRAMES = 40
private const val IME_STABLE_FRAMES = 3

/**
 * The scrolls around an open answer that the list owns (open_answer.md S2.6, assessment-lessons.md 2): to the feedback panel
 * after a grade that opens a follow-up, to the follow-up from a locked "Continua", and to a field that got focus with the
 * keyboard open. The blocks only report where they are ([LoopAnchors]).
 */
internal class LoopScroller(
    private val anchors: LoopAnchors,
    private val listState: LazyListState,
    private val viewport: ListViewport,
    private val gapPx: Float,
    private val scrollMs: Int,
    private val scrollEasing: Easing,
    private val reducedMotion: () -> Boolean,
    private val compact: () -> Boolean,
    private val imeHeight: () -> Float,
    private val windowHeight: () -> Float,
    private val indexOf: (blockId: String) -> Int,
) {
    private var job: Job? = null

    /** The one loop scroll in flight: a new request replaces the previous one. */
    fun request(
        scope: CoroutineScope,
        action: suspend LoopScroller.() -> Unit,
    ) {
        job?.cancel()
        job = scope.launch { action() }
    }

    /** Stops the scroll in flight (the scroller is being replaced or left the composition). */
    fun cancel() {
        job?.cancel()
        job = null
    }

    private suspend fun settle() = repeat(SETTLE_FRAMES) { withFrameNanos { } }

    /** Frames until [read] stops changing: a block that was just composed still grows (entrance of the panel, text layout). */
    private suspend fun settled(read: () -> Float) {
        var last = Float.NaN
        var stable = 0
        var frames = 0
        while (stable < STABLE_FRAMES && frames++ < MAX_SETTLE_FRAMES) {
            withFrameNanos { }
            val now = read()
            stable = if (now == last) stable + 1 else 0
            last = now
        }
    }

    private suspend fun scrollBy(delta: Float) {
        // The reader is dragging the list: their hand wins.
        if (abs(delta) < 1f || listState.isScrollInProgress) return
        if (reducedMotion()) {
            listState.scrollBy(delta)
        } else {
            listState.animateScrollBy(delta, tween(scrollMs, easing = scrollEasing))
        }
    }

    private fun visibleHeight() = LoopScroll.visibleHeight(viewport.top, viewport.bottom, windowHeight(), imeHeight())

    /** After a grade that goes on: the top of the panel 24 dp under the top bar, the feedback is read first. */
    suspend fun afterGrade(blockId: String) {
        settled { anchors.entry(blockId).panelTop }
        val panelTop = anchors.entry(blockId).panelTop
        if (panelTop.isNaN()) return
        scrollBy(LoopScroll.scrollDelta(panelTop, viewport.top, gapPx))
    }

    /** From a locked "Continua": to the follow-up of [blockId]. False when it has none on screen (the caller scrolls to the block). */
    suspend fun toFollowUp(blockId: String): Boolean {
        val index = indexOf(blockId)
        if (index < 0) return false
        if (listState.layoutInfo.visibleItemsInfo.none { it.index == index }) listState.scrollToItem(index)
        settled { anchors.entry(blockId).turnTop }
        return alignFollowUp(blockId)
    }

    private suspend fun alignFollowUp(blockId: String): Boolean {
        val e = anchors.entry(blockId)
        if (e.turnTop.isNaN() || e.fieldTop.isNaN() || e.lineHeight.isNaN()) return false
        val target =
            LoopScroll.followUpTarget(
                e.turnTop,
                e.turnHeight,
                e.fieldTop,
                e.lineHeight,
                visibleHeight(),
                compact(),
                imeOpen = imeHeight() > 0f,
            )
        scrollBy(LoopScroll.scrollDelta(target, viewport.top, 0f))
        return true
    }

    /** The field got focus: wait for the keyboard (a hardware keyboard never shows one), then place the field. */
    suspend fun onFieldFocused(
        blockId: String,
        lines: Int,
        followUp: Boolean,
    ) {
        // Only with the keyboard open (a hardware keyboard shows none: then nothing moves, S2.6). Wait for it to stop growing.
        withTimeoutOrNull(IME_WAIT_MS) { snapshotFlow { imeHeight() }.first { it > 0f } } ?: return
        var last = -1f
        var stable = 0
        repeat(IME_SETTLE_FRAMES) {
            if (stable < IME_STABLE_FRAMES) {
                withFrameNanos { }
                val now = imeHeight()
                stable = if (now == last) stable + 1 else 0
                last = now
            }
        }
        settle()
        if (followUp && alignFollowUp(blockId)) return
        val e = anchors.entry(blockId)
        if (e.fieldTop.isNaN() || e.lineHeight.isNaN()) return
        scrollBy(LoopScroll.scrollDelta(LoopScroll.fieldTarget(e.fieldTop, e.lineHeight, lines), viewport.top, 0f))
    }
}

/** Wires the blocks' scroll requests to the list. */
@Composable
internal fun rememberLoopScroller(
    anchors: LoopAnchors,
    listState: LazyListState,
    viewport: ListViewport,
    items: State<List<LessonItem>>,
    gapPx: Float,
    scope: CoroutineScope = rememberCoroutineScope(),
): LoopScroller {
    val density = LocalDensity.current
    // The scroll after a grade: 300 ms, out (open_answer.md S2.6); the same token as a revealed section.
    val motion = TeachTheme.motion.sectionReveal
    val ime = WindowInsets.ime
    val window = LocalWindowInfo.current
    val reduced = rememberUpdatedState(TeachTheme.reducedMotion)
    val compact = rememberUpdatedState(currentWindowWidthClass() == WindowWidthClass.Compact)
    val scroller =
        remember(anchors, listState, viewport, gapPx) {
            LoopScroller(
                anchors,
                listState,
                viewport,
                gapPx,
                motion.durationMs,
                motion.easing,
                reducedMotion = { reduced.value },
                compact = { compact.value },
                imeHeight = { ime.getBottom(density).toFloat() },
                windowHeight = { window.containerSize.height.toFloat() },
                indexOf = { id -> indexOfKey(items.value, blockKey(id)) },
            )
        }
    DisposableEffect(scroller) { onDispose { scroller.cancel() } }
    remember(scroller, scope) {
        anchors.onGraded = { scroller.request(scope) { afterGrade(it) } }
        anchors.onFieldFocused =
            { id, lines, followUp -> scroller.request(scope) { onFieldFocused(id, lines, followUp) } }
        true
    }
    return scroller
}
