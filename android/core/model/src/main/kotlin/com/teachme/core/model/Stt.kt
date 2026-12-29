@file:Suppress("ktlint:standard:property-naming") // names fixed by dictation.md section 12

package com.teachme.core.model

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlin.time.Duration.Companion.seconds

/** Limits and timings of dictation (docs/design/components/dictation.md section 12). */
const val DictationMaxSeconds = 120
const val DictationWarnFromSeconds = 105
const val DictationMinSeconds = 1
val DictationSlowAfter = 8.seconds

/** Upper bound of one transcription upload: the client request timeout and the controller use it (backend allows 180 s). */
val DictationTimeout = 150.seconds
val DictationSilenceHint = 6.seconds
val InsertedHighlight = 2.seconds

/** The engine id every server without the `engines` field implies (stt.md section 2.1, v1 servers). */
const val LocalEngineId = "local"

/** The id of the ElevenLabs cloud engine (stt.md section 2.1); the app names it, any other external id is shown as is. */
const val ElevenLabsEngineId = "elevenlabs"

/** One entry of `engines` (stt.md section 2.1). [external] is true when the audio leaves the home server. */
data class SttEngine(
    val id: String,
    val external: Boolean,
)

/**
 * `GET /stt` (stt.md section 2). [available] false means the feature is off: the app hides every microphone.
 * [engines] are the configured engines; a server that predates engines is read as the single non-external `local`
 * (the defaults). [defaultEngine] is the id the server uses when a request names none; null when none is configured.
 */
data class SttCapability(
    val available: Boolean,
    val maxSeconds: Int = DictationMaxSeconds,
    val engines: List<SttEngine> = if (available) listOf(SttEngine(LocalEngineId, external = false)) else emptyList(),
    val defaultEngine: String? = if (available) engines.firstOrNull()?.id else null,
) {
    /** True when the audio can be transcribed on the home server (a failed external engine falls back to it). */
    val hasLocalFallback: Boolean get() = engines.any { it.id == LocalEngineId }

    /** [choice] when it is still one of [engines], else null (a stale or absent choice counts as no choice, stt.md section 5). */
    fun validChoice(choice: String?): String? = choice?.takeIf { id -> engines.any { it.id == id } }

    /** The engine that will transcribe: the valid [choice], else [defaultEngine]; null when neither is in [engines]. */
    fun effectiveEngine(choice: String?): SttEngine? {
        val id = validChoice(choice) ?: defaultEngine
        return engines.firstOrNull { it.id == id }
    }
}

/**
 * `POST /stt/transcriptions` answer. [text] is empty when no speech was found; [language] may be null. [engine] is the
 * engine that really produced the text (it is `local` after a fallback); null for servers that do not say.
 */
data class SttTranscript(
    val text: String,
    val language: String?,
    val engine: String? = null,
)

/** Speech to text on the home server (docs/contracts/stt.md). */
interface SttRepository {
    /** Last known capability; null until the first answer. A failed refresh leaves it as it was. */
    val capability: StateFlow<SttCapability?>

    /** Asks `GET /stt` and keeps the answer in [capability]. On failure the last known value stays. */
    suspend fun refreshCapability(): ApiResult<SttCapability>

    /**
     * Uploads one WAV recording. [language] is an ISO 639-1 code, or null for automatic detection. [engine] is sent
     * as `engine` only when not null: the caller passes the user's explicit, still valid choice (stt.md section 5).
     */
    suspend fun transcribe(
        wav: ByteArray,
        language: String?,
        engine: String?,
    ): ApiResult<SttTranscript>
}

/**
 * The `stt.md` section 3.2 error codes. The backend answers them with the usual envelope; they reach the app as
 * [ApiFailure.Unexpected] carrying the [ApiError], and [ApiFailure.sttError] names them.
 */
enum class SttError(
    val code: String,
) {
    /** 503: feature off, or the engine is unreachable or failed. */
    Unavailable("stt_unavailable"),

    /** 413: the recording is above 5 MiB. */
    PayloadTooLarge("payload_too_large"),

    /** 400: the body is empty or not a WAV file. */
    InvalidAudio("invalid_audio"),

    /** 400: the language is not two lowercase letters. */
    InvalidLanguage("invalid_language"),

    /** 400: the `engine` is unknown or no longer configured (the stored choice is stale). */
    InvalidEngine("invalid_engine"),
}

/** The speech-to-text error this failure carries, or null for any other failure. */
val ApiFailure.sttError: SttError?
    get() {
        val code = (this as? ApiFailure.Unexpected)?.error?.code ?: return null
        return SttError.entries.firstOrNull { it.code == code }
    }

/** The languages a user can fix in Settings (dictation.md section 11); [code] is sent as `language`. */
enum class DictationLanguage(
    val code: String?,
) {
    Automatic(null),
    Italian("it"),
    English("en"),
    Spanish("es"),
    French("fr"),
    German("de"),
    Portuguese("pt"),
    ;

    companion object {
        /** A missing or unknown stored code is [Automatic]. */
        fun fromCode(code: String?): DictationLanguage = entries.firstOrNull { it.code == code } ?: Automatic
    }
}

/** Dictation settings that belong to the device, not to the account (stt.md section 5). */
interface DictationPreferences {
    /** Dictation on or off; on until the user turns it off. */
    val enabled: Flow<Boolean>

    val language: Flow<DictationLanguage>

