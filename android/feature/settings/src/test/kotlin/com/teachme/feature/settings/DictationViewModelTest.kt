package com.teachme.feature.settings

import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiResult
import com.teachme.core.model.DictationLanguage
import com.teachme.core.model.DictationPreferences
import com.teachme.core.model.SttCapability
import com.teachme.core.model.SttEngine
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
            engine: String?,
        ): ApiResult<SttTranscript> = error("not used")
    }

    private class FakePrefs : DictationPreferences {
        val enabledState = MutableStateFlow(true)
        val languageState = MutableStateFlow(DictationLanguage.Automatic)
        override val enabled = enabledState
        override val language = languageState
        val engineState = MutableStateFlow<String?>(null)
        override val engine = engineState
        override val introSeen = MutableStateFlow(false)
        override val permissionRequested = MutableStateFlow(false)
        override val callIntroSeen = MutableStateFlow(false)

        override suspend fun setCallIntroSeen() = Unit

        override suspend fun setEnabled(enabled: Boolean) {
            enabledState.value = enabled
        }

        override suspend fun setLanguage(language: DictationLanguage) {
            languageState.value = language
        }

        override suspend fun setEngine(id: String?) {
            engineState.value = id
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

    private val twoEngines =
        SttCapability(true, 120, listOf(SttEngine("local", false), SttEngine("elevenlabs", true)), "elevenlabs")

    @Test
    fun `with no choice the default engine is effective and external`() =
        test { vm ->
            stt.answer = twoEngines
            vm.onStarted()
            runCurrent()
            val s = vm.state.value
            assertTrue(s.showEngineChoice)
            assertEquals(2, s.engines.size)
            assertEquals("elevenlabs", s.defaultEngine)
            assertEquals(null, s.selectedEngine)
            assertEquals("elevenlabs", s.effectiveEngine)
            assertTrue(s.effectiveIsExternal)
            assertTrue(s.hasLocalFallback)
        }

    @Test
    fun `choosing local persists and makes the effective engine internal`() =
        test { vm ->
            stt.answer = twoEngines
            vm.onStarted()
            runCurrent()
            vm.onEngineSelected("local")
            runCurrent()
            assertEquals("local", prefs.engineState.value)
            assertEquals("local", vm.state.value.selectedEngine)
            assertEquals("local", vm.state.value.effectiveEngine)
            assertFalse(vm.state.value.effectiveIsExternal)
            vm.onEngineSelected(null)
            runCurrent()
            assertEquals(null, vm.state.value.selectedEngine)
            assertTrue(vm.state.value.effectiveIsExternal)
        }

    @Test
    fun `a stale stored choice is ignored`() =
        test { vm ->
            prefs.engineState.value = "gone"
            stt.answer = twoEngines
            vm.onStarted()
            runCurrent()
            assertEquals(null, vm.state.value.selectedEngine)
            assertEquals("elevenlabs", vm.state.value.effectiveEngine)
        }

    @Test
    fun `a single engine or an old server hides the choice and has no external notice`() =
        test { vm ->
            vm.onStarted()
            runCurrent()
            assertFalse(vm.state.value.showEngineChoice)
            assertEquals("local", vm.state.value.effectiveEngine)
            assertFalse(vm.state.value.effectiveIsExternal)
            assertTrue(vm.state.value.hasLocalFallback)
        }

    @Test
    fun `an external only server has no local fallback`() =
        test { vm ->
            stt.answer = SttCapability(true, 120, listOf(SttEngine("elevenlabs", true)), "elevenlabs")
            vm.onStarted()
            runCurrent()
            assertTrue(vm.state.value.effectiveIsExternal)
            assertFalse(vm.state.value.hasLocalFallback)
        }
}
