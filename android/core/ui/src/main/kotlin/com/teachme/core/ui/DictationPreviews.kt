package com.teachme.core.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.tooling.preview.Preview
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.DictationErrorKind

@Composable
private fun NoticeSamples() {
    Column(
        Modifier.background(TeachTheme.colors.bg).padding(TeachTheme.spacing.md),
        verticalArrangement = Arrangement.spacedBy(TeachTheme.spacing.sm),
    ) {
        DictationErrorKind.entries.forEach { DictationNotice(it, canRetry = it.retriable(), {}, {}) }
    }
}

private fun DictationErrorKind.retriable() =
    this == DictationErrorKind.Network ||
        this == DictationErrorKind.Timeout ||
        this == DictationErrorKind.EngineUnavailable ||
        this == DictationErrorKind.Other

@Preview(name = "Dictation notices light", showBackground = true, widthDp = 420)
@Composable
private fun NoticesLightPreview() = TeachTheme(darkTheme = false) { NoticeSamples() }

@Preview(name = "Dictation notices dark", showBackground = true, widthDp = 420)
@Composable
private fun NoticesDarkPreview() = TeachTheme(darkTheme = true) { NoticeSamples() }

@Preview(name = "Dictation notices font 2.0", showBackground = true, widthDp = 360, fontScale = 2f)
@Composable
private fun NoticesLargeFontPreview() = TeachTheme(darkTheme = false) { NoticeSamples() }