    /** The engine id the user chose on this device; null when there is no choice (the server default applies). */
    val engine: Flow<String?>

    /** True once the in-context explanation before the first system permission dialog has been accepted. */
    val introSeen: Flow<Boolean>

    suspend fun setEnabled(enabled: Boolean)

    suspend fun setLanguage(language: DictationLanguage)

    /** Stores the chosen engine [id]; null removes the choice. */
    suspend fun setEngine(id: String?)

    suspend fun setIntroSeen()

    /** True once the system microphone dialog was shown at least once (before that "Blocked" cannot be true). */
    val permissionRequested: Flow<Boolean>

    suspend fun setPermissionRequested()

    /**
     * True once the first-call explanation (lesson-call.md section 10.1) has been accepted. Separate from [introSeen]:
     * the use of the microphone is different (a conversation, not a dictation).
     */
    val callIntroSeen: Flow<Boolean>

    suspend fun setCallIntroSeen()
}

/** A finished recording: [wav] is a complete 16 kHz mono PCM16 WAV file. */
class RecordedAudio(
    val wav: ByteArray,
    val durationMs: Long,
)

/** Why a recording ended before the user stopped it. */
enum class RecorderInterruption { LimitReached, FocusLost, Failed }

/** The recorder could not start: the microphone is in use by another app, or not available. */
class RecorderStartException(
    message: String,
    cause: Throwable? = null,
) : Exception(message, cause)

/**
 * Records the microphone in memory (16 kHz mono PCM16). One recording at a time; used from the main thread, but
 * [onInterrupted] may be called from any thread. Behind an interface so the controller can be tested with a fake.
 */
interface AudioRecorder {
    /** Input level 0..1 for the meter, smoothed; 0 when not recording. */
    val level: StateFlow<Float>

    /**
     * Starts capturing. Stops by itself after [maxDurationMs] (calling [onInterrupted] with [RecorderInterruption.LimitReached]);
     * the captured audio stays available to [stop].
     */
    @Throws(RecorderStartException::class)
    fun start(
        maxDurationMs: Long,
        onInterrupted: (RecorderInterruption) -> Unit,
    )

    /** Ends the recording and returns it as a WAV; null when nothing was being recorded. */
    fun stop(): RecordedAudio?

    /** Ends the recording and drops the audio. */
    fun cancel()
}

/** Stops the read-aloud playback (audio.md section 6): starting a recording must silence the app first. */
fun interface ReadAloudStopper {
    fun stopReadAloud()
}

/**
 * Meeting point between dictation (calls [stopReadAloud]), the lesson audio (collects [stopRequests]) and the voice
 * call, which holds the audio while it runs ([callActive]): nothing is read aloud and dictation is disabled.
 */
class ReadAloudCoordinator : ReadAloudStopper {
    private val requests = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    private val holders = mutableSetOf<Any>()
    private val call = MutableStateFlow(false)

    /** True while at least one call holds the audio. */
    val callActive: StateFlow<Boolean> = call.asStateFlow()

    /** A call of [owner] starts: stops the read-aloud at once. Safe to repeat. */
    @Synchronized
    fun holdForCall(owner: Any) {
        if (!holders.add(owner)) return
        call.value = true
        stopReadAloud()
    }

    /** The call of [owner] is over. No-op when it holds nothing. */
    @Synchronized
    fun releaseFromCall(owner: Any) {
        holders.remove(owner)
        call.value = holders.isNotEmpty()
    }

    /** Emits once per request; the lesson screens that play clips stop them. */
    val stopRequests: SharedFlow<Unit> = requests

    override fun stopReadAloud() {
        requests.tryEmit(Unit)
    }
}

/** 16 kHz mono PCM16 WAV container (the format the app sends, stt.md section 3.1). */
object WavEncoder {
    const val SAMPLE_RATE = 16_000
    const val HEADER_BYTES = 44
    private const val BYTES_PER_SAMPLE = 2
    const val BYTES_PER_SECOND = SAMPLE_RATE * BYTES_PER_SAMPLE

    /** Writes the 44-byte header for [dataBytes] of PCM data at the start of [into]. */
    fun writeHeader(
        into: ByteArray,
        dataBytes: Int,
    ) {
        fun int(
            at: Int,
            v: Int,
        ) {
            for (i in 0 until 4) into[at + i] = (v shr (8 * i)).toByte()
        }

        fun short(
            at: Int,
            v: Int,
        ) {
            into[at] = v.toByte()
            into[at + 1] = (v shr 8).toByte()
        }

        fun tag(
            at: Int,
            s: String,
        ) {
            for (i in s.indices) into[at + i] = s[i].code.toByte()
        }
        tag(0, "RIFF")
        int(4, 36 + dataBytes)
        tag(8, "WAVE")
        tag(12, "fmt ")
        int(16, 16)
        short(20, 1) // PCM
        short(22, 1) // mono
        int(24, SAMPLE_RATE)
        int(28, BYTES_PER_SECOND)
        short(32, BYTES_PER_SAMPLE)
        short(34, 16)
        tag(36, "data")
        int(40, dataBytes)
    }

    /** A WAV file made of [pcm] (little-endian 16-bit samples). */
    fun wrap(pcm: ByteArray): ByteArray {
        val out = ByteArray(HEADER_BYTES + pcm.size)
        writeHeader(out, pcm.size)
        pcm.copyInto(out, HEADER_BYTES)
        return out
    }
}
