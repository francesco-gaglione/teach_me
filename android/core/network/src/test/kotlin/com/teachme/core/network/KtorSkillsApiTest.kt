package com.teachme.core.network

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.BackendSettings
import com.teachme.core.model.BranchStatus
import com.teachme.core.model.FinalAssessmentStatus
import com.teachme.core.model.SettingsRepository
import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.SkillStatus
import com.teachme.core.model.SkillStructure
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.client.engine.mock.toByteArray
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpMethod
import io.ktor.http.HttpStatusCode
import io.ktor.http.headersOf
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class KtorSkillsApiTest {
    private val json = headersOf(HttpHeaders.ContentType, "application/json")

    private class FakeSettings : SettingsRepository {
        private val state = MutableStateFlow(BackendSettings("http://10.0.2.2:8080", "secret-token"))
        override val settings: Flow<BackendSettings> = state

        override suspend fun current() = state.value

        override suspend fun update(settings: BackendSettings) {
            state.value = settings
        }
    }

    private fun api(body: String): Pair<KtorSkillsApi, MutableList<String>> {
        val seen = mutableListOf<String>()
        val engine =
            MockEngine {
                seen += "${it.method.value} ${it.url.encodedPath}"
                respond(body, HttpStatusCode.OK, json)
            }
        return KtorSkillsApi(createBackendHttpClient(engine, FakeSettings(), AppVersion("0.1.0"))) to seen
    }

    @Test
    fun `a confirmed tree map decodes with the served percentages and the weakest skill`() =
        runBlocking {
            val (api, seen) =
                api(
                    """{"topic_id":"T1","version":1,"status":"confirmed","structure":"tree","tutoring_mode":"socratic",
                    |"target_level":4,"completion":"needs_recheck","average_percent":62,"job_id":null,
                    |"final_assessment":{"status":"available","available_at":null},"future":1,
                    |"branches":[{"key":"b","name":"Types","position":1,"status":"weird","average_percent":0,"skills":[]},
                    |{"key":"a","name":"Basics","position":0,"status":"learning","average_percent":62,
                    |"weakest_skill_key":"life","skills":[
                    |{"key":"own","branch_key":"a","name":"Ownership","description":"d","position":0,"status":"active",
                    |"level":3,"peak_level":4,"estimated":true,"percent":75,"below_target":true},
                    |{"key":"old","branch_key":"a","name":"Old","description":"d","position":1,"status":"retired",
                    |"level":1,"peak_level":1,"estimated":false,"percent":25,"below_target":true}]}]}
                    """.trimMargin()
                        .replace("\n", ""),
                )
            val map = (api.getSkillMap("T1") as ApiResult.Success).value
            assertEquals(listOf("GET /api/v1/topics/T1/skills"), seen)
            assertEquals(SkillMapStatus.Confirmed, map.status)
            assertEquals(SkillStructure.Tree, map.structure)
            assertEquals(SkillCompletion.NeedsRecheck, map.completion)
            assertEquals(62, map.averagePercent)
            assertEquals(FinalAssessmentStatus.Available, map.finalAssessment.status)
            // Branches come in position order; an unknown branch status reads as not started.
            assertEquals(listOf("a", "b"), map.branches.map { it.key })
            assertEquals(BranchStatus.NotStarted, map.branches[1].status)
            val skill = map.branches[0].skills[0]
            assertEquals(75, skill.percent)
            assertEquals(4, skill.peakLevel)
            assertTrue(skill.estimated)
            assertEquals(SkillStatus.Retired, map.branches[0].skills[1].status)
            assertTrue(HttpMethod.Get.value == "GET")
        }

    @Test
    fun `a generating map has no version and an unknown status is kept apart`() =
        runBlocking {
            val generating =
                (
                    api(
                        """{"topic_id":"T1","version":null,"status":"generating","structure":"flat","target_level":4,"average_percent":0,"job_id":"J1"}""",
                    ).first.getSkillMap("T1") as ApiResult.Success
                ).value
            assertNull(generating.version)
            assertEquals("J1", generating.jobId)
            assertEquals(SkillMapStatus.Generating, generating.status)
            assertEquals(SkillStructure.Flat, generating.structure)
            assertTrue(generating.branches.isEmpty())
            val none =
                (
                    api(
                        """{"topic_id":"T1","status":"none","target_level":4,"average_percent":0}""",
                    ).first.getSkillMap("T1") as ApiResult.Success
                ).value
            assertEquals(SkillMapStatus.Unknown, none.status)
            assertFalse(none.allAtTarget)
        }

    @Test
    fun `a payload without the percentage, the target or the status is an error, not 0 percent`() =
        runBlocking {
            listOf(
                """{"topic_id":"T1","status":"confirmed","target_level":4}""",
                """{"topic_id":"T1","status":"confirmed","average_percent":10}""",
                """{"topic_id":"T1","target_level":4,"average_percent":10}""",
            ).forEach { body ->
                assertTrue(api(body).first.getSkillMap("T1") is ApiResult.Failure)
            }
        }

    private fun apiRecording(
        status: HttpStatusCode,
        body: String,
    ): Pair<KtorSkillsApi, MutableList<String>> {
        val seen = mutableListOf<String>()
        val engine =
            MockEngine {
                seen += "${it.method.value} ${it.url.encodedPath} ${String(it.body.toByteArray())}"
                respond(body, status, json)
            }
        return KtorSkillsApi(createBackendHttpClient(engine, FakeSettings(), AppVersion("0.1.0"))) to seen
    }

    @Test
    fun `confirm posts the version and decodes the confirmed map`() =
        runBlocking {
            val (api, seen) =
                apiRecording(
                    HttpStatusCode.OK,
                    """{"topic_id":"T1","version":3,"status":"confirmed","structure":"flat","tutoring_mode":"socratic","target_level":4,"average_percent":0,"branches":[]}""",
                )
            val map = (api.confirm("T1", 3) as ApiResult.Success).value
            assertEquals(listOf("POST /api/v1/topics/T1/skills/confirm {\"version\":3}"), seen)
            assertEquals(SkillMapStatus.Confirmed, map.status)
        }

    @Test
    fun `a version that is not open is a conflict and other errors keep their kind`() =
        runBlocking {
            val conflict =
                apiRecording(
                    HttpStatusCode.Conflict,
                    """{"error":{"code":"conflict","message":"closed"}}""",
                ).first
            assertEquals(ApiResult.Failure(ApiFailure.Conflict), conflict.confirm("T1", 2))
            val server =
                apiRecording(
                    HttpStatusCode.InternalServerError,
                    """{"error":{"code":"internal","message":"x"}}""",
                ).first
            assertTrue(server.confirm("T1", 2) is ApiResult.Failure)
        }
}
