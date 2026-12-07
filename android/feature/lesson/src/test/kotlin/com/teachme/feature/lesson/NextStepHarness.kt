package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.LoadError
import com.teachme.core.model.StepVia

/** Shows the next-step card alone, with [state], and counts what it asks of its owner. */
internal class NextStepHarness(
    private val rule: androidx.compose.ui.test.junit4.AndroidComposeTestRule<*, ComponentActivity>,
) {
    val started = mutableListOf<StepVia>()
    var map = 0
    var reviews = 0
    var settings = 0
    var tutor = 0
    var focused = 0
    var retried = 0

    /** Set before [show]: the landing after "Conferma le abilità" asks the card to take focus. */
    var newStepFocus = false

    val actions: NextStepActions get() = buildActions()

    private fun buildActions() =
        NextStepActions(
            onStart = { started += it },
            onRetryLoad = { retried++ },
            onOpenMap = { map++ },
            onOpenReview = { reviews++ },
            onOpenSettings = { settings++ },
            onTalkToTutor = { tutor++ },
            newStepFocus = newStepFocus,
            onNewStepFocused = { focused++ },
        )

    fun ready(
        step: com.teachme.core.model.NextStep,
        branchName: String? = "Fondamenti",
        starting: StepVia? = null,
        darkTheme: Boolean = false,
        fontScale: Float? = null,
        actionError: LoadError? = null,
        lastVia: StepVia? = null,
    ) = show(
        NextStepUiState(
            NextStepLoad.Ready,
            step,
            branchName,
            starting = starting,
            actionError = actionError,
            lastVia = lastVia,
        ),
        darkTheme,
        fontScale,
    )

    fun show(
        state: NextStepUiState,
        darkTheme: Boolean = false,
        fontScale: Float? = null,
    ) {
        rule.setContent {
            TeachTheme(darkTheme = darkTheme) {
                val density = LocalDensity.current
                CompositionLocalProvider(
                    LocalDensity provides if (fontScale != null) Density(density.density, fontScale) else density,
                ) {
                    Column(Modifier.fillMaxWidth().padding(16.dp)) { NextStepCard(state, actions) }
                }
            }
        }
    }
}
