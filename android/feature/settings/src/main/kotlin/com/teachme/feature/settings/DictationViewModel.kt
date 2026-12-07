package com.teachme.feature.settings

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.DictationLanguage
import com.teachme.core.model.DictationPreferences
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
 */
data class DictationUiState(
    val visible: Boolean = false,
    val enabled: Boolean = true,
    val language: DictationLanguage = DictationLanguage.Automatic,
)

/** The "Dettatura" section of Settings: values are local to the device, the capability comes from the server. */
@HiltViewModel
class DictationViewModel
    @Inject
    constructor(
        private val stt: SttRepository,
        private val preferences: DictationPreferences,
    ) : ViewModel() {
        private val _state = MutableStateFlow(DictationUiState())
        val state: StateFlow<DictationUiState> = _state.asStateFlow()

        init {
            viewModelScope.launch {
                stt.capability.collect { capability ->
                    _state.update { it.copy(visible = capability?.available == true) }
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
    }
