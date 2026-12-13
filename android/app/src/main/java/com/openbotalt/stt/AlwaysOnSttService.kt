package com.openbotalt.stt

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlin.math.sqrt

/**
 * Always-on clean-mode transcription service (foreground, microphone type).
 * AudioRecord VOICE_RECOGNITION mono 16 kHz (1024-frame reads, opencode-android
 * parameters), energy-VAD segmenter, local Cohere Nano inference per segment.
 * Emits level (for the DotScope animation), segment transcripts.
 */
class AlwaysOnSttService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var captureJob: Job? = null
    private var transcribeJob: Job? = null
    private lateinit var engine: CohereSttEngine
    // Segments are transcribed on a separate consumer coroutine: running
    // inference inline froze capture for seconds per segment (dropped audio).
    private val segmentChannel = Channel<FloatArray>(Channel.BUFFERED)
    @Volatile private var recorder: AudioRecord? = null

    companion object {
        const val ACTION_START = "com.openbotalt.stt.START"
        const val ACTION_STOP = "com.openbotalt.stt.STOP"
        private const val NOTIF_ID = 4102 // parity with opencode-android dictation service id
        private const val CHANNEL = "always_on_stt"

        val listening = MutableStateFlow(false)
        val level = MutableStateFlow(0f)
        val lastTranscript = MutableStateFlow<String?>(null)
        val error = MutableStateFlow<String?>(null)
        val transcripts = MutableSharedFlow<String>(extraBufferCapacity = 16)

        fun start(ctx: Context) {
            val i = Intent(ctx, AlwaysOnSttService::class.java).setAction(ACTION_START)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) ctx.startForegroundService(i) else ctx.startService(i)
        }
        fun stop(ctx: Context) {
            // stopService (not startService with ACTION_STOP): the latter throws
            // from background contexts on API 12+ and was never reliable.
            ctx.stopService(Intent(ctx, AlwaysOnSttService::class.java))
        }

        private fun createRecord(): AudioRecord? {
            for (rate in intArrayOf(16000, 48000, 44100)) {
                val minBuf = AudioRecord.getMinBufferSize(
                    rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT
                )
                if (minBuf <= 0) continue
                val rec = AudioRecord(
                    MediaRecorder.AudioSource.VOICE_RECOGNITION, rate,
                    AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT,
                    maxOf(minBuf, 1024 * 2),
                )
                if (rec.state == AudioRecord.STATE_INITIALIZED) return rec
                rec.release()
            }
            return null
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> { stopSelf(); return START_NOT_STICKY }
        }
        startForegroundCompat()
        if (captureJob?.isActive != true) {
            engine = CohereSttEngine(CohereModelFiles.modelDir(applicationContext))
            transcribeJob = scope.launch {
                for (samples in segmentChannel) {
                    transcribeSegment(samples)
                    ensureActive()
                }
            }
            captureJob = scope.launch { captureLoop() }
        }
        listening.value = true
        return START_STICKY
    }

    private fun startForegroundCompat() {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL, "Always-on transcription", NotificationManager.IMPORTANCE_LOW)
        )
        val notif: Notification = NotificationCompat.Builder(this, CHANNEL)
            .setContentTitle("OpenBot Alt listening")
            .setContentText("Clean-mode local transcription (on-device)")
            .setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        } else {
            startForeground(NOTIF_ID, notif)
        }
    }

    private suspend fun captureLoop() {
        val rec = createRecord()
        if (rec == null) { error.value = "microphone unavailable"; stopSelf(); return }
        recorder = rec
        val segmenter = SpeechSegmenter()
        val srcRate = rec.sampleRate
        val chunk = ShortArray(1024)
        rec.startRecording()
        try {
            while (currentCoroutineContext().isActive) {
                currentCoroutineContext().ensureActive()
                val n = rec.read(chunk, 0, chunk.size)
                if (n <= 0) continue
                var f32 = FloatArray(n) { chunk[it] / 32768f }
                if (srcRate != 16000) f32 = resample(f32, srcRate, 16000)
                // RMS level for DotScope (also inside segmenter events)
                var sum = 0.0; for (v in f32) sum += v * v
                val rms = sqrt(sum / f32.size.coerceAtLeast(1)).toFloat()
                level.value = segmenter.rmsToLevel(rms)
                for (ev in segmenter.pushPcm(f32)) {
                    if (ev is VadEvent.Level) level.value = ev.level
                    // Hand off to the transcription consumer (never block capture).
                    if (ev is VadEvent.Segment) segmentChannel.trySend(ev.samples)
                }
            }
        } catch (t: Throwable) {
            if (t is kotlinx.coroutines.CancellationException) throw t
            error.value = t.message
        } finally {
            listening.value = false
            recorder = null
            runCatching { rec.stop() }; runCatching { rec.release() }
        }
    }

    private suspend fun transcribeSegment(samples: FloatArray) {
        try {
            val text = engine.transcribe(samples).text
            if (text.isNotBlank()) {
                lastTranscript.value = text
                transcripts.tryEmit(text)
            }
        } catch (t: Throwable) {
            // Model missing/contract pending is surfaced, never faked.
            error.value = t.message
        }
    }

    private fun resample(src: FloatArray, srcRate: Int, dstRate: Int): FloatArray {
        if (srcRate == dstRate) return src
        val ratio = srcRate.toDouble() / dstRate
        val out = FloatArray((src.size / ratio).toInt())
        var i = 0.0
        var o = 0
        while (i.toInt() < src.size && o < out.size) {
            val a = src[i.toInt()].toDouble()
            val b = src.getOrElse(i.toInt() + 1) { src.last() }.toDouble()
            out[o++] = (a + (b - a) * (i % 1.0)).toFloat()
            i += ratio
        }
        return out
    }

    override fun onDestroy() {
        // Stop the recorder first: a blocking read() otherwise keeps the mic
        // hot after the service is destroyed (cancel alone can't interrupt it).
        runCatching { recorder?.stop() }
        captureJob?.cancel()
        transcribeJob?.cancel()
        segmentChannel.close()
        scope.cancel()
        if (::engine.isInitialized) runCatching { engine.close() }
        listening.value = false
        super.onDestroy()
    }
}
