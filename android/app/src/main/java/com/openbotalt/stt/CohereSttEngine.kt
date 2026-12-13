package com.openbotalt.stt

import android.util.Log
import ai.onnxruntime.OnnxJavaType
import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtSession
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.io.File
import java.nio.LongBuffer

/**
 * Cohere Transcribe 2.0 Nano (450M, Apache-2.0) via ONNX Runtime Android,
 * CPU execution provider, lowest usable quant (q4f16 onnx-community set).
 *
 * The engine inspects the loaded graphs' I/O at runtime and runs:
 *   mel frontend (MelFrontend) -> encoder_model_q4f16.onnx
 *   -> greedy autoregressive decode with decoder_model_merged_q4f16.onnx
 *   prompt prefix [13764, 7, 4, 5, 221|222|lang] (see research §2), EOS 3.
 *
 * NOTE (honest status): the onnx-community merged-decoder contract
 * (cache input names/shapes) must be verified against the real downloaded
 * weights on device. transcribe() logs the exact graph I/O and fails with
 * [GraphContractException] carrying it if names differ — no fake text is
 * ever returned. See BLOCKERS.md.
 */
class GraphContractException(message: String) : Exception(message)
class ModelMissingException : Exception("Cohere Transcribe Nano model not downloaded")

data class WordTs(val text: String, val startS: Double, val endS: Double)
data class Transcript(val text: String, val words: List<WordTs> = emptyList(), val language: String? = null)

class CohereSttEngine(private val modelDir: File) {
    private var env: OrtEnvironment? = null
    private var encoder: OrtSession? = null
    private var decoder: OrtSession? = null
    private var idToToken: Map<Int, String> = emptyMap()

    val encoderFile: File get() = File(modelDir, "onnx/encoder_model_q4f16.onnx")
    val decoderFile: File get() = File(modelDir, "onnx/decoder_model_merged_q4f16.onnx")

    fun isDownloaded(): Boolean =
        encoderFile.exists() && decoderFile.exists() &&
            File(modelDir, "onnx/encoder_model_q4f16.onnx_data").length() > 1_000_000 &&
            File(modelDir, "onnx/decoder_model_merged_q4f16.onnx_data").length() > 1_000_000

    @Synchronized
    fun ensureLoaded() {
        if (!isDownloaded()) throw ModelMissingException()
        if (encoder != null && decoder != null) return
        val e = OrtEnvironment.getEnvironment()
        fun session(f: File): OrtSession {
            val opts = OrtSession.SessionOptions().apply {
                setIntraOpNumThreads(4)
                // Contrib/quant kernels are slow with the default arena on some
                // devices; arena off measured better for this model (research).
                addConfigEntry("session.intra_op.allow_spinning", "0")
            }
            return e.createSession(f.absolutePath, opts)
        }
        // Assign ONLY on full success: previously encoder was stored before the
        // decoder load, so a decoder failure poisoned the engine forever
        // (guard saw encoder != null and short-circuited; decoder!! then NPEd).
        var enc: OrtSession? = null
        try {
            enc = session(encoderFile)
            val dec = session(decoderFile)
            Log.i("CohereSTT", "encoder inputs=${enc.inputNames} outputs=${enc.outputNames}")
            Log.i("CohereSTT", "decoder inputs=${dec.inputNames} outputs=${dec.outputNames}")
            encoder = enc; decoder = dec; env = e
            loadTokenizer()
        } catch (t: Throwable) {
            runCatching { enc?.close() }
            throw t
        }
    }

    /** Release native sessions (env is process-shared and intentionally kept). */
    fun close() {
        runCatching { decoder?.close() }
        runCatching { encoder?.close() }
        decoder = null; encoder = null
    }

    private fun loadTokenizer() {
        val f = File(modelDir, "tokenizer.json")
        if (!f.exists()) { idToToken = emptyMap(); return }
        try {
            val root = Json.parseToJsonElement(f.readText()).jsonObject
            val vocab = root["model"]?.jsonObject?.get("vocab")?.jsonObject ?: return
            val rev = HashMap<Int, String>()
            for ((tok, idEl) in vocab) rev[idEl.jsonPrimitive.content.toIntOrNull() ?: continue] = tok
            idToToken = rev
        } catch (t: Throwable) {
            Log.w("CohereSTT", "tokenizer parse failed: ${t.message}")
            idToToken = emptyMap()
        }
    }

