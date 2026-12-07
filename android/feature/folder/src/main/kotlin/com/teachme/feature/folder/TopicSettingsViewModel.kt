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
import java.util.concurrent.atomic.AtomicBoolean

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

    /** An event of the flow: right after "Conferma le abilità", or the first real next-step card (socratic-flow.md 5). */
    Flow,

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

    /** The introduction asks to open itself (the fallback trigger: first real next-step card of the Topic). */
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

        /**
         * In memory only: the sheet is due and some trigger holds it, not yet opened. It dies with this view model, so a
         * Topic left before the sheet opened (the stored flag still unset) offers it again on the next visit.
         */
        private val introHeld = AtomicBoolean(false)

        /** Peek at the stored flag, then take the in-memory hold: of several simultaneous callers only one wins. */
        private suspend fun holdMethodIntro(): Boolean =
            !libraryState.methodIntroSeen(topicId) && introHeld.compareAndSet(false, true)

        /** The introduction opened: the stored flag is set now (never before), so that a crash or a kill never reopens it. */
        fun onIntroOpened() {
            viewModelScope.launch { libraryState.markMethodIntroSeen(topicId) }
        }

        /**
         * Trigger 1 (socratic-flow.md 5, T4): right after "Conferma le abilità". Takes the hold when [topic] is socratic and
         * the sheet was never opened, and says whether the caller must open it now (and skip its plain toast). The hold
         * is atomic, so a second trigger at the same moment (the fallback) finds it taken and opens nothing. The stored
         * flag is set only by [onIntroOpened].
         */
        suspend fun claimMethodIntroAfterConfirm(topic: Topic?): Boolean =
            topic?.tutoringMode == TutoringMode.Socratic && holdMethodIntro()

        /**
         * Trigger 3, the fallback (socratic-flow.md 5): a real next-step card (not the waiting one, not "Conferma le abilità")
         * is on Lessons for [topic] and the flag is unset. Opens the introduction by itself the first time, in socratic mode
         * only (topic-settings.md section 5). The screen calls it only when no other sheet is open.
         */
        fun onMethodIntroCardDue(topic: Topic) {
            if (topic.tutoringMode != TutoringMode.Socratic) return
            viewModelScope.launch {
                // Peek and hold in one step: two cards drawn at once cannot both open the introduction.
                if (holdMethodIntro()) effectChannel.send(TopicSettingsEffect.OpenIntro)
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
