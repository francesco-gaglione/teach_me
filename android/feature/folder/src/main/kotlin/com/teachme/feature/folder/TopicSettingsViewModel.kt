package com.teachme.feature.folder

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.LibraryStateRepository
import com.teachme.core.model.Topic
import com.teachme.core.model.TopicRepository
import com.teachme.core.model.TutoringMode
import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** No answer or a 5xx: the "cannot reach the backend" message with "Riprova" (topic-settings.md section 6). */
private fun ApiFailure.isConnectionOrServerError(): Boolean =
    this is ApiFailure.Network ||
        this is ApiFailure.Unavailable ||
        (this is ApiFailure.Unexpected && (httpStatus ?: 0) >= HTTP_SERVER_ERROR)

private const val HTTP_SERVER_ERROR = 500

enum class SettingsSaveError { Generic, Network }

/** Where the introduction to the method was opened from (topic-settings.md section 5). */
enum class IntroOrigin {
    /** After a successful switch to socratic: also offers the way back to standard. */
    Switch,

    /** The first time the next-step card appears in a Topic. */
    FirstCard,

    /** From the skill map or from the settings. */
    Reopened,
    ;

    val canRevert: Boolean get() = this == Switch
}

/** The draft of the settings of one Topic: [saved] is the server's Topic, [mode] and [target] what the person chose. */
data class TopicSettingsUiState(
    val saved: Topic? = null,
    val mode: TutoringMode = TutoringMode.Socratic,
    val target: Int = TARGET_LEVEL_MIN,
    val saving: Boolean = false,
    val error: SettingsSaveError? = null,
) {
    val dirty: Boolean get() = saved != null && (mode != saved.tutoringMode || target != saved.targetLevel)
}

sealed interface TopicSettingsEffect {
    /** The Topic was saved: [topic] replaces the one on screen; a switch to socratic opens the introduction. */
    data class Saved(
        val topic: Topic,
        val modeChanged: Boolean,
        val targetChanged: Boolean,
    ) : TopicSettingsEffect

    /** The Topic is gone (`404`). */
    data object Gone : TopicSettingsEffect

    /** The introduction asks to open itself (first next-step card of the Topic). */
    data object OpenIntro : TopicSettingsEffect

    /** "Torna alla modalità standard" from the introduction succeeded. */
    data class Reverted(
        val topic: Topic,
    ) : TopicSettingsEffect

    data object RevertFailed : TopicSettingsEffect
}

/**
 * Draft, save and introduction flag of the topic settings (topic-settings.md). The choice is never stored on the
 * device: the Topic is always the server's. Only the "introduction seen" flag is app-local, per Topic and user.
 */
@HiltViewModel(assistedFactory = TopicSettingsViewModel.Factory::class)
class TopicSettingsViewModel
    @AssistedInject
    constructor(
        @Assisted private val topicId: String,
        private val topics: TopicRepository,
        private val libraryState: LibraryStateRepository,
    ) : ViewModel() {
        @AssistedFactory
        interface Factory {
            fun create(topicId: String): TopicSettingsViewModel
        }

        private val _state = MutableStateFlow(TopicSettingsUiState())
        val state: StateFlow<TopicSettingsUiState> = _state.asStateFlow()

        private val effectChannel = Channel<TopicSettingsEffect>(Channel.BUFFERED)
        val effects: Flow<TopicSettingsEffect> = effectChannel.receiveAsFlow()

        /** Starts a draft equal to [topic]. */
        fun open(topic: Topic) {
            _state.value = TopicSettingsUiState(saved = topic, mode = topic.tutoringMode, target = topic.targetLevel)
        }

        /** Drops the draft (the page closed). */
        fun reset() {
            _state.value = TopicSettingsUiState()
        }

        fun selectMode(mode: TutoringMode) = edit { it.copy(mode = mode, error = null) }

        fun selectTarget(target: Int) =
            edit { it.copy(target = target.coerceIn(TARGET_LEVEL_MIN, TARGET_LEVEL_MAX), error = null) }

        private fun edit(transform: (TopicSettingsUiState) -> TopicSettingsUiState) =
            _state.update { if (it.saving || it.saved == null) it else transform(it) }

        /** `PATCH` with only the changed fields. */
        fun save() {
            val s = _state.value
            val saved = s.saved ?: return
            if (s.saving || !s.dirty) return
            val modeChanged = s.mode != saved.tutoringMode
            val targetChanged = s.target != saved.targetLevel
            _state.update { it.copy(saving = true, error = null) }
            viewModelScope.launch {
                val result =
                    topics.updateTopic(
                        topicId,
                        tutoringMode = s.mode.takeIf { modeChanged },
                        targetLevel = s.target.takeIf { targetChanged },
                    )
                when (result) {
                    is ApiResult.Success -> {
                        _state.update { it.copy(saving = false, saved = result.value) }
                        effectChannel.send(TopicSettingsEffect.Saved(result.value, modeChanged, targetChanged))
                    }
                    is ApiResult.Failure ->
                        if (result.failure is ApiFailure.NotFound) {
                            _state.update { it.copy(saving = false) }
                            effectChannel.send(TopicSettingsEffect.Gone)
                        } else {
                            val error =
                                if (result.failure.isConnectionOrServerError()) {
                                    SettingsSaveError.Network
                                } else {
                                    SettingsSaveError.Generic
                                }
                            _state.update { it.copy(saving = false, error = error) }
                        }
                }
            }
        }

        /** The introduction opened: the flag is set now, so that a crash or a kill never opens it again by itself. */
        fun onIntroOpened() {
            viewModelScope.launch { libraryState.markMethodIntroSeen(topicId) }
        }

        /**
         * The next-step card was drawn for [topic] (the screen calls this): opens the introduction by itself the first time,
         * in socratic mode only (topic-settings.md section 5).
         */
        fun onNextStepCardShown(topic: Topic) {
            if (topic.tutoringMode != TutoringMode.Socratic) return
            viewModelScope.launch {
                // Check and mark in one step: two cards drawn at once cannot both open the introduction.
                if (libraryState.claimMethodIntro(topicId)) effectChannel.send(TopicSettingsEffect.OpenIntro)
            }
        }

        /** "Torna alla modalità standard" in the introduction. */
        fun revertToStandard() {
            viewModelScope.launch {
                when (val result = topics.updateTopic(topicId, tutoringMode = TutoringMode.Standard)) {
                    is ApiResult.Success -> effectChannel.send(TopicSettingsEffect.Reverted(result.value))
                    is ApiResult.Failure -> effectChannel.send(TopicSettingsEffect.RevertFailed)
                }
            }
        }
    }
