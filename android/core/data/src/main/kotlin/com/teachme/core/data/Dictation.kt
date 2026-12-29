package com.teachme.core.data

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.SystemClock
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AudioRecorder
import com.teachme.core.model.DictationController
import com.teachme.core.model.DictationLanguage
import com.teachme.core.model.DictationPreferences
import com.teachme.core.model.ReadAloudCoordinator
import com.teachme.core.model.ReadAloudStopper
import com.teachme.core.model.RecordedAudio
import com.teachme.core.model.RecorderInterruption
import com.teachme.core.model.RecorderStartException
import com.teachme.core.model.SttCapability
import com.teachme.core.model.SttRepository
import com.teachme.core.model.SttTranscript
import com.teachme.core.model.WavEncoder
import com.teachme.core.network.SttApi
import dagger.Binds
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.math.log10
import kotlin.math.sqrt

/**
 * Adapter over [SttApi] that remembers the last known capability, so the microphone does not flicker and survives a
 * network failure (dictation.md section 12). Held in memory only: it is asked again at login, app start and in Settings.
 */
@Singleton
class DefaultSttRepository
    @Inject
    constructor(
        private val api: SttApi,
    ) : SttRepository {
        private val state = MutableStateFlow<SttCapability?>(null)
        override val capability: StateFlow<SttCapability?> = state.asStateFlow()

        override suspend fun refreshCapability(): ApiResult<SttCapability> =
            api.getCapability().also { if (it is ApiResult.Success) state.value = it.value }

        override suspend fun transcribe(
            wav: ByteArray,
            language: String?,
            engine: String?,
        ): ApiResult<SttTranscript> = api.transcribe(wav, language, engine)
    }

/** Dictation settings in the device `settings` DataStore (not per user, like the reading speed). */
class DataStoreDictationPreferences(
    private val store: DataStore<Preferences>,
) : DictationPreferences {
    override val enabled: Flow<Boolean> = store.data.map { it[KEY_ENABLED] ?: true }.distinctUntilChanged()
    override val language: Flow<DictationLanguage> =
        store.data.map { DictationLanguage.fromCode(it[KEY_LANGUAGE]) }.distinctUntilChanged()
    override val engine: Flow<String?> = store.data.map { it[KEY_ENGINE] }.distinctUntilChanged()
    override val introSeen: Flow<Boolean> = store.data.map { it[KEY_INTRO_SEEN] ?: false }.distinctUntilChanged()

    override val permissionRequested: Flow<Boolean> =
        store.data.map { it[KEY_PERMISSION_REQUESTED] ?: false }.distinctUntilChanged()

    override val callIntroSeen: Flow<Boolean> =
        store.data.map { it[KEY_CALL_INTRO_SEEN_V2] ?: false }.distinctUntilChanged()

    override suspend fun setCallIntroSeen() {
        store.edit { it[KEY_CALL_INTRO_SEEN_V2] = true }
    }

    override suspend fun setEnabled(enabled: Boolean) {
        store.edit { it[KEY_ENABLED] = enabled }
    }

    override suspend fun setLanguage(language: DictationLanguage) {
        store.edit { prefs ->
            val code = language.code
            if (code == null) prefs.remove(KEY_LANGUAGE) else prefs[KEY_LANGUAGE] = code
        }
    }

    override suspend fun setEngine(id: String?) {
        store.edit { prefs -> if (id == null) prefs.remove(KEY_ENGINE) else prefs[KEY_ENGINE] = id }
    }

    override suspend fun setIntroSeen() {
        store.edit { it[KEY_INTRO_SEEN] = true }
    }

    override suspend fun setPermissionRequested() {
        store.edit { it[KEY_PERMISSION_REQUESTED] = true }
    }

    private companion object {
        val KEY_ENABLED = booleanPreferencesKey("dictation_enabled")
        val KEY_LANGUAGE = stringPreferencesKey("dictation_language")
        val KEY_ENGINE = stringPreferencesKey("dictation_engine")
        val KEY_INTRO_SEEN = booleanPreferencesKey("dictation_intro_seen")
        val KEY_PERMISSION_REQUESTED = booleanPreferencesKey("dictation_permission_requested")

        // v2: the dialog now names who receives the data, so whoever accepted the old one sees it once again.
        val KEY_CALL_INTRO_SEEN_V2 = booleanPreferencesKey("call_intro_seen_v2")
    }
}

