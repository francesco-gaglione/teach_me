package com.teachme.feature.lesson.call

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

private const val SPEECH = 8_000 // about -12 dBFS
private const val NOISE = 100 // about -50 dBFS
private const val BYTES_PER_MS = 32

/** A square wave of the given amplitude: its RMS is the amplitude. */
private fun audio(
    ms: Int,
    amplitude: Int,
): ByteArray =
    ByteArray(ms * BYTES_PER_MS).also { pcm ->
        for (i in 0 until pcm.size / 2) {
            val v = if (i % 2 == 0) amplitude else -amplitude
            pcm[2 * i] = v.toByte()
            pcm[2 * i + 1] = (v shr 8).toByte()
        }
    }

@OptIn(ExperimentalCoroutinesApi::class)
class SilenceEndOfUtteranceDetectorTest {
    private val detector = SilenceEndOfUtteranceDetector()

    private fun TestScope.collectEvents(): List<UtteranceEvent> {
        val events = mutableListOf<UtteranceEvent>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { detector.events.toList(events) }
        return events
    }

    private fun speak(
        ms: Int,
        amplitude: Int = SPEECH,
    ) = detector.onAudio(audio(ms, amplitude))

    private fun silence(ms: Int) = speak(ms, NOISE)

    private fun List<UtteranceEvent>.utterances() = filterIsInstance<UtteranceEvent.UtteranceEnded>()

    private fun List<UtteranceEvent>.utterance() = utterances().single()

    @Test
    fun speechThenSilenceIsOneUtterance() =
        runTest {
            val events = collectEvents()
            silence(1_000)
            speak(600)
            assertEquals(listOf(UtteranceEvent.SpeechStarted), events)
            silence(END_SILENCE_MS - 20)
            assertTrue(events.utterances().isEmpty())
            silence(20)
            val pcm = events.utterance().pcm
            assertEquals((PRE_ROLL_MS + 600 + END_SILENCE_MS) * BYTES_PER_MS, pcm.size)
        }

    @Test
    fun pauseShorterThanTheEndSilenceDoesNotSplit() =
        runTest {
            val events = collectEvents()
            speak(400)
            silence(END_SILENCE_MS - 100)
            speak(400)
            silence(END_SILENCE_MS)
            assertEquals(1, events.utterances().size)
        }

    @Test
    fun chunkSizeDoesNotMatter() =
        runTest {
            val events = collectEvents()
            val pcm = audio(600, SPEECH) + audio(END_SILENCE_MS, NOISE)
            pcm.asList().chunked(333).forEach {
                val buffer = it.toByteArray().copyOf(400)
                detector.onAudio(buffer, it.size)
            }
            assertEquals(pcm.size, events.utterance().pcm.size)
        }

    @Test
    fun shortNoisesAreNotUtterances() =
        runTest {
            val events = collectEvents()
            repeat(5) {
                speak(MIN_SPEECH_MS - 20)
                silence(END_SILENCE_MS)
            }
            assertTrue(events.isEmpty())
        }

    @Test
    fun quietAudioIsNotSpeech() =
        runTest {
            val events = collectEvents()
            silence(5_000)
            assertTrue(events.isEmpty())
            assertTrue(detector.learnerLevel.value < LEARNER_SPEAKING_THRESHOLD)
        }

    @Test
    fun endlessNoiseIsCutAtTheMaximumLength() =
        runTest {
            val events = collectEvents()
            speak(MAX_UTTERANCE_MS)
            assertEquals(MAX_UTTERANCE_MS * BYTES_PER_MS, events.utterance().pcm.size)
        }

    @Test
    fun learnerLevelCrossesTheSpeakingThresholdWithSpeech() {
        speak(100)
        assertTrue(detector.learnerLevel.value >= LEARNER_SPEAKING_THRESHOLD)
        silence(1_000)
        assertTrue(detector.learnerLevel.value < LEARNER_SPEAKING_THRESHOLD)
    }

    @Test
    fun nothingIsDetectedWhileMuted() =
        runTest {
            val events = collectEvents()
            detector.setMicMuted(true)
            speak(1_000)
            silence(END_SILENCE_MS)
            assertTrue(events.isEmpty())
            assertEquals(0f, detector.learnerLevel.value)

            detector.setMicMuted(false)
            speak(600)
            silence(END_SILENCE_MS)
            assertEquals(1, events.utterances().size)
        }

