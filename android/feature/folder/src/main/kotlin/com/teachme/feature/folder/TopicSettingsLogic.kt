package com.teachme.feature.folder

import androidx.annotation.StringRes
import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillsState
import com.teachme.core.model.Topic
import com.teachme.core.model.TutoringMode

/** Lowest and highest target level a person can choose (`folders-topics.md` section 1). */
internal const val TARGET_LEVEL_MIN = 4
internal const val TARGET_LEVEL_MAX = 5

/**
 * What saving would change, as string resources of the "Cosa cambia" panel (topic-settings.md section 4). A group is
 * empty when its control did not change; [nextLesson] is set once, for any mode change.
 */
internal data class Consequences(
    val nextLesson: Boolean = false,
    @StringRes val mode: List<Int> = emptyList(),
    @StringRes val target: List<Int> = emptyList(),
) {
    val isEmpty: Boolean get() = !nextLesson && mode.isEmpty() && target.isEmpty()
}

/** The consequences of moving [saved] to ([mode], [target]): a pure function of the table of topic-settings.md section 4. */
internal fun consequences(
    saved: Topic,
    mode: TutoringMode,
    target: Int,
): Consequences {
    val modeLines =
        when {
            mode == saved.tutoringMode -> emptyList()
            mode == TutoringMode.Socratic ->
                listOfNotNull(
                    when (saved.skillsState) {
                        SkillsState.Proposed -> R.string.consequence_to_socratic_proposed
                        SkillsState.Confirmed -> R.string.consequence_to_socratic_confirmed
                        SkillsState.None, SkillsState.Generating -> R.string.consequence_to_socratic_preparing
                        SkillsState.Unknown -> null
                    },
                    R.string.consequence_to_socratic_path,
                )
            else ->
                listOf(
                    R.string.consequence_to_standard_free,
                    R.string.consequence_to_standard_kept,
                    R.string.consequence_to_standard_final,
                )
        }
    val targetLines =
        when {
            target == saved.targetLevel -> emptyList()
            target > saved.targetLevel ->
                listOfNotNull(
                    R.string.consequence_target_up_proofs,
                    R.string.consequence_target_up_completed.takeIf { saved.completion == SkillCompletion.Completed },
                    R.string.consequence_target_up_below,
                    R.string.consequence_target_kept,
                )
            else ->
                listOfNotNull(
                    R.string.consequence_target_down_percent,
                    R.string.consequence_target_down_kept,
                    R.string.consequence_target_kept,
                    R.string.consequence_target_down_recheck.takeIf {
                        saved.completion == SkillCompletion.NeedsRecheck
                    },
                )
        }
    return Consequences(nextLesson = modeLines.isNotEmpty(), mode = modeLines, target = targetLines)
}
