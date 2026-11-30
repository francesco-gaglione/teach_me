package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.SkillMap

/** Shows the tab "Cosa sai" on the map voice, with [state] as the map state. */
internal class SkillMapHarness(
    private val rule: androidx.compose.ui.test.junit4.AndroidComposeTestRule<*, ComponentActivity>,
) {
    val toggled = mutableListOf<Pair<String, Boolean>>()
    var retried = 0
    var jobRetried = 0
    var lessons = 0
    var confirms = 0
    var changes = 0

    fun show(
        map: SkillMap?,
        topicReady: Boolean = true,
        state: SkillMapUiState = SkillMapUiState(map = map, loading = map == null),
    ) {
        val actions =
            SkillMapActions(
                onRetry = { retried++ },
                onRetryJob = { jobRetried++ },
                onToggleBranch = { k, o -> toggled += k to o },
                onOpenSettings = {},
                onGoToLessons = { lessons++ },
                onConfirm = { confirms++ },
                onChangeSomething = { changes++ },
            )
        rule.setContent {
            TeachTheme {
                ProgressTab(
                    state = ProgressUiState(section = ProgressSection.Map),
                    actions = ProgressTabActions({}, {}, {}, {}, {}, {}),
                    originOf = { null },
                    hasUnfinishedLesson = false,
                    allLessonsCompleted = false,
                    skillMap = SkillMapSlot(state, actions, topicReady),
                )
            }
        }
    }
}