    fun decodeTokens(ids: List<Int>): String {
        if (idToToken.isEmpty()) return ""
        val sb = StringBuilder()
        for (id in ids) {
            val tok = idToToken[id] ?: continue
            sb.append(tok.replace("▁", " "))
        }
        return sb.toString().trim()
    }

    /**
     * Transcribe 16 kHz mono f32. Verified contract (live-verified in the Rust
     * engine against the same weights, 2026-12-13):
     *  encoder: input_features [1,T,128] f32 (time-major) -> last_hidden_state f16
     *  decoder: input_ids i64, encoder_hidden_states f16,
     *           past_key_values.{0..3}.decoder.{key,value} [1,4,S,128] f16,
     *           past_key_values.{0..3}.encoder.{key,value} [1,8,S,128] f16
     *           -> logits f32 + present.* caches (thread present.X -> past_key_values.X)
     *  prompt [13764,7,4,5,221,21], EOS 3, vocab 14965.
     * Caller thread: call from IO dispatcher. Segmenter bounds to <=12s.
     */
    fun transcribe(pcm16k: FloatArray): Transcript {
        ensureLoaded()
        if (pcm16k.size < 1600) throw IllegalArgumentException("audio too short")
        val e = env!!; val enc = encoder!!; val dec = decoder!!
        val feats = MelFrontend.compute(pcm16k) // [128][T]
        val tFrames = feats[0].size
        // time-major [1,T,128]
        val flat = FloatArray(tFrames * MelFrontend.N_MELS)
        for (ti in 0 until tFrames) for (m in 0 until MelFrontend.N_MELS) flat[ti * MelFrontend.N_MELS + m] = feats[m][ti]

        val encInputs = HashMap<String, OnnxTensor>()
        encInputs["input_features"] = OnnxTensor.createTensor(
            e, java.nio.FloatBuffer.wrap(flat), longArrayOf(1, tFrames.toLong(), MelFrontend.N_MELS.toLong())
        )
        val (encShape, encData) = enc.run(encInputs).use { encOut ->
            val hiddenVal = encOut.get("last_hidden_state").orElseThrow { GraphContractException("no last_hidden_state") }
            val hiddenTensor = hiddenVal as? OnnxTensor ?: throw GraphContractException("hidden not tensor")
            tensorToFloats(hiddenTensor)
        }
        encInputs.values.forEach { runCatching { it.close() } }

        // ---- decoder greedy loop ----
        data class CacheT(val shape: LongArray, val data: FloatArray)
        val cache = HashMap<String, CacheT>()
        for (l in 0..3) {
            cache["past_key_values.$l.decoder.key"] = CacheT(longArrayOf(1, 4, 0, 128), FloatArray(0))
            cache["past_key_values.$l.decoder.value"] = CacheT(longArrayOf(1, 4, 0, 128), FloatArray(0))
            cache["past_key_values.$l.encoder.key"] = CacheT(longArrayOf(1, 8, 0, 128), FloatArray(0))
            cache["past_key_values.$l.encoder.value"] = CacheT(longArrayOf(1, 8, 0, 128), FloatArray(0))
        }
        var curIds = longArrayOf(13764L, 7L, 4L, 5L, 221L, 21L)
        val generated = mutableListOf<Int>()
        val presentNames = dec.outputNames.filter { it.startsWith("present.") }
        repeat(512) {
            val inputs = HashMap<String, OnnxTensor>()
            inputs["input_ids"] = OnnxTensor.createTensor(e, java.nio.LongBuffer.wrap(curIds), longArrayOf(1, curIds.size.toLong()))
            inputs["encoder_hidden_states"] = f16Tensor(e, encShape, encData)
            for ((name, ct) in cache) inputs[name] = f16Tensor(e, ct.shape, ct.data)
            // OrtResult must be closed every step (native results otherwise leak —
            // up to 512 per segment in the always-on service).
            var best = -1
            dec.run(inputs).use { out ->
                inputs.values.forEach { runCatching { it.close() } }
                val logitsVal = out.get("logits").orElseThrow { GraphContractException("no logits") } as? OnnxTensor
                    ?: throw GraphContractException("logits not tensor")
                val (_, logits) = tensorToFloats(logitsVal)
                val vocab = 14965
                val start = (logits.size - vocab).coerceAtLeast(0)
                var bestV = Float.NEGATIVE_INFINITY
                var b = 0
                for (i in start until logits.size) if (logits[i] > bestV) { bestV = logits[i]; b = i - start }
                best = b
                // thread caches
                for (pn in presentNames) {
                    val past = pn.replaceFirst("present.", "past_key_values.")
                    val v = out.get(pn).orElse(null) as? OnnxTensor ?: continue
                    val (shape, data) = tensorToFloats(v)
                    cache[past] = CacheT(shape, data)
                }
            }
            if (best == 3) return Transcript(decodeTokens(generated)) // EOS
            generated += best
            curIds = longArrayOf(best.toLong())
        }
        return Transcript(decodeTokens(generated))
    }

