package com.teachme.feature.lesson

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.teachme.sdui.logic.Section

/**
 * The TopBar subtitle: "Sezione k di N" for a lesson, "Domanda k di N" for a diagnostic or an assessment (the counter lives
 * in the TopBar only, never next to a verdict: assessment-lessons.md section 2), "Introduzione" on step 0.
 */
@Composable
internal fun lessonSubtitle(
    ready: LessonUiState.Ready,
    current: Section,
): String? {
    val number = current.number
    return when {
        ready.readOnly -> stringResource(R.string.lesson_subtitle_completed)
        !ready.sections.showsProgress -> null
        number == null -> stringResource(R.string.lesson_subtitle_intro)
        ready.paged -> stringResource(R.string.lesson_subtitle_question, number, ready.sections.numberedCount)
        else -> stringResource(R.string.lesson_subtitle_section, number, ready.sections.numberedCount)
    }
}