/**
 * Records with [AudioRecord] (16 kHz mono PCM16) into one array sized for the longest recording, then puts the WAV
 * header in front of it at [stop]. Nothing touches the disk. Holds transient audio focus while recording (music from
 * other apps pauses and comes back); losing the focus interrupts the recording. `RECORD_AUDIO` must be granted before
 * [start].
 */
@Singleton
class AndroidAudioRecorder
    @Inject
    constructor(
        @ApplicationContext private val context: Context,
    ) : AudioRecorder {
        private val levelState = MutableStateFlow(0f)
        override val level: StateFlow<Float> = levelState.asStateFlow()

        private val lock = Any()
        private var session: Session? = null

        private class Session(
            val record: AudioRecord,
            val buffer: ByteArray,
            val focus: AudioFocusRequest?,
        ) {
            @Volatile var bytes = 0

            @Volatile var running = true
            var thread: Thread? = null
        }

        // The caller holds RECORD_AUDIO (MicrophonePermission); a missing grant is caught below as a SecurityException.
        @SuppressLint("MissingPermission")
        override fun start(
            maxDurationMs: Long,
            onInterrupted: (RecorderInterruption) -> Unit,
        ) {
            synchronized(lock) {
                session?.let { discard(it) }
                val maxBytes = (maxDurationMs * WavEncoder.BYTES_PER_SECOND / MILLIS).toInt()
                val minBuffer = AudioRecord.getMinBufferSize(WavEncoder.SAMPLE_RATE, CHANNEL, ENCODING)
                if (minBuffer <= 0) throw RecorderStartException("The device cannot record 16 kHz mono")
                val record =
                    try {
                        AudioRecord(
                            MediaRecorder.AudioSource.MIC,
                            WavEncoder.SAMPLE_RATE,
                            CHANNEL,
                            ENCODING,
                            maxOf(minBuffer, WavEncoder.BYTES_PER_SECOND / CHUNKS_PER_SECOND * 2),
                        )
                    } catch (e: SecurityException) {
                        throw RecorderStartException("Microphone permission missing", e)
                    } catch (e: IllegalArgumentException) {
                        throw RecorderStartException("Microphone not available", e)
                    }
                if (record.state != AudioRecord.STATE_INITIALIZED) {
                    record.release()
                    throw RecorderStartException("Microphone not initialised")
                }
                val focus = requestFocus { onInterrupted(RecorderInterruption.FocusLost) }
                try {
                    record.startRecording()
                } catch (e: IllegalStateException) {
                    record.release()
                    abandon(focus)
                    throw RecorderStartException("Microphone is busy", e)
                }
                if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                    record.release()
                    abandon(focus)
                    throw RecorderStartException("Microphone is busy")
                }
                val s = Session(record, ByteArray(WavEncoder.HEADER_BYTES + maxBytes), focus)
                session = s
                levelState.value = 0f
                s.thread = Thread({ capture(s, maxBytes, onInterrupted) }, "dictation-capture").also { it.start() }
            }
        }

        private fun capture(
            s: Session,
            maxBytes: Int,
            onInterrupted: (RecorderInterruption) -> Unit,
        ) {
            val chunk = ByteArray(WavEncoder.BYTES_PER_SECOND / CHUNKS_PER_SECOND)
            var smoothed = 0f
            while (s.running) {
                val read = s.record.read(chunk, 0, minOf(chunk.size, maxBytes - s.bytes))
                if (read < 0) {
                    if (s.running) onInterrupted(RecorderInterruption.Failed)
                    return
                }
                if (read == 0) continue
                chunk.copyInto(s.buffer, WavEncoder.HEADER_BYTES + s.bytes, 0, read)
                s.bytes += read
                smoothed = smoothed * SMOOTHING + levelOf(chunk, read) * (1 - SMOOTHING)
                levelState.value = smoothed
                if (s.bytes >= maxBytes) {
                    if (s.running) onInterrupted(RecorderInterruption.LimitReached)
                    return
                }
            }
        }

        override fun stop(): RecordedAudio? {
            val s = synchronized(lock) { session.also { session = null } } ?: return null
            halt(s)
            val bytes = s.bytes - s.bytes % 2
            WavEncoder.writeHeader(s.buffer, bytes)
            val wav = s.buffer.copyOf(WavEncoder.HEADER_BYTES + bytes)
            return RecordedAudio(wav, bytes * MILLIS / WavEncoder.BYTES_PER_SECOND)
        }

        override fun cancel() {
            synchronized(lock) { session.also { session = null } }?.let { discard(it) }
        }

        private fun discard(s: Session) {
            if (session === s) session = null
            halt(s)
        }

        private fun halt(s: Session) {
            s.running = false
            try {
                s.record.stop()
            } catch (_: IllegalStateException) {
                // Already stopped.
            }
            s.thread?.join(JOIN_MS)
            s.record.release()
            abandon(s.focus)
            levelState.value = 0f
        }

        private fun requestFocus(onLost: () -> Unit): AudioFocusRequest? {
            val manager = context.getSystemService(AudioManager::class.java) ?: return null
            val request =
                AudioFocusRequest
                    .Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
                    .setAudioAttributes(
                        AudioAttributes
                            .Builder()
                            .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                            .build(),
                    ).setOnAudioFocusChangeListener { change ->
                        if (change == AudioManager.AUDIOFOCUS_LOSS ||
                            change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT
                        ) {
                            onLost()
                        }
                    }.build()
            return if (manager.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) request else null
        }

        private fun abandon(request: AudioFocusRequest?) {
            if (request != null) context.getSystemService(AudioManager::class.java)?.abandonAudioFocusRequest(request)
        }

        private companion object {
            const val CHANNEL = AudioFormat.CHANNEL_IN_MONO
            const val ENCODING = AudioFormat.ENCODING_PCM_16BIT
            const val MILLIS = 1000L
            const val CHUNKS_PER_SECOND = 10 // 100 ms: the meter updates at 10 Hz
            const val SMOOTHING = 0.5f
            const val JOIN_MS = 500L
        }
    }

