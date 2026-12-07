package com.teachme.feature.settings

import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiResult
import com.teachme.core.model.DictationLanguage
import com.teachme.core.model.DictationPreferences
import com.teachme.core.model.SttCapability
import com.teachme.core.model.SttRepository
import com.teachme.core.model.SttTranscript
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class DictationViewModelTest {
    private class FakeStt(
        var answer: SttCapability? = SttCapability(available = true),
    ) : SttRepository {
        private val state = MutableStateFlow<SttCapability?>(null)
        override val capability: StateFlow<SttCapability?> = state
        var refreshes = 0

        override suspend fun refreshCapability(): ApiResult<SttCapability> {
            refreshes++
            answer?.let { state.value = it }
            return ApiResult.Success(answer ?: SttCapability(available = false))
        }

        override suspend fun transcribe(
            wav: ByteArray,
            language: String?,
        ): ApiResult<SttTranscript> = error("not used")
    }

    private class FakePrefs : DictationPreferences {
        val enabledState = MutableStateFlow(true)
        val languageState = MutableStateFlow(DictationLanguage.Automatic)
        override val enabled = enabledState
        override val language = languageState
        override val introSeen = MutableStateFlow(false)
        override val permissionRequested = MutableStateFlow(false)

        override suspend fun setEnabled(enabled: Boolean) {
            enabledState.value = enabled
        }

        override suspend fun setLanguage(language: DictationLanguage) {
            languageState.value = language
        }

        override suspend fun setIntroSeen() = Unit

        override suspend fun setPermissionRequested() = Unit
    }

    private val stt = FakeStt()
    private val prefs = FakePrefs()

    @Before
    fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun test(body: suspend TestScope.(DictationViewModel) -> Unit) =
        runTest {
            val vm = DictationViewModel(stt, prefs)
            try {
                body(vm)
            } finally {
                vm.viewModelScope.cancel()
            }
        }

    @Test
    fun `the group is hidden until the server says dictation is available`() =
        test { vm ->
            runCurrent()
            assertFalse(vm.state.value.visible)
            vm.onStarted()
            runCurrent()
            assertEquals(1, stt.refreshes)
            assertTrue(vm.state.value.visible)
        }

    @Test
    fun `the group is hidden when the server reports dictation unavailable`() =
        test { vm ->
            stt.answer = SttCapability(available = false)
            vm.onStarted()
            runCurrent()
            assertFalse(vm.state.value.visible)
        }

    @Test
    fun `defaults are on and Automatica`() =
        test { vm ->
            runCurrent()
            assertTrue(vm.state.value.enabled)
            assertEquals(DictationLanguage.Automatic, vm.state.value.language)
        }

    @Test
    fun `turning the switch off persists and shows at once`() =
        test { vm ->
            runCurrent()
            vm.onEnabledChanged(false)
            runCurrent()
            assertFalse(prefs.enabledState.value)
            assertFalse(vm.state.value.enabled)
            vm.onEnabledChanged(true)
            runCurrent()
            assertTrue(prefs.enabledState.value)
            assertTrue(vm.state.value.enabled)
        }

    @Test
    fun `the chosen language persists`() =
        test { vm ->
            runCurrent()
            vm.onLanguageSelected(DictationLanguage.French)
            runCurrent()
            assertEquals(DictationLanguage.French, prefs.languageState.value)
            assertEquals(DictationLanguage.French, vm.state.value.language)
            vm.onLanguageSelected(DictationLanguage.Automatic)
            runCurrent()
            assertEquals(DictationLanguage.Automatic, vm.state.value.language)
        }

    @Test
    fun `a failed refresh keeps the last known capability`() =
        test { vm ->
            vm.onStarted()
            runCurrent()
            stt.answer = null
            vm.onStarted()
            runCurrent()
            assertTrue(vm.state.value.visible)
        }
}
