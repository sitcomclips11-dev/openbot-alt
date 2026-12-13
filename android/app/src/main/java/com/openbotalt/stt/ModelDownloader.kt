package com.openbotalt.stt

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.flow.MutableStateFlow
import java.io.File
import java.net.HttpURLConnection
import java.net.URL

/**
 * Auto-download of Cohere Transcribe Nano ONNX (lowest usable quant set,
 * q4f16 — same selection as desktop ob-stt). Enqueued on first launch via
 * WorkManager; resumable by size-check (completed files skipped, partial
 * downloads restart that file — chunked Range resume is a follow-up).
 */
object ModelDownloadState {
    val downloading = MutableStateFlow(false)
    val progress = MutableStateFlow(0f) // 0..1 overall
    val done = MutableStateFlow(false)
    val error = MutableStateFlow<String?>(null)
}

object CohereModelFiles {
    const val REPO = "onnx-community/cohere-transcribe-2.0-nano-ONNX"
    // name -> expected bytes (observed HF tree 2026-12-13)
    val files: List<Pair<String, Long>> = listOf(
        "onnx/encoder_model_q4f16.onnx" to 1_393_159L,
        "onnx/encoder_model_q4f16.onnx_data" to 290_239_210L,
        "onnx/decoder_model_merged_q4f16.onnx" to 306_852L,
        "onnx/decoder_model_merged_q4f16.onnx_data" to 80_740_352L,
        "tokenizer.json" to 1_816_684L,
        "tokenizer_config.json" to 4_238L,
        "special_tokens_map.json" to 4_086L,
        "config.json" to 2_312L,
        "generation_config.json" to 250L,
        "preprocessor_config.json" to 393L,
        "processor_config.json" to 1_187L,
    )
    val totalBytes: Long get() = files.sumOf { it.second }

    fun modelDir(ctx: Context): File = File(ctx.filesDir, "models/cohere-transcribe-2.0-nano")

    fun isDownloaded(ctx: Context): Boolean {
        val dir = modelDir(ctx)
        return files.all { (name, size) ->
            val f = File(dir, name)
            f.exists() && f.length() == size
        }
    }
}

object ModelDownloader {
    suspend fun download(ctx: Context): Boolean = withContext(Dispatchers.IO) {
        if (CohereModelFiles.isDownloaded(ctx)) { ModelDownloadState.done.value = true; return@withContext true }
        ModelDownloadState.downloading.value = true
        ModelDownloadState.error.value = null
        val dir = CohereModelFiles.modelDir(ctx)
        dir.mkdirs()
        val total = CohereModelFiles.totalBytes
        var completed = 0L
        try {
            for ((name, size) in CohereModelFiles.files) {
                val dest = File(dir, name)
                dest.parentFile?.mkdirs()
                if (dest.exists() && dest.length() == size) { completed += size; continue }
                val url = URL("https://huggingface.co/${CohereModelFiles.REPO}/resolve/main/$name")
                val part = File(dest.parentFile, dest.name + ".part")
                val conn = (url.openConnection() as HttpURLConnection).apply {
                    connectTimeout = 30_000; readTimeout = 300_000
                    setRequestProperty("User-Agent", "openbot-alt-android/0.1")
                }
                conn.connect()
                check(conn.responseCode in 200..299) { "HTTP ${conn.responseCode} for $name" }
                conn.inputStream.use { input ->
                    part.outputStream().use { out ->
                        val buf = ByteArray(256 * 1024)
                        var fileDone = 0L
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            out.write(buf, 0, n)
                            fileDone += n
                            ModelDownloadState.progress.value =
                                ((completed + fileDone).toFloat() / total).coerceIn(0f, 1f)
                        }
                    }
                }
                check(part.length() == size) { "size mismatch $name: ${part.length()} != $size" }
                check(part.renameTo(dest)) { "rename failed for $name" }
                completed += size
            }
            File(dir, "DOWNLOADED_FROM.txt").writeText("${CohereModelFiles.REPO} (source: CohereLabs/cohere-transcribe-2.0-nano)\n")
            ModelDownloadState.done.value = true
            true
        } catch (t: Throwable) {
            ModelDownloadState.error.value = t.message
            false
        } finally {
            ModelDownloadState.downloading.value = false
        }
    }

    fun enqueueAutoDownload(ctx: Context) {
        if (CohereModelFiles.isDownloaded(ctx)) { ModelDownloadState.done.value = true; return }
        val req = OneTimeWorkRequestBuilder<ModelDownloadWorker>()
            .setConstraints(
                androidx.work.Constraints.Builder()
                    .setRequiredNetworkType(androidx.work.NetworkType.CONNECTED)
                    .build()
            )
            .build()
        // Unique work: three call sites used to race the same .part files.
        WorkManager.getInstance(ctx).enqueueUniqueWork(
            "cohere-nano-model-download",
            androidx.work.ExistingWorkPolicy.KEEP,
            req,
        )
    }
}

class ModelDownloadWorker(ctx: Context, params: WorkerParameters) : CoroutineWorker(ctx, params) {
    override suspend fun doWork(): Result =
        if (ModelDownloader.download(applicationContext)) Result.success() else Result.retry()
}
