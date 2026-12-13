package com.openbotalt.stt

import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.ln
import kotlin.math.log
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Cohere Transcribe mel frontend (docs/research-cohere-stt.md §4.1):
 * 16 kHz mono, pre-emphasis 0.97, n_fft 512, symmetric Hann window length
 * 400, hop 160, 128 Slaney mel bins, power spectrum, log(E + 2^-24),
 * per-bin mean / unbiased-std (+1e-5) normalisation over valid frames
 * floor(N/160). Dither 1e-5 is training-only; inference uses 0.
 */
object MelFrontend {
    const val SAMPLE_RATE = 16000
    const val N_FFT = 512
    const val WIN = 400
    const val HOP = 160
    const val N_MELS = 128
    private const val PRE_EMPHASIS = 0.97f

    fun compute(samples: FloatArray): Array<FloatArray> {
        // pre-emphasis
        val x = FloatArray(samples.size)
        for (i in samples.indices) {
            x[i] = if (i == 0) samples[i] else samples[i] - PRE_EMPHASIS * samples[i - 1]
        }
        val frames = (x.size / HOP).coerceAtLeast(1)
        val bins = N_FFT / 2 + 1
        val fb = melFilterbank() // [128][257]
        val hann = FloatArray(WIN) { i ->
            (0.5 * (1 - cos(2 * PI * i / (WIN - 1)))).toFloat()
        }
        val feats = Array(N_MELS) { FloatArray(frames) }
        val re = DoubleArray(N_FFT); val im = DoubleArray(N_FFT)
        for (f in 0 until frames) {
            // windowed frame centred in n_fft buffer (400 window in 512 fft)
            re.fill(0.0); im.fill(0.0)
            val start = f * HOP
            val pad = (N_FFT - WIN) / 2
            for (i in 0 until WIN) {
                val idx = start + i
                if (idx < x.size) re[pad + i] = (x[idx] * hann[i]).toDouble()
            }
            fft(re, im)
            val power = DoubleArray(bins) { k -> re[k] * re[k] + im[k] * im[k] }
            for (m in 0 until N_MELS) {
                var e = 0.0
                val row = fb[m]
                for (k in 0 until bins) e += row[k].toDouble() * power[k]
                feats[m][f] = ln(e + 2.0.pow(-24.0)).toFloat()
            }
        }
        // per-bin normalisation: mean, unbiased std + 1e-5
        for (m in 0 until N_MELS) {
            val row = feats[m]
            val mean = row.average().toFloat()
            var varSum = 0.0
            for (v in row) varSum += (v - mean) * (v - mean)
            val std = sqrt(varSum / (frames - 1).coerceAtLeast(1)).toFloat() + 1e-5f
            for (f in 0 until frames) row[f] = (row[f] - mean) / std
        }
        return feats
    }

    private fun fft(re: DoubleArray, im: DoubleArray) {
        val n = re.size
        var j = 0
        for (i in 1 until n) {
            var bit = n shr 1
            while (j and bit != 0) { j = j xor bit; bit = bit shr 1 }
            j = j or bit
            if (i < j) {
                val tr = re[i]; re[i] = re[j]; re[j] = tr
                val ti = im[i]; im[i] = im[j]; im[j] = ti
            }
        }
        var len = 2
        while (len <= n) {
            val ang = -2 * PI / len
            val wlRe = cos(ang); val wlIm = sin(ang)
            for (i in 0 until n step len) {
                var wRe = 1.0; var wIm = 0.0
                for (k in 0 until len / 2) {
                    val uRe = re[i + k]; val uIm = im[i + k]
                    val vRe = re[i + k + len / 2] * wRe - im[i + k + len / 2] * wIm
                    val vIm = re[i + k + len / 2] * wIm + im[i + k + len / 2] * wRe
                    re[i + k] = uRe + vRe; im[i + k] = uIm + vIm
                    re[i + k + len / 2] = uRe - vRe; im[i + k + len / 2] = uIm - vIm
                    val nRe = wRe * wlRe - wIm * wlIm
                    wIm = wRe * wlIm + wIm * wlRe
                    wRe = nRe
                }
            }
            len = len shl 1
        }
    }

    /** Slaney mel scale filterbank, [N_MELS][257], peak-normalised triangles. */
    fun melFilterbank(): Array<FloatArray> {
        val fmin = 0.0; val fmax = SAMPLE_RATE / 2.0
        val melMin = hzToMelSlaney(fmin); val melMax = hzToMelSlaney(fmax)
        val melPoints = FloatArray(N_MELS + 2) { i ->
            (melMin + (melMax - melMin) * i / (N_MELS + 1)).toFloat()
        }
        val hzPoints = DoubleArray(N_MELS + 2) { melToHzSlaney(melPoints[it].toDouble()) }
        val bins = N_FFT / 2 + 1
        val fb = Array(N_MELS) { FloatArray(bins) }
        for (m in 0 until N_MELS) {
            val left = hzPoints[m]; val center = hzPoints[m + 1]; val right = hzPoints[m + 2]
            for (k in 0 until bins) {
                val hz = k * SAMPLE_RATE.toDouble() / N_FFT
                val v = when {
                    hz < left || hz > right -> 0.0
                    hz <= center -> if (center > left) (hz - left) / (center - left) else 0.0
                    else -> if (right > center) (right - hz) / (right - center) else 0.0
                }
                // Slaney-style area normalisation
                fb[m][k] = (v * (2.0 / (right - left))).toFloat()
            }
        }
        return fb
    }

    // Slaney scale: linear below 1kHz (f_sp = 200/3), logarithmic above
    // with logstep = ln(6.4)/27 (librosa-compatible).
    private fun hzToMelSlaney(hz: Double): Double {
        val fSp = 200.0 / 3.0
        return if (hz < 1000) hz / fSp else 15.0 + ln(hz / 1000.0) / (ln(6.4) / 27.0)
    }

    private fun melToHzSlaney(mel: Double): Double {
        val fSp = 200.0 / 3.0
        return if (mel < 15) mel * fSp else 1000.0 * 6.4.pow((mel - 15.0) / 27.0)
    }
}
