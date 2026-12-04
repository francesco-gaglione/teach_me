package com.teachme.core.data

import com.teachme.core.model.ManualUserScopes
import com.teachme.core.model.UserScope
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The "introduction seen" flag belongs to one user and one Topic (topic-settings.md section 5). */
internal class LibraryStateTest : DataStoreTest() {
    private val a = UserScope("user-a", "http://teach.test")
    private val b = UserScope("user-b", "http://teach.test")

    @Test
    fun `the flag is separate per user and per topic`() =
        runTest {
            val scopes = ManualUserScopes(a)
            val repo = DataStoreLibraryStateRepository(store("library"), scopes)
            assertFalse(repo.methodIntroSeen("t1"))
            repo.markMethodIntroSeen("t1")
            assertTrue(repo.methodIntroSeen("t1"))
            assertFalse(repo.methodIntroSeen("t2"))

            scopes.switchTo(b)
            assertFalse(repo.methodIntroSeen("t1"))

            scopes.switchTo(a)
            assertTrue(repo.methodIntroSeen("t1"))
        }

    @Test
    fun `only one of several simultaneous claims wins, and a later one loses`() =
        runTest {
            val repo = DataStoreLibraryStateRepository(store("library"), ManualUserScopes(a))
            val results = (1..8).map { async { repo.claimMethodIntro("t1") } }.awaitAll()
            assertEquals(1, results.count { it })
            assertFalse(repo.claimMethodIntro("t1"))
            assertTrue(repo.claimMethodIntro("t2"))
        }
}
