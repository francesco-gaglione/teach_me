package com.teachme.feature.lesson.call

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import com.teachme.core.model.RecorderStartException
import com.teachme.core.model.WavEncoder

private const val CHANNEL = AudioFormat.CHANNEL_IN_MONO
private const val ENCODING = AudioFormat.ENCODING_PCM_16BIT
private const val CHUNKS_PER_SECOND = 10
private const val CHUNK_BYTES = WavEncoder.BYTES_PER_SECOND / CHUNKS_PER_SECOND

/**
 * Streaming capture with the configuration of the dictation recorder (MIC source, 16 kHz mono PCM16). Audio focus is
 * not handled in this version.
 */
class AndroidCallMicrophone : CallMicrophone {
    @Volatile private var active: AudioRecord? = null

    // The caller holds RECORD_AUDIO; a missing grant is caught as a SecurityException.
    @SuppressLint("MissingPermission")
    override fun start(
        onAudio: (pcm: ByteArray, length: Int) -> Unit,
        onFailure: () -> Unit,
    ) {
        stop()
        val minBuffer = AudioRecord.getMinBufferSize(WavEncoder.SAMPLE_RATE, CHANNEL, ENCODING)
        if (minBuffer <= 0) throw RecorderStartException("The device cannot record 16 kHz mono")
        val record =
            try {
                AudioRecord(
                    MediaRecorder.AudioSource.MIC,
                    WavEncoder.SAMPLE_RATE,
                    CHANNEL,
                    ENCODING,
                    maxOf(minBuffer, CHUNK_BYTES * 2),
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
        try {
            record.startRecording()
        } catch (e: IllegalStateException) {
            record.release()
            throw RecorderStartException("Microphone is busy", e)
        }
        if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
            record.release()
            throw RecorderStartException("Microphone is busy")
        }
        active = record
        Thread({ capture(record, onAudio, onFailure) }, "call-capture").start()
    }

    private fun capture(
        record: AudioRecord,
        onAudio: (ByteArray, Int) -> Unit,
        onFailure: () -> Unit,
    ) {
        val chunk = ByteArray(CHUNK_BYTES)
        try {
            while (active === record) {
                val read = record.read(chunk, 0, chunk.size)
                if (read < 0) {
                    if (active === record) onFailure()
                    break
                }
                if (read > 0 && active === record) onAudio(chunk, read)
            }
        } finally {
            // Released by the thread that reads, so it is never released under a read in progress.
            record.release()
        }
    }

    override fun stop() {
        val record = active ?: return
        active = null
        // Unblocks a pending read.
        runCatching { record.stop() }
    }
}
