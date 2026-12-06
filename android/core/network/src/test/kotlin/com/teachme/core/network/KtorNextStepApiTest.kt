package com.teachme.core.network

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.BackendSettings
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.NextStepRefusal
import com.teachme.core.model.SettingsRepository
import com.teachme.core.model.StartedStep
import com.teachme.core.model.StepVia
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
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class KtorNextStepApiTest {
    private val json = headersOf(HttpHeaders.ContentType, "application/json")

    private class FakeSettings : SettingsRepository {
        private val state = MutableStateFlow(BackendSettings("http://10.0.2.2:8080", "secret-token"))
        override val settings: Flow<BackendSettings> = state

        override suspend fun current() = state.value

        override suspend fun update(settings: BackendSettings) {
            state.value = settings
        }
    }

    private class Recorded(
        val api: KtorNextStepApi,
        val seen: MutableList<String>,
        val bodies: MutableList<String>,
    )

    private fun api(
        body: String,
        status: HttpStatusCode = HttpStatusCode.OK,
    ): Recorded {
        val seen = mutableListOf<String>()
        val bodies = mutableListOf<String>()
        val engine =
            MockEngine {
                seen += "${it.method.value} ${it.url.encodedPath}"
                if (it.method == HttpMethod.Post) bodies += it.body.toByteArray().decodeToString()
                respond(body, status, json)
            }
        return Recorded(
            KtorNextStepApi(createBackendHttpClient(engine, FakeSettings(), AppVersion("0.1.0"))),
            seen,
            bodies,
        )
    }

    private fun error(code: String) = """{"error":{"code":"$code","message":"m"}}"""

    @Test
    fun `a step with both ways decodes with the remembered choice and ignores the skill key`() =
        runBlocking {
            val r =
                api(
                    """{"kind":"diagnostic","reason":"branch_start","branch_key":"basics","skill_key":"secret",
                    |"lesson_id":null,"job_id":null,"via":["chat","lesson"],"default_via":"lesson","future":1}
                    """.trimMargin().replace("\n", ""),
                )
            val step = (r.api.getNextStep("T1") as ApiResult.Success).value
            assertEquals(listOf("GET /api/v1/topics/T1/next-step"), r.seen)
            assertEquals(NextStepKind.Diagnostic, step.kind)
            assertEquals(NextStepReason.BranchStart, step.reason)
            assertEquals("basics", step.branchKey)
            assertEquals(listOf(StepVia.Chat, StepVia.Lesson), step.via)
            assertEquals(StepVia.Lesson, step.defaultVia)
        }

    @Test
    fun `a default way that is not one of the offered ones is dropped, and unknown enums are read as unknown`() =
        runBlocking {
            val r =
                api("""{"kind":"teleport","reason":"because","via":["chat","carrier_pigeon"],"default_via":"lesson"}""")
            val step = (r.api.getNextStep("T1") as ApiResult.Success).value
            assertEquals(NextStepKind.Unknown, step.kind)
            assertEquals(NextStepReason.Unknown, step.reason)
            assertEquals(listOf(StepVia.Chat), step.via)
            assertNull(step.defaultVia)
        }

    @Test
    fun `a waiting step carries the job, the cooldown and the due count`() =
        runBlocking {
            val r =
                api(
                    """{"kind":"wait","reason":"assessment_cooldown","job_id":"J1","available_at":"2026-12-02T10:00:00Z",
                    |"due_count":3,"via":[]}
                    """.trimMargin()
                        .replace("\n", ""),
                )
            val step = (r.api.getNextStep("T1") as ApiResult.Success).value
            assertEquals("J1", step.jobId)
            assertEquals(3, step.dueCount)
            assertEquals(java.time.Instant.parse("2026-12-02T10:00:00Z"), step.availableAt)
            assertTrue(step.via.isEmpty())
        }

    @Test
    fun `start posts the kind, branch and way of the step shown and reads the lesson job`() =
        runBlocking {
            val r =
                api(
                    """{"via":"lesson","job":{"id":"J2","topic_id":"T1","kind":"lesson_generation","status":"queued",
                    |"attempt":1,"created_at":"2026-12-01T10:00:00Z"}}
                    """.trimMargin().replace("\n", ""),
                    HttpStatusCode.Accepted,
                )
            val started =
                (
                    r.api.start(
                        "T1",
                        NextStepKind.Diagnostic,
                        "basics",
                        StepVia.Lesson,
                    ) as ApiResult.Success
                ).value
            assertEquals(listOf("POST /api/v1/topics/T1/next-step/start"), r.seen)
            assertEquals("""{"kind":"diagnostic","branch_key":"basics","via":"lesson"}""", r.bodies.single())
            assertEquals("J2", (started as StartedStep.Lesson).job.id)
        }

    @Test
    fun `start on a chat step carries the returned session`() =
        runBlocking {
            val r =
                api(
                    """{"via":"chat","session":{"id":"S1","topic_id":"T1","created_at":"2026-12-01T10:00:00Z","mode":"surprise","opened_from":"next_step","status":"active"}}""",
                    HttpStatusCode.Created,
                )
            val started = (r.api.start("T1", NextStepKind.Recheck, null, StepVia.Chat) as ApiResult.Success).value
            val session = (started as StartedStep.Chat).session
            assertEquals("S1", session.id)
            assertEquals(com.teachme.core.model.TutorSessionMode.Surprise, session.mode)
            assertEquals("""{"kind":"recheck","via":"chat"}""", r.bodies.single())
        }

    @Test
    fun `the codes of the guided flow are told apart, an unknown 409 stays a conflict`() =
        runBlocking {
            val expected =
                mapOf(
                    "not_next_step" to NextStepRefusal.NotNextStep,
                    "session_active" to NextStepRefusal.SessionActive,
                    "skills_not_confirmed" to NextStepRefusal.SkillsNotConfirmed,
                    "attempt_pending" to NextStepRefusal.AttemptPending,
                    "assessment_locked" to NextStepRefusal.AssessmentLocked,
                    "no_active_skills" to NextStepRefusal.NoActiveSkills,
                )
            for ((code, failure) in expected) {
                val r = api(error(code), HttpStatusCode.Conflict)
                assertEquals(
                    failure,
                    NextStepRefusal.of(
                        (r.api.start("T1", NextStepKind.Lesson, "b", StepVia.Lesson) as ApiResult.Failure).failure,
                    ),
                )
            }
            val conflict = api(error("conflict"), HttpStatusCode.Conflict)
            assertEquals(ApiFailure.Conflict, (conflict.api.getNextStep("T1") as ApiResult.Failure).failure)
            val none = api(error("no_active_skills"), HttpStatusCode.Conflict)
            assertEquals(
                NextStepRefusal.NoActiveSkills,
                NextStepRefusal.of((none.api.getNextStep("T1") as ApiResult.Failure).failure),
            )
        }

    @Test
    fun `the temporary 501 is its own failure`() =
        runBlocking {
            val r = api(error("not_implemented"), HttpStatusCode.NotImplemented)
            assertEquals(
                NextStepRefusal.NotImplemented,
                NextStepRefusal.of(
                    (r.api.start("T1", NextStepKind.Diagnostic, "b", StepVia.Chat) as ApiResult.Failure).failure,
                ),
            )
        }

    @Test
    fun `the same 409 code on another endpoint stays a plain conflict`() =
        runBlocking {
            val engine = MockEngine { respond(error("not_next_step"), HttpStatusCode.Conflict, json) }
            val lessons = KtorLessonsApi(createBackendHttpClient(engine, FakeSettings(), AppVersion("0.1.0")))
            assertEquals(ApiFailure.Conflict, (lessons.startGeneration("T1") as ApiResult.Failure).failure)
        }
}
