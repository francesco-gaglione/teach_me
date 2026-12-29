package com.teachme.core.data

import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import com.teachme.core.model.DictationLanguage
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

internal class DictationPreferencesTest : DataStoreTest() {
    @Test
    fun `dictation is on, automatic and unexplained until the user decides`() =
        runTest {
            val prefs = DataStoreDictationPreferences(store("settings"))
            assertTrue(prefs.enabled.first())
            assertEquals(DictationLanguage.Automatic, prefs.language.first())
            assertFalse(prefs.introSeen.first())
            assertFalse(prefs.permissionRequested.first())
            assertFalse(prefs.callIntroSeen.first())
        }

    @Test
    fun `accepting the old call dialog does not count for the new one`() =
        runTest {
            val store = store("settings")
            store.edit { it[booleanPreferencesKey("call_intro_seen")] = true }
            val prefs = DataStoreDictationPreferences(store)
            assertFalse(prefs.callIntroSeen.first())
            prefs.setCallIntroSeen()
            assertTrue(prefs.callIntroSeen.first())
        }

    @Test
    fun `the choices come back after a restart`() =
        runTest {
            val prefs = DataStoreDictationPreferences(store("settings"))
            prefs.setEnabled(false)
            prefs.setLanguage(DictationLanguage.German)
            prefs.setIntroSeen()
            prefs.setPermissionRequested()
            prefs.setCallIntroSeen()
            killProcess()
            val again = DataStoreDictationPreferences(store("settings"))
            assertFalse(again.enabled.first())
            assertEquals(DictationLanguage.German, again.language.first())
            assertTrue(again.introSeen.first())
            assertTrue(again.permissionRequested.first())
            assertTrue(again.callIntroSeen.first())
        }

    @Test
    fun `choosing automatic again removes the fixed language`() =
        runTest {
            val prefs = DataStoreDictationPreferences(store("settings"))
            prefs.setLanguage(DictationLanguage.Italian)
            prefs.setLanguage(DictationLanguage.Automatic)
            assertEquals(DictationLanguage.Automatic, prefs.language.first())
        }

    @Test
    fun `the engine choice is empty by default, persists and can be removed`() =
        runTest {
            val prefs = DataStoreDictationPreferences(store("settings"))
            assertEquals(null, prefs.engine.first())
            prefs.setEngine("local")
            killProcess()
            val again = DataStoreDictationPreferences(store("settings"))
            assertEquals("local", again.engine.first())
            again.setEngine(null)
            assertEquals(null, again.engine.first())
        }

    @Test
    fun `the meter reads silence as zero and a full scale tone as one`() {
        assertEquals(0f, levelOf(ByteArray(3200), 3200), 0f)
        val loud = ByteArray(3200)
        for (i in 0 until 1600) {
            val v = if (i % 2 == 0) 32767 else -32768
            loud[2 * i] = v.toByte()
            loud[2 * i + 1] = (v shr 8).toByte()
        }
        assertEquals(1f, levelOf(loud, 3200), 0.01f)
    }
}
