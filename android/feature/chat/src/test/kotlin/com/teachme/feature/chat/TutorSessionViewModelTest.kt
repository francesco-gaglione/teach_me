package com.teachme.feature.chat

import androidx.lifecycle.SavedStateHandle
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AppClock
import com.teachme.core.model.AssessmentKind
import com.teachme.core.model.ChatEvent
import com.teachme.core.model.ChatMessageStatus
import com.teachme.core.model.ChatRole
import com.teachme.core.model.ChatStreamSignal
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LlmKeyVariant
import com.teachme.core.model.NoLlmKeyMonitor
import com.teachme.core.model.OpenedTutorSession
import com.teachme.core.model.SessionOpenedFrom
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionStatus
import com.teachme.core.model.UnreachableReason
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class TutorSessionViewModelTest {
    private val repo = FakeChatRepository()
    private val sessions = FakeTutorSessionRepository()
    private val jobs = FakeJobsRepository()

    @Before
    fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun vm(handle: SavedStateHandle = SavedStateHandle()) =
        ChatViewModel("t1", repo, sessions, jobs, NoLlmKeyMonitor, handle, AppClock { 0L })

    private val diag = session()
    private val prepFinal =
        session("s2", TutorSessionMode.Assessment, TutorSessionStatus.Preparing, AssessmentKind.Final)

    private fun opens(
        s: com.teachme.core.model.TutorSession,
        created: Boolean = true,
    ) {
        sessions.open = { ApiResult.Success(OpenedTutorSession(s, created)) }
        sessions.current = { ApiResult.Success(s) }
    }

    /** Drains the effects already sent. */
    private suspend fun ChatViewModel.drain(): List<ChatEffect> {
        val out = mutableListOf<ChatEffect>()
        while (true) out += withTimeoutOrNull(1) { effects.first() } ?: break
        return out
    }

    private suspend fun TestScope.entered(
        s: com.teachme.core.model.TutorSession,
        handle: SavedStateHandle = SavedStateHandle(),
    ): ChatViewModel {
        opens(s)
        val vm = vm(handle)
        vm.enter()
        advanceUntilIdle()
        return vm
    }

    @Test
    fun `opens once per entry even when entered again`() =
        runTest {
            val vm = entered(diag)
            vm.enter()
            vm.enter(SessionOpenedFrom.AskAgent)
            advanceUntilIdle()
            assertEquals(listOf(SessionOpenedFrom.Topic), sessions.opened)
            assertEquals(
                "s1",
                vm.state.value.session
                    ?.id,
            )
        }

    @Test
    fun `opened from comes from the argument and next_step falls back to topic`() =
        runTest {
            opens(diag)
            vm().apply { enter(SessionOpenedFrom.TalkToTutor) }
            advanceUntilIdle()
            vm().enter(SessionOpenedFrom.AskAgent)
            advanceUntilIdle()
            vm().enter(SessionOpenedFrom.NextStep)
            advanceUntilIdle()
            assertEquals(
                listOf(SessionOpenedFrom.TalkToTutor, SessionOpenedFrom.AskAgent, SessionOpenedFrom.Topic),
                sessions.opened,
            )
        }

    @Test
    fun `restore after process death reads current instead of opening again`() =
        runTest {
            val handle = SavedStateHandle()
            entered(diag, handle)
            sessions.current = { ApiResult.Success(diag) }
            val restored = vm(handle)
            restored.enter()
            advanceUntilIdle()
            assertEquals(1, sessions.opened.size)
            assertEquals(1, sessions.currentCalls)
            assertEquals(
                "s1",
                restored.state.value.session
                    ?.id,
            )
        }

    @Test
    fun `a session passed in is used with no POST`() =
        runTest {
            val vm = vm()
            vm.enter(session = diag)
            advanceUntilIdle()
            assertTrue(sessions.opened.isEmpty())
            assertEquals(0, sessions.currentCalls)
            assertEquals(
                "s1",
                vm.state.value.session
                    ?.id,
            )
            assertEquals(
                ExamKind.Diagnosis,
                vm.state.value.exam
                    ?.kind,
            )
        }

    @Test
    fun `open failure falls back to current and 404 leaves no session`() =
        runTest {
            sessions.current = { ApiResult.Success(prepFinal) }
            val vm = vm()
            vm.enter()
            advanceUntilIdle()
            assertEquals(1, sessions.opened.size)
            assertEquals(
                "s2",
                vm.state.value.session
                    ?.id,
            )
            sessions.current = { ApiResult.Success(null) }
            val other = vm()
            other.enter()
            advanceUntilIdle()
            assertNull(other.state.value.session)
            assertNull(other.state.value.exam)
        }

    @Test
    fun `resync and foreground refresh the session from current and 404 clears it`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            val vm = entered(diag)
            vm.onStart()
            advanceUntilIdle()
            repo.push(ChatStreamSignal.Opened)
            advanceUntilIdle()
            val before = sessions.currentCalls
            sessions.current = { ApiResult.Success(null) }
            repo.push(ChatStreamSignal.Event(1, ChatEvent.ResyncRequired))
            advanceUntilIdle()
            assertTrue(sessions.currentCalls > before)
            assertNull(vm.state.value.session)
            assertEquals(ChatEffect.ExamEnded(ExamKind.Diagnosis, ExamEndReason.Closed), vm.drain().single())
            vm.onStop()
        }

    @Test
    fun `exam view follows mode kind status and first turn hint`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            val vm = entered(diag)
            vm.onStart()
            advanceUntilIdle()
            val active = vm.state.value.exam!!
            assertEquals(ExamStatus.Active, active.status)
            assertTrue(active.showFirstTurnHint)
            assertFalse(active.composerDisabled)
            val answered = msg("u1", ChatRole.User, second = 1).copy(sessionId = "s1")
            repo.list = { ApiResult.Success(page(listOf(answered))) }
            vm.retryLoad()
            advanceUntilIdle()
            assertFalse(
                vm.state.value.exam!!
                    .showFirstTurnHint,
            )
            vm.onStop()
        }

    @Test
    fun `preparing exam disables composer and finds its job and failure and retry`() =
        runTest {
            jobs.list = { ApiResult.Success(listOf(prepJob(JobStatus.Failed, errorCode = "llm_key_missing"))) }
            val vm = entered(prepFinal)
            val exam = vm.state.value.exam!!
            assertEquals(ExamKind.FinalCheck, exam.kind)
            assertEquals(ExamStatus.PreparingFailed, exam.status)
            assertTrue(exam.composerDisabled)
            assertFalse(exam.showFirstTurnHint)
            assertEquals(LlmKeyVariant.Missing, exam.keyVariant)
            jobs.retry = { ApiResult.Success(prepJob(JobStatus.Queued)) }
            vm.retryPreparation()
            vm.retryPreparation()
            advanceUntilIdle()
            assertEquals(listOf("j1"), jobs.retried)
            assertEquals(
                ExamStatus.Preparing,
                vm.state.value.exam!!
                    .status,
            )
            assertFalse(
                vm.state.value.exam!!
                    .retrying,
            )
        }

    @Test
    fun `no job yet counts as running and job_updated drives failure then session_updated activates`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            val vm = entered(prepFinal)
            assertEquals(
                ExamStatus.Preparing,
                vm.state.value.exam!!
                    .status,
            )
            vm.onStart()
            advanceUntilIdle()
            repo.push(ChatStreamSignal.Opened)
            repo.push(ChatStreamSignal.Event(1, ChatEvent.JobUpdated(prepJob(JobStatus.Failed))))
            advanceUntilIdle()
            assertEquals(
                ExamStatus.PreparingFailed,
                vm.state.value.exam!!
                    .status,
            )
            repo.push(
                ChatStreamSignal.Event(2, ChatEvent.SessionUpdated(prepFinal.copy(status = TutorSessionStatus.Active))),
            )
            advanceUntilIdle()
            assertEquals(
                ExamStatus.Active,
                vm.state.value.exam!!
                    .status,
            )
            assertEquals(ChatEffect.ExamReady(ExamKind.FinalCheck), vm.drain().single())
            vm.onStop()
        }

    @Test
    fun `retry conflict refetches and failure toasts`() =
        runTest {
            jobs.list = { ApiResult.Success(listOf(prepJob(JobStatus.Failed))) }
            val vm = entered(prepFinal)
            jobs.retry = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
            vm.retryPreparation()
            advanceUntilIdle()
            assertEquals(listOf<ChatEffect>(ChatEffect.ExamRetryFailedToast), vm.drain())
            jobs.retry = { ApiResult.Failure(ApiFailure.Conflict) }
            sessions.current = { ApiResult.Success(prepFinal.copy(status = TutorSessionStatus.Active)) }
            vm.retryPreparation()
            advanceUntilIdle()
            assertEquals(
                ExamStatus.Active,
                vm.state.value.exam!!
                    .status,
            )
        }

    @Test
    fun `abandon success clears exam and announces once even with the later event`() =
        runTest {
            val vm = entered(diag)
            val gone = diag.copy(status = TutorSessionStatus.Abandoned)
            sessions.abandon = { ApiResult.Success(gone) }
            vm.abandonExam()
            advanceUntilIdle()
            assertNull(vm.state.value.exam)
            assertFalse(vm.state.value.abandoning)
            assertEquals(ChatEffect.ExamEnded(ExamKind.Diagnosis, ExamEndReason.AbandonedByUser), vm.drain().single())
            repo.list = { ApiResult.Success(page(emptyList())) }
            vm.onStart()
            advanceUntilIdle()
            repo.push(ChatStreamSignal.Event(1, ChatEvent.SessionUpdated(gone)))
            advanceUntilIdle()
            assertTrue(vm.drain().isEmpty())
            vm.onStop()
        }

    @Test
    fun `abandon conflict and not found refresh via current and clear`() =
        runTest {
            for (failure in listOf(ApiFailure.Conflict, ApiFailure.NotFound)) {
                val vm = entered(diag)
                sessions.abandon = { ApiResult.Failure(failure) }
                sessions.current = { ApiResult.Success(null) }
                vm.abandonExam()
                advanceUntilIdle()
                assertNull(vm.state.value.session)
                assertFalse(vm.state.value.abandoning)
                assertEquals(listOf<ChatEffect>(ChatEffect.ExamAlreadyEnded), vm.drain())
            }
        }

    @Test
    fun `abandon conflict shows the other session that current returns`() =
        runTest {
            val vm = entered(diag)
            sessions.abandon = { ApiResult.Failure(ApiFailure.Conflict) }
            sessions.current = { ApiResult.Success(prepFinal) }
            vm.abandonExam()
            advanceUntilIdle()
            assertEquals(
                "s2",
                vm.state.value.session
                    ?.id,
            )
        }

    @Test
    fun `abandon network error keeps the state and emits an error`() =
        runTest {
            val vm = entered(diag)
            sessions.abandon = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
            vm.abandonExam()
            advanceUntilIdle()
            assertEquals(
                "s1",
                vm.state.value.session
                    ?.id,
            )
            assertFalse(vm.state.value.abandoning)
            assertEquals(listOf<ChatEffect>(ChatEffect.ExamAbandonFailed), vm.drain())
        }

    @Test
    fun `abandon is not sent twice at once`() =
        runTest {
            val vm = entered(diag)
            sessions.abandon = { ApiResult.Success(diag.copy(status = TutorSessionStatus.Abandoned)) }
            vm.abandonExam()
            assertTrue(
                vm.state.value.exam!!
                    .abandoning,
            )
            vm.abandonExam()
            advanceUntilIdle()
            assertEquals(listOf("s1"), sessions.abandoned)
        }

    @Test
    fun `session_updated finished clears with one announcement and a closed old session does not clear the new`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            val vm = entered(diag)
            vm.onStart()
            advanceUntilIdle()
            repo.push(ChatStreamSignal.Opened)
            repo.push(
                ChatStreamSignal.Event(
                    1,
                    ChatEvent.SessionUpdated(session("old", status = TutorSessionStatus.Finished)),
                ),
            )
            advanceUntilIdle()
            assertEquals(
                "s1",
                vm.state.value.session
                    ?.id,
            )
            val finished = diag.copy(status = TutorSessionStatus.Finished)
            repo.push(ChatStreamSignal.Event(2, ChatEvent.SessionUpdated(finished)))
            repo.push(ChatStreamSignal.Event(3, ChatEvent.SessionUpdated(finished)))
            advanceUntilIdle()
            assertNull(vm.state.value.exam)
            assertEquals(ChatEffect.ExamEnded(ExamKind.Diagnosis, ExamEndReason.Finished), vm.drain().single())
            vm.onStop()
        }

    @Test
    fun `a recheck session opens with a Tutor message and no user message before it`() =
        runTest {
            val opening =
                msg("a1", status = ChatMessageStatus.Streaming, text = null, second = 1)
                    .copy(sessionId = "x")
            repo.list = { ApiResult.Success(page(listOf(opening))) }
            val vm = entered(session("x", TutorSessionMode.Surprise))
            vm.onStart()
            advanceUntilIdle()
            // No exam hint or slot, the streaming opening message holds the composer like any reply (chat.md 14.3).
            assertNull(vm.state.value.exam)
            assertTrue(vm.state.value.turnInProgress)
            assertFalse(vm.state.value.canSend)
            // The opening fails: it is the last message, so it is retryable, and the retry keeps its id.
            repo.push(ChatStreamSignal.Opened)
            repo.push(
                ChatStreamSignal.Event(
                    1,
                    ChatEvent.MessageFailed(
                        opening.copy(status = ChatMessageStatus.Failed, updatedAt = Instant.ofEpochSecond(5)),
                    ),
                ),
            )
            advanceUntilIdle()
            assertEquals("a1", vm.state.value.retryableMessageId)
            assertTrue(
                vm.state.value.canSend
                    .not() ||
                    vm.state.value.messages
                        .none { it.role == ChatRole.User },
            )
            repo.retry = { ApiResult.Success(opening.copy(updatedAt = Instant.ofEpochSecond(9))) }
            vm.retry("a1")
            advanceUntilIdle()
            assertEquals(
                listOf("a1"),
                vm.state.value.messages
                    .map { it.id },
            )
            assertTrue(vm.state.value.turnInProgress)
            vm.onStop()
        }

    @Test
    fun `non exam modes never produce exam state or announcements`() =
        runTest {
            for (mode in listOf(TutorSessionMode.Surprise, TutorSessionMode.Free, TutorSessionMode.Interview)) {
                val vm = entered(session("x", mode))
                assertNull(vm.state.value.exam)
                repo.list = { ApiResult.Success(page(emptyList())) }
                vm.onStart()
                advanceUntilIdle()
                repo.push(ChatStreamSignal.Opened)
                repo.push(
                    ChatStreamSignal.Event(
                        1,
                        ChatEvent.SessionUpdated(session("x", mode, TutorSessionStatus.Finished)),
                    ),
                )
                advanceUntilIdle()
                assertNull(vm.state.value.session)
                assertTrue(vm.drain().isEmpty())
                vm.onStop()
            }
        }

    @Test
    fun `a session handed over after an earlier entry is applied with no second POST`() =
        runTest {
            val free = session("s0", TutorSessionMode.Free)
            val vm = entered(free)
            assertNull(vm.state.value.exam)
            val opened = sessions.opened.size
            vm.enter(session = diag)
            advanceUntilIdle()
            assertEquals(opened, sessions.opened.size)
            assertEquals(
                "s1",
                vm.state.value.exam
                    ?.sessionId,
            )
        }

    @Test
    fun `a read that started before a newer state is dropped`() =
        runTest {
            val vm = entered(diag)
            val gate = CompletableDeferred<Unit>()
            sessions.currentGate = gate
            vm.resumeSession()
            runCurrent()
            sessions.abandon = { ApiResult.Success(diag.copy(status = TutorSessionStatus.Abandoned)) }
            vm.abandonExam()
            runCurrent()
            assertNull(vm.state.value.session)
            gate.complete(Unit)
            advanceUntilIdle()
            assertNull(vm.state.value.session)
            assertEquals(1, vm.drain().size)
        }

    @Test
    fun `resume supersedes a read in flight`() =
        runTest {
            val vm = entered(diag)
            val gate = CompletableDeferred<Unit>()
            sessions.currentGate = gate
            vm.resumeSession()
            runCurrent()
            sessions.currentGate = null
            sessions.current = { ApiResult.Success(prepFinal) }
            vm.resumeSession()
            advanceUntilIdle()
            assertEquals(
                "s2",
                vm.state.value.session
                    ?.id,
            )
            gate.complete(Unit)
            advanceUntilIdle()
            assertEquals(
                "s2",
                vm.state.value.session
                    ?.id,
            )
        }

    @Test
    fun `a failed open is tried again by the next entry and by onStart`() =
        runTest {
            sessions.current = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
            val vm = vm()
            vm.enter()
            advanceUntilIdle()
            assertEquals(1, sessions.opened.size)
            opens(diag)
            vm.enter()
            advanceUntilIdle()
            assertEquals(2, sessions.opened.size)
            assertEquals(
                "s1",
                vm.state.value.session
                    ?.id,
            )

            sessions.opened.clear()
            sessions.open = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
            sessions.current = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
            repo.list = { ApiResult.Success(page(emptyList())) }
            val other = vm()
            other.enter()
            advanceUntilIdle()
            opens(diag)
            other.onStart()
            advanceUntilIdle()
            assertEquals(2, sessions.opened.size)
            assertEquals(
                "s1",
                other.state.value.session
                    ?.id,
            )
            other.onStop()
        }

    @Test
    fun `a closed refresh then a finished event announce only once`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            val vm = entered(diag)
            sessions.current = { ApiResult.Success(null) }
            vm.resumeSession()
            advanceUntilIdle()
            vm.onStart()
            advanceUntilIdle()
            repo.push(ChatStreamSignal.Opened)
            repo.push(
                ChatStreamSignal.Event(1, ChatEvent.SessionUpdated(diag.copy(status = TutorSessionStatus.Finished))),
            )
            advanceUntilIdle()
            assertEquals(ChatEffect.ExamEnded(ExamKind.Diagnosis, ExamEndReason.Closed), vm.drain().single())
            vm.onStop()
        }

    @Test
    fun `abandon conflict with a failed current read keeps the session`() =
        runTest {
            val vm = entered(diag)
            sessions.abandon = { ApiResult.Failure(ApiFailure.Conflict) }
            sessions.current = { ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout)) }
            vm.abandonExam()
            advanceUntilIdle()
            assertEquals(
                "s1",
                vm.state.value.session
                    ?.id,
            )
            assertFalse(vm.state.value.abandoning)
            assertEquals(listOf<ChatEffect>(ChatEffect.ExamAbandonFailed), vm.drain())
        }

    @Test
    fun `resuming a known session reads current when the chat was entered, and opens it otherwise`() =
        runTest {
            val vm = entered(diag)
            val reads = sessions.currentCalls
            vm.resumeSession()
            advanceUntilIdle()
            assertTrue(sessions.currentCalls > reads)
            assertEquals(1, sessions.opened.size)

            opens(diag)
            val fresh = vm()
            fresh.resumeSession()
            advanceUntilIdle()
            assertEquals(listOf(SessionOpenedFrom.Topic, SessionOpenedFrom.Topic), sessions.opened)
        }

    private val activeFinal =
        session("s2", TutorSessionMode.Assessment, TutorSessionStatus.Active, AssessmentKind.Final)

    @Test
    fun `a late job list without the session job id never replaces the job from job_updated`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            // The list is served before the new job exists: it only knows an older, failed job.
            jobs.list = { ApiResult.Success(listOf(prepJob(JobStatus.Failed, id = "old"))) }
            val vm = entered(prepFinal)
            vm.onStart()
            advanceUntilIdle()
            repo.push(ChatStreamSignal.Opened)
            repo.push(ChatStreamSignal.Event(1, ChatEvent.JobUpdated(prepJob(JobStatus.Running, id = "j1"))))
            advanceUntilIdle()
            // A later list read still without the id changes nothing either.
            vm.retryLoad()
            advanceUntilIdle()
            assertEquals(
                "j1",
                vm.state.value.preparationJob
                    ?.id,
            )
            assertEquals(
                ExamStatus.Preparing,
                vm.state.value.exam!!
                    .status,
            )
        }

    @Test
    fun `the preparation job is picked by the session preparation_job_id`() =
        runTest {
            jobs.list = {
                ApiResult.Success(
                    listOf(
                        prepJob(JobStatus.Failed, id = "old"),
                        prepJob(JobStatus.Failed, id = "j7", errorCode = "x"),
                    ),
                )
            }
            val vm =
                entered(
                    session("s3", TutorSessionMode.Assessment, TutorSessionStatus.Preparing, preparationJobId = "j7"),
                )
            assertEquals(
                "j7",
                vm.state.value.preparationJob
                    ?.id,
            )
            jobs.retry = { ApiResult.Success(prepJob(JobStatus.Queued, id = "j7")) }
            vm.retryPreparation()
            advanceUntilIdle()
            assertEquals(listOf("j7"), jobs.retried)
        }

    @Test
    fun `job updates for another id are ignored and a session without a job id shows no job`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            jobs.list = { ApiResult.Success(listOf(prepJob(JobStatus.Failed, id = "old"))) }
            val vm = entered(prepFinal)
            vm.onStart()
            advanceUntilIdle()
            repo.push(ChatStreamSignal.Opened)
            repo.push(ChatStreamSignal.Event(1, ChatEvent.JobUpdated(prepJob(JobStatus.Failed, id = "other"))))
            advanceUntilIdle()
            assertNull(vm.state.value.preparationJob)
            assertEquals(
                ExamStatus.Preparing,
                vm.state.value.exam!!
                    .status,
            )

            val none =
                entered(
                    session("s4", TutorSessionMode.Assessment, TutorSessionStatus.Preparing, preparationJobId = null),
                )
            none.onStart()
            advanceUntilIdle()
            repo.push(ChatStreamSignal.Event(2, ChatEvent.JobUpdated(prepJob(JobStatus.Failed, id = "j1"))))
            advanceUntilIdle()
            assertNull(none.state.value.preparationJob)
            none.retryPreparation()
            advanceUntilIdle()
            assertTrue(jobs.retried.isEmpty())
        }

    @Test
    fun `session_preparing on send refreshes the session and disables the composer`() =
        runTest {
            val vm = entered(activeFinal)
            assertFalse(
                vm.state.value.exam!!
                    .composerDisabled,
            )
            repo.send = { ApiResult.Failure(ApiFailure.SessionPreparing) }
            sessions.current = { ApiResult.Success(prepFinal) }
            val reads = sessions.currentCalls
            vm.send("ciao")
            advanceUntilIdle()
            assertTrue(sessions.currentCalls > reads)
            assertEquals(
                TutorSessionStatus.Preparing,
                vm.state.value.session
                    ?.status,
            )
            assertTrue(
                vm.state.value.exam!!
                    .composerDisabled,
            )
            assertFalse(vm.state.value.sending)
            assertNull(vm.state.value.sendError)
            assertNull(vm.state.value.notice)
        }

    @Test
    fun `session_preparing on retry refreshes the session with no failure toast`() =
        runTest {
            val failed =
                msg("a2", status = com.teachme.core.model.ChatMessageStatus.Failed, text = "p", second = 2, updated = 5)
            repo.list = { ApiResult.Success(page(listOf(failed, msg("u1", ChatRole.User, second = 1)))) }
            val vm = entered(activeFinal)
            vm.onStart()
            advanceUntilIdle()
            repo.retry = { ApiResult.Failure(ApiFailure.SessionPreparing) }
            sessions.current = { ApiResult.Success(prepFinal) }
            vm.retry("a2")
            advanceUntilIdle()
            assertTrue(
                vm.state.value.exam!!
                    .composerDisabled,
            )
            assertEquals(emptyList<ChatEffect>(), vm.drain())
        }

    @Test
    fun `a list with the job queued, read before a job_updated failed, does not overwrite it`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            jobs.list = { ApiResult.Success(listOf(prepJob(JobStatus.Queued))) }
            val gate = CompletableDeferred<Unit>()
            jobs.listGate = gate
            val vm = entered(prepFinal)
            vm.onStart()
            runCurrent()
            repo.push(ChatStreamSignal.Opened)
            repo.push(ChatStreamSignal.Event(1, ChatEvent.JobUpdated(prepJob(JobStatus.Failed))))
            runCurrent()
            gate.complete(Unit)
            advanceUntilIdle()
            assertEquals(
                JobStatus.Failed,
                vm.state.value.preparationJob
                    ?.status,
            )
            assertEquals(
                ExamStatus.PreparingFailed,
                vm.state.value.exam!!
                    .status,
            )
        }

    @Test
    fun `a session that adopts another preparation job loads it while a read for the old one is in flight`() =
        runTest {
            repo.list = { ApiResult.Success(page(emptyList())) }
            jobs.list = {
                ApiResult.Success(
                    listOf(
                        prepJob(JobStatus.Running, id = "j1"),
                        prepJob(JobStatus.Failed, id = "j2", errorCode = "x"),
                    ),
                )
            }
            val gate = CompletableDeferred<Unit>()
            jobs.listGate = gate
            val vm = entered(prepFinal)
            vm.onStart()
            runCurrent()
            repo.push(ChatStreamSignal.Opened)
            val adopted =
                session("s9", TutorSessionMode.Assessment, TutorSessionStatus.Preparing, preparationJobId = "j2")
            repo.push(ChatStreamSignal.Event(1, ChatEvent.SessionUpdated(adopted)))
            runCurrent()
            gate.complete(Unit)
            advanceUntilIdle()
            assertEquals(
                "j2",
                vm.state.value.preparationJob
                    ?.id,
            )
            assertEquals(
                ExamStatus.PreparingFailed,
                vm.state.value.exam!!
                    .status,
            )
        }

    @Test
    fun `a conflict on the preparation retry reads the job again and replaces it`() =
        runTest {
            jobs.list = { ApiResult.Success(listOf(prepJob(JobStatus.Failed))) }
            val vm = entered(prepFinal)
            jobs.retry = { ApiResult.Failure(ApiFailure.Conflict) }
            jobs.list = { ApiResult.Success(listOf(prepJob(JobStatus.Running))) }
            vm.retryPreparation()
            advanceUntilIdle()
            assertEquals(
                JobStatus.Running,
                vm.state.value.preparationJob
                    ?.status,
            )
            assertEquals(
                ExamStatus.Preparing,
                vm.state.value.exam!!
                    .status,
            )
        }
}
