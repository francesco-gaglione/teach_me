package com.teachme.feature.settings

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.DictationLanguage
import com.teachme.core.model.DictationPreferences
import com.teachme.core.model.SttCapability
import com.teachme.core.model.SttEngine
import com.teachme.core.model.SttRepository
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import javax.inject.Inject

/**
 * State of the "Dettatura" section. [visible] follows the last known server capability: false until it is known and
 * whenever the server reports dictation off, so the group is then not drawn at all (dictation.md section 11).
 *
 * Engine (dictation.md section 11.1): [engines] and [defaultEngine] come from the server; [selectedEngine] is the
 * stored choice when the server still offers it, else null (no choice). The engine row is shown with two or more
 * [engines] ([showEngineChoice]). [effectiveEngine] is the choice or else the default; [effectiveIsExternal] drives
 * the notice that the audio leaves the home server; [hasLocalFallback] tells that `local` is configured.
 */
data class DictationUiState(
    val visible: Boolean = false,
    val enabled: Boolean = true,
    val language: DictationLanguage = DictationLanguage.Automatic,
    val engines: List<SttEngine> = emptyList(),
    val defaultEngine: String? = null,
    val selectedEngine: String? = null,
    val effectiveEngine: String? = null,
    val effectiveIsExternal: Boolean = false,
    val hasLocalFallback: Boolean = false,
) {
    val showEngineChoice: Boolean get() = engines.size >= 2
}

/** The "Dettatura" section of Settings: values are local to the device, the capability comes from the server. */
@HiltViewModel
class DictationViewModel
    @Inject
    constructor(
        private val stt: SttRepository,
        private val preferences: DictationPreferences,
    ) : ViewModel() {
        private val _state = MutableStateFlow(DictationUiState())
        private var capability: SttCapability? = null
        private var engineChoice: String? = null
        val state: StateFlow<DictationUiState> = _state.asStateFlow()

        init {
            viewModelScope.launch {
                stt.capability.collect { capability ->
                    this@DictationViewModel.capability = capability
                    _state.update { it.copy(visible = capability?.available == true).withEngines() }
                }
            }
            viewModelScope.launch {
                preferences.engine.collect { id ->
                    engineChoice = id
                    _state.update { it.withEngines() }
                }
            }
            viewModelScope.launch {
                preferences.enabled.collect { on -> _state.update { it.copy(enabled = on) } }
            }
            viewModelScope.launch {
                preferences.language.collect { language -> _state.update { it.copy(language = language) } }
            }
        }

        /** Opening Settings asks the capability again; a failure leaves the last known value. */
        fun onStarted() {
            viewModelScope.launch { stt.refreshCapability() }
        }

        fun onEnabledChanged(on: Boolean) {
            viewModelScope.launch { preferences.setEnabled(on) }
        }

        fun onLanguageSelected(language: DictationLanguage) {
            viewModelScope.launch { preferences.setLanguage(language) }
        }

        /** Stores the engine the user picked; null goes back to "no choice" (the server default). */
        fun onEngineSelected(id: String?) {
            viewModelScope.launch { preferences.setEngine(id) }
        }

        private fun DictationUiState.withEngines(): DictationUiState {
            val capability = capability
            val effective = capability?.effectiveEngine(engineChoice)
            return copy(
                engines = capability?.engines.orEmpty(),
                defaultEngine = capability?.defaultEngine,
                selectedEngine = capability?.validChoice(engineChoice),
                effectiveEngine = effective?.id,
                effectiveIsExternal = effective?.external == true,
                hasLocalFallback = capability?.hasLocalFallback == true,
            )
        }
    }
