package com.teachme.sdui.render

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.teachme.core.model.DictationSelection
import com.teachme.core.model.DictationState
import com.teachme.core.ui.DictationHost

/** A dictation host the tests drive by hand: it records the calls and shows whatever state the test sets. */
internal class FakeDictationHost(
    available: Boolean = true,
) : DictationHost {
    override var state: DictationState by mutableStateOf(DictationState.Idle)
    override var micAvailable: Boolean by mutableStateOf(available)
    override var callActive: Boolean by mutableStateOf(false)
    var startedField: String? = null
    var startSelection: (() -> DictationSelection)? = null
    var stopped = 0
    var acknowledged = 0

    override fun start(
        fieldId: String,
        selection: () -> DictationSelection,
    ) {
        startedField = fieldId
        startSelection = selection
    }

    override fun stop() {
        stopped++
    }

    override fun cancel() {
        state = DictationState.Idle
    }

    override fun retry() = Unit

    override fun dismissError() {
        state = DictationState.Idle
    }

    override fun acknowledgeInserted() {
        acknowledged++
        state = DictationState.Idle
    }

    override fun rebind(
        fieldId: String,
        selection: () -> DictationSelection,
    ) = Unit

    override fun fieldLeft(fieldId: String) = Unit
}
