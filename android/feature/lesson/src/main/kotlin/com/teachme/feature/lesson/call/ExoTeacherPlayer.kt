package com.teachme.feature.lesson.call

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.annotation.OptIn
import androidx.core.net.toUri
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.ByteArrayDataSource
import androidx.media3.datasource.DataSource
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import androidx.media3.exoplayer.audio.TeeAudioProcessor
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** [TeacherPlayer] on ExoPlayer, playing each clip from memory. Audio focus is not handled in this version. */
@OptIn(UnstableApi::class)
class ExoTeacherPlayer(
    private val context: Context,
) : TeacherPlayer {
    private var player: ExoPlayer? = null
    private val meter = TeacherLevelMeter()
    private val mutableLevel = MutableStateFlow(0f)
    override val level: StateFlow<Float> = mutableLevel.asStateFlow()

    private val handler = Handler(Looper.getMainLooper())
    private val sampleLevel =
        object : Runnable {
            override fun run() {
                val exo = player ?: return
                mutableLevel.value = if (exo.isPlaying) meter.levelAt(exo.currentPosition) else 0f
                handler.postDelayed(this, LEVEL_WINDOW_MS.toLong())
            }
        }
    private var onEnded: ((Boolean) -> Unit)? = null

    /** Media id of the clip in progress: a late event of an earlier one is dropped. */
    private var current = 0

    private val listener =
        object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                val exo = player ?: return
                if (playbackState == Player.STATE_ENDED && exo.playbackState == Player.STATE_ENDED) finish(true)
            }

            override fun onPlayerError(error: PlaybackException) = finish(false)
        }

    private fun finish(played: Boolean) {
        if (player?.currentMediaItem?.mediaId != current.toString()) return
        val callback = onEnded ?: return
        onEnded = null
        silenceLevel()
        callback(played)
    }

    override fun play(
        clip: ByteArray,
        onEnded: (played: Boolean) -> Unit,
    ) {
        stop()
        this.onEnded = onEnded
        val item =
            MediaItem
                .Builder()
                .setUri("teacher://clip".toUri())
                .setMediaId(current.toString())
                .build()
        val source = ProgressiveMediaSource.Factory(DataSource.Factory { ByteArrayDataSource(clip) })
        val exo = player ?: createPlayer().also { player = it }
        exo.setMediaSource(source.createMediaSource(item))
        exo.prepare()
        exo.play()
        handler.post(sampleLevel)
    }

    private fun silenceLevel() {
        handler.removeCallbacks(sampleLevel)
        mutableLevel.value = 0f
    }

    private fun createPlayer(): ExoPlayer =
        ExoPlayer
            .Builder(context, tappedRenderers())
            .setAudioAttributes(
                AudioAttributes
                    .Builder()
                    .setUsage(C.USAGE_MEDIA)
                    .setContentType(C.AUDIO_CONTENT_TYPE_SPEECH)
                    .build(),
                false,
            ).build()
            .also { it.addListener(listener) }

    /** The default renderers, with the audio passing through [meter] on its way to the speaker. */
    private fun tappedRenderers() =
        object : DefaultRenderersFactory(context) {
            override fun buildAudioSink(
                context: Context,
                enableFloatOutput: Boolean,
                enableAudioTrackPlaybackParams: Boolean,
            ): AudioSink =
                DefaultAudioSink
                    .Builder(context)
                    .setAudioProcessors(arrayOf<AudioProcessor>(TeeAudioProcessor(meter)))
                    .build()
        }

    override fun stop() {
        current++
        onEnded = null
        silenceLevel()
        player?.stop()
        player?.clearMediaItems()
        meter.reset()
    }

    override fun release() {
        stop()
        player?.removeListener(listener)
        player?.release()
        player = null
    }
}
