package com.openbotalt.stt

import kotlin.math.ln
import kotlin.math.log10
import kotlin.math.sqrt

/**
 * Always-on clean-mode VAD + segmenter — Kotlin port of the QuickSTT-proven
 * parameters also used in crates/ob-stt/src/vad.rs (energy VAD 256-sample
 * hops @16kHz, adaptive noise floor, RMS floor, preroll 500ms, two-chunk
 * arming, endpoint 800ms silence, 12s max, near-silence gate).
 */
data class VadConfig(
    val sampleRate: Int = 16000,
    val hop: Int = 256,
    val absRmsFloor: Float = 0.0055f,
    val prerollMs: Int = 500,
    val silenceEndMs: Int = 800,
    val maxSegmentS: Int = 12,
    val sensitivity: Float = 55f, // 0..100
)

class EnergyVad(private val cfg: VadConfig) {
    private var noiseFloor = 0.004f
    private var hold = 0
    var speaking = false; private set

    fun push(frame: FloatArray): Float {
        var sum = 0.0
        for (v in frame) sum += v * v
        val rms = sqrt(sum / frame.size.coerceAtLeast(1)).toFloat()
        if (!speaking) noiseFloor = noiseFloor * 0.98f + rms * 0.02f
        val sens = (cfg.sensitivity / 100f).coerceIn(0f, 1f)
        val thr = cfg.absRmsFloor + noiseFloor * (1.6f - 1.2f * sens)
        val snrDb = (20 * log10(rms / (noiseFloor + 1e-6f).toDouble())).toFloat().coerceAtLeast(-30f)
        val pSnr = 1f / (1f + kotlin.math.exp(-(snrDb - 6f) / 3f))
        val speech = rms > thr
        if (speech) hold = 10 else if (hold > 0) hold--
        speaking = speech || hold > 0
        return if (speech) pSnr.coerceIn(0.05f, 1f) else pSnr * 0.2f
    }
}

sealed interface VadEvent {
    data object Started : VadEvent
    data class Segment(val samples: FloatArray) : VadEvent
    data class Level(val level: Float) : VadEvent
}

class SpeechSegmenter(private val cfg: VadConfig = VadConfig()) {
    private val vad = EnergyVad(cfg)
    private val preroll = ArrayDeque<Float>()
    private val segment = ArrayList<Float>()
    private val buffer = ArrayDeque<Float>()
    private var recording = false
    private var armed = 0
    private var silenceMs = 0
    private var segMs = 0

    /** opencode-android level map: clamp((20log10(RMS)+48)/36) */
    fun rmsToLevel(rms: Float): Float =
        ((20 * log10(rms.toDouble().coerceAtLeast(1e-7)) + 48) / 36).toFloat().coerceIn(0f, 1f)

    fun pushPcm(pcm: FloatArray): List<VadEvent> {
        val events = mutableListOf<VadEvent>()
        pcm.forEach { buffer.addLast(it) }
        val frameMs = cfg.hop * 1000 / cfg.sampleRate
        while (buffer.size >= cfg.hop) {
            val frame = FloatArray(cfg.hop) { buffer.removeFirst() }
            var sum = 0.0; for (v in frame) sum += v * v
            val rms = sqrt(sum / frame.size).toFloat()
            events += VadEvent.Level(rmsToLevel(rms))
            val p = vad.push(frame)
            frame.forEach { preroll.addLast(it) }
            val maxPre = cfg.prerollMs * cfg.sampleRate / 1000
            while (preroll.size > maxPre) preroll.removeFirst()

            if (!recording) {
                if (p > 0.55f) {
                    armed++
                    if (armed >= 2) {
                        recording = true
                        segment.clear(); segment.addAll(preroll)
                        segMs = cfg.prerollMs; silenceMs = 0
                        events += VadEvent.Started
                    }
                } else armed = 0
            } else {
                frame.forEach { segment.addLast(it) }
                segMs += frameMs
                if (p > 0.35f) silenceMs = 0 else silenceMs += frameMs
                if (silenceMs >= cfg.silenceEndMs || segMs >= cfg.maxSegmentS * 1000) {
                    val seg = segment.toFloatArray()
                    val srms = sqrt(seg.fold(0.0) { a, v -> a + v * v } / seg.size.coerceAtLeast(1)).toFloat()
                    if (srms > cfg.absRmsFloor * 0.8f && seg.size > 1600) events += VadEvent.Segment(seg)
                    segment.clear(); recording = false; armed = 0; silenceMs = 0; segMs = 0
                }
            }
        }
        return events
    }
}

fun pcm16LeToFloat(bytes: ByteArray, samples: Int): FloatArray {
    val out = FloatArray(samples)
    for (i in 0 until samples) {
        val idx = i * 2
        if (idx + 1 >= bytes.size) break
        val v = (bytes[idx].toInt() and 0xFF) or (bytes[idx + 1].toInt() shl 8)
        out[i] = (v.toShort().toInt() / 32768f)
    }
    return out
}
