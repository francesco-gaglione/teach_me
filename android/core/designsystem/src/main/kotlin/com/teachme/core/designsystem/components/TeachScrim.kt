package com.teachme.core.designsystem.components

import androidx.compose.foundation.background
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.teachme.core.designsystem.OVERLAY_OPACITY
import com.teachme.core.designsystem.TeachTheme

/** The dimming layer behind sheets and dialogs (same fill and opacity as the dialogs of this module). */
@Composable
fun Modifier.teachScrim(): Modifier = background(TeachTheme.colors.overlay.copy(alpha = OVERLAY_OPACITY))
