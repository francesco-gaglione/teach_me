package com.teachme.core.network

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.BackendSettings
import com.teachme.core.model.SessionOpenedFrom
import com.teachme.core.model.SettingsRepository
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionStatus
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
import java.time.Instant

class KtorTutorSessionApiTest {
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
        val api: KtorTutorSessionApi,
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
            KtorTutorSessionApi(createBackendHttpClient(engine, FakeSettings(), AppVersion("0.1.0"))),
            seen,
            bodies,
        )
    }

    private fun session(
        mode: String = "free",
        status: String = "active",
    ) = """{"id":"S1","topic_id":"T1","created_at":"2026-12-01T10:00:00Z","finished_at":null,""" +
        """"mode":"$mode","assessment_kind":null,""" +
        """"branch_key":null,"opened_from":"topic","status":"$status","result":null}"""

    private fun error(code: String) = """{"error":{"code":"$code","message":"x"}}"""

    private fun <T> ApiResult<T>.ok(): T = (this as ApiResult.Success).value

    private fun <T> ApiResult<T>.failure(): ApiFailure = (this as ApiResult.Failure).failure

    @Test
    fun `open posts opened_from and reports 201 as created`() =
        runBlocking {
            val r = api(session(), HttpStatusCode.Created)
            val opened = r.api.open("T1", SessionOpenedFrom.TalkToTutor).ok()
            assertEquals(listOf("POST /api/v1/topics/T1/tutor-sessions"), r.seen)
            assertEquals("""{"opened_from":"talk_to_tutor"}""", r.bodies.single())
            assertTrue(opened.created)
            assertEquals(TutorSessionMode.Free, opened.session.mode)
            assertEquals(SessionOpenedFrom.Topic, opened.session.openedFrom)
        }

    @Test
    fun `open reports 200 as resumed`() =
        runBlocking {
            val r = api(session("diagnostic", "preparing"))
            val opened = r.api.open("T1", SessionOpenedFrom.Topic).ok()
            assertFalse(opened.created)
            assertTrue(opened.session.isOpenExam)
        }

    @Test
    fun `open with next_step is a validation failure`() =
        runBlocking {
            val r = api(error("validation_failed"), HttpStatusCode.UnprocessableEntity)
            assertTrue(r.api.open("T1", SessionOpenedFrom.NextStep).failure() is ApiFailure.Validation)
        }

    @Test
    fun `current returns the session`() =
        runBlocking {
            val r = api(session())
            val s: TutorSession? = r.api.current("T1").ok()
            assertEquals(listOf("GET /api/v1/topics/T1/tutor-sessions/current"), r.seen)
            assertEquals("S1", s?.id)
        }

    @Test
    fun `current maps 404 to none and keeps other failures`() =
        runBlocking {
            assertNull(api(error("not_found"), HttpStatusCode.NotFound).api.current("T1").ok())
            val failed = api(error("unavailable"), HttpStatusCode.ServiceUnavailable).api.current("T1")
            assertEquals(ApiFailure.Unavailable, failed.failure())
        }

    @Test
    fun `abandon posts to the session and maps 409 and 404`() =
        runBlocking {
            val ok = api(session(status = "abandoned"))
            assertEquals(
                TutorSessionStatus.Abandoned,
                ok.api
                    .abandon("T1", "S1")
                    .ok()
                    .status,
            )
            assertEquals(listOf("POST /api/v1/topics/T1/tutor-sessions/S1/abandon"), ok.seen)
            assertEquals(
                ApiFailure.Conflict,
                api(error("conflict"), HttpStatusCode.Conflict).api.abandon("T1", "S1").failure(),
            )
            assertEquals(
                ApiFailure.NotFound,
                api(error("not_found"), HttpStatusCode.NotFound).api.abandon("T1", "S1").failure(),
            )
        }

    @Test
    fun `only diagnostic and assessment still open are open exams`() {
        fun open(
            mode: TutorSessionMode,
            status: TutorSessionStatus,
        ) = TutorSession(
            "S",
            "T",
            Instant.EPOCH,
            null,
            mode,
            null,
            null,
            SessionOpenedFrom.Topic,
            status,
            null,
        ).isOpenExam
        assertTrue(open(TutorSessionMode.Assessment, TutorSessionStatus.Preparing))
        assertTrue(open(TutorSessionMode.Diagnostic, TutorSessionStatus.Active))
        assertFalse(open(TutorSessionMode.Diagnostic, TutorSessionStatus.Finished))
        assertFalse(open(TutorSessionMode.Assessment, TutorSessionStatus.Abandoned))
        assertFalse(open(TutorSessionMode.Surprise, TutorSessionStatus.Active))
        assertFalse(open(TutorSessionMode.Interview, TutorSessionStatus.Active))
        assertFalse(open(TutorSessionMode.Free, TutorSessionStatus.Preparing))
        assertFalse(open(TutorSessionMode.Unknown, TutorSessionStatus.Active))
    }
}