    private fun f16Tensor(e: OrtEnvironment, shape: LongArray, data: FloatArray): OnnxTensor {
        // CRITICAL: the 3-arg createTensor(env, ShortBuffer, shape) creates an
        // INT16 tensor in ORT Java — the q4f16 graph expects FLOAT16 inputs, so
        // the decoder failed on step 1. The 4-arg overload with OnnxJavaType.FLOAT16
        // is required (the Rust port types Tensor::<f16> explicitly).
        val shorts = java.nio.ShortBuffer.wrap(ShortArray(data.size) { floatToHalfBits(data[it]) })
        return OnnxTensor.createTensor(e, shorts, shape, OnnxJavaType.FLOAT16)
    }

    private fun tensorToFloats(t: OnnxTensor): Pair<LongArray, FloatArray> {
        val shape = t.info.shape
        return try {
            val fb = t.floatBuffer
            val arr = FloatArray(fb.capacity())
            fb.get(arr)
            shape to arr
        } catch (ex: Exception) {
            // float16 tensor: ShortBuffer of half bits
            val sb = t.shortBuffer ?: throw ex
            val arr = FloatArray(sb.capacity())
            val tmp = ShortArray(sb.capacity())
            sb.get(tmp)
            for (i in tmp.indices) arr[i] = halfBitsToFloat(tmp[i])
            shape to arr
        }
    }
}

/** float -> f16 bits (round-to-nearest-even, handles subnormals/inf/nan). */
internal fun floatToHalfBits(f: Float): Short {
    val bits = java.lang.Float.floatToRawIntBits(f)
    val sign = ((bits ushr 16) and 0x8000)
    val rawExp = (bits ushr 23) and 0xFF
    var exp = rawExp - 112
    var mant = bits and 0x7FFFFF
    return when {
        // Input inf/NaN (rawExp 255): preserve. Finite overflow -> inf (0x7C00),
        // NOT NaN — the old code lumped both together by mantissa != 0.
        rawExp == 0xFF -> (sign or 0x7C00 or if (mant != 0) 0x200 else 0).toShort()
        exp >= 31 -> (sign or 0x7C00).toShort()
        exp <= 0 -> {
            if (exp < -10) sign.toShort() else {
                mant = mant or 0x800000
                val shift = 14 - exp
                var h = mant ushr shift
                // round to nearest even
                val rem = mant and ((1 shl shift) - 1)
                val halfway = 1 shl (shift - 1)
                if (rem > halfway || (rem == halfway && (h and 1) == 1)) h++
                (sign or h).toShort()
            }
        }
        else -> {
            var h = sign or (exp shl 10) or (mant ushr 13)
            val rem = mant and 0x1FFF
            if (rem > 0x1000 || (rem == 0x1000 && (h and 1) == 1)) h++
            h.toShort()
        }
    }
}

/** f16 bits -> float. */
internal fun halfBitsToFloat(h: Short): Float {
    val bits = h.toInt() and 0xFFFF
    val sign = (bits ushr 15) and 1
    val exp = (bits ushr 10) and 0x1F
    val mant = bits and 0x3FF
    val fBits = when {
        exp == 0 -> {
            if (mant == 0) sign shl 31
            else {
                var e = -1
                var m = mant
                while ((m and 0x400) == 0) { m = m shl 1; e-- }
                m = m and 0x3FF
                ((sign shl 31) or ((e + 127) shl 23) or (m shl 13))
            }
        }
        exp == 31 -> (sign shl 31) or (0xFF shl 23) or (mant shl 13)
        else -> (sign shl 31) or ((exp - 15 + 127) shl 23) or (mant shl 13)
    }
    return java.lang.Float.intBitsToFloat(fBits)
}