    @Test
    fun mutingDropsTheUtteranceInProgress() =
        runTest {
            val events = collectEvents()
            speak(600)
            detector.setMicMuted(true)
            detector.setMicMuted(false)
            silence(END_SILENCE_MS)
            assertTrue(events.utterances().isEmpty())
        }

    @Test
    fun aWordRightAfterANoiseKeepsItsPreRoll() =
        runTest {
            val events = collectEvents()
            speak(MIN_SPEECH_MS - 20)
            silence(ONSET_MAX_GAP_MS + 20)
            speak(600)
            silence(END_SILENCE_MS)
            assertEquals((PRE_ROLL_MS + 600 + END_SILENCE_MS) * BYTES_PER_MS, events.utterance().pcm.size)
        }

    @Test
    fun shortDipDuringOnsetIsStillConfirmed() =
        runTest {
            val events = collectEvents()
            speak(100)
            silence(100)
            speak(100)
            assertEquals(listOf(UtteranceEvent.SpeechStarted), events)
        }

    @Test
    fun aNewUtteranceWorksAfterTheMaximumLengthCut() =
        runTest {
            val events = collectEvents()
            speak(MAX_UTTERANCE_MS)
            silence(END_SILENCE_MS)
            speak(600)
            silence(END_SILENCE_MS)
            assertEquals(2, events.utterances().size)
            val second = events.utterances().last()
            assertEquals((PRE_ROLL_MS + 600 + END_SILENCE_MS) * BYTES_PER_MS, second.pcm.size)
        }

    @Test
    fun mutingAfterSpeechStartedDiscardsIt() =
        runTest {
            val events = collectEvents()
            speak(600)
            detector.setMicMuted(true)
            detector.setMicMuted(true)
            assertEquals(listOf(UtteranceEvent.SpeechStarted, UtteranceEvent.UtteranceDiscarded), events)
        }

    @Test
    fun teacherPlaybackAfterSpeechStartedDiscardsIt() =
        runTest {
            val events = collectEvents()
            speak(600)
            detector.onTeacherPlaybackStarted()
            detector.onTeacherPlaybackFinished()
            silence(END_SILENCE_MS)
            assertEquals(
                listOf(
                    UtteranceEvent.SpeechStarted,
                    UtteranceEvent.UtteranceDiscarded,
                    UtteranceEvent.PlaybackFinished,
                ),
                events,
            )

            speak(600)
            silence(END_SILENCE_MS)
            // Only the quiet heard after playback is pre-roll: nothing from before it carries over.
            val pcm = events.utterance().pcm
            assertEquals((PRE_ROLL_MS + 600 + END_SILENCE_MS) * BYTES_PER_MS, pcm.size)
            assertArrayEquals(audio(PRE_ROLL_MS, NOISE), pcm.copyOf(PRE_ROLL_MS * BYTES_PER_MS))
        }

    @Test
    fun speechDuringTeacherPlaybackDoesNotStartAnUtterance() =
        runTest {
            val events = collectEvents()
            detector.onTeacherPlaybackStarted()
            speak(1_000)
            silence(END_SILENCE_MS)
            assertTrue(events.isEmpty())
            assertEquals(0f, detector.learnerLevel.value)
        }

    @Test
    fun playbackFinishedIsSignalledOnceAndListeningResumes() =
        runTest {
            val events = collectEvents()
            detector.onTeacherPlaybackFinished()
            assertTrue(events.isEmpty())

            detector.onTeacherPlaybackStarted()
            speak(500)
            detector.onTeacherPlaybackFinished()
            detector.onTeacherPlaybackFinished()
            assertEquals(listOf(UtteranceEvent.PlaybackFinished), events)

            speak(600)
            silence(END_SILENCE_MS)
            // Nothing heard during playback is part of the utterance.
            assertEquals((600 + END_SILENCE_MS) * BYTES_PER_MS, events.utterance().pcm.size)
        }

    @Test
    fun signalsAreKeptUntilCollected() =
        runTest {
            detector.onTeacherPlaybackStarted()
            detector.onTeacherPlaybackFinished()
            val events = collectEvents()
            assertEquals(listOf(UtteranceEvent.PlaybackFinished), events)
        }
}
