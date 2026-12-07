package com.teachme.core.data

import com.teachme.core.model.ManualUserScopes
import com.teachme.core.model.UserScope
import kotlinx.coroutines.test.runTest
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
}
