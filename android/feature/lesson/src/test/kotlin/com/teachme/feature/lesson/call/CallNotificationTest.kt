package com.teachme.feature.lesson.call

import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CallNotificationTest {
    private fun actions(): List<String> =
        CallForegroundService
            .buildNotification(ApplicationProvider.getApplicationContext(), "Ownership")
            .actions
            .map { it.title.toString() }

    @Config(qualifiers = "it")
    @Test
    fun `the notification offers Termina chiamata`() {
        assertEquals(listOf("Termina chiamata"), actions())
    }

    @Config(qualifiers = "en")
    @Test
    fun `the notification offers End call in English`() {
        assertEquals(listOf("End call"), actions())
    }
}