private const val FLOOR_DB = -60f

/** RMS of 16-bit little-endian samples mapped from the -60..0 dBFS range to 0..1 (what the meter draws). */
internal fun levelOf(
    pcm: ByteArray,
    length: Int,
): Float {
    val samples = length / 2
    if (samples == 0) return 0f
    var sum = 0.0
    for (i in 0 until samples) {
        val v = (pcm[2 * i].toInt() and 0xFF) or (pcm[2 * i + 1].toInt() shl 8)
        sum += v.toDouble() * v
    }
    val rms = sqrt(sum / samples) / Short.MAX_VALUE
    if (rms <= 0.0) return 0f
    val db = 20f * log10(rms.toFloat())
    return ((db - FLOOR_DB) / -FLOOR_DB).coerceIn(0f, 1f)
}

@Module
@InstallIn(SingletonComponent::class)
abstract class DictationBindingsModule {
    @Binds
    abstract fun bindSttRepository(impl: DefaultSttRepository): SttRepository

    @Binds
    abstract fun bindAudioRecorder(impl: AndroidAudioRecorder): AudioRecorder
}

@Module
@InstallIn(SingletonComponent::class)
object DictationProvidesModule {
    @Provides
    @Singleton
    fun provideDictationPreferences(
        @ApplicationContext context: Context,
    ): DictationPreferences = DataStoreDictationPreferences(context.settingsDataStore)

    @Provides
    @Singleton
    fun provideReadAloudCoordinator(): ReadAloudCoordinator = ReadAloudCoordinator()

    @Provides
    fun provideReadAloudStopper(coordinator: ReadAloudCoordinator): ReadAloudStopper = coordinator

    @Provides
    @Singleton
    fun provideDictationController(
        recorder: AudioRecorder,
        repository: SttRepository,
        preferences: DictationPreferences,
        readAloud: ReadAloudCoordinator,
    ): DictationController =
        DictationController(
            recorder,
            repository,
            preferences,
            readAloud,
            CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
            SystemClock::elapsedRealtime,
            readAloud.callActive,
        )
}
