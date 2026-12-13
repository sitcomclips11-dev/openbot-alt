@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.openbotalt.ui

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Send
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.common.InputImage
import com.openbotalt.data.Agent
import com.openbotalt.data.ApiClient
import com.openbotalt.data.ChatMessage
import com.openbotalt.data.HarnessInfo
import com.openbotalt.stt.AlwaysOnSttService
import com.openbotalt.stt.ModelDownloadState
import com.openbotalt.stt.ModelDownloader
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import android.content.Context
import android.media.MediaPlayer
import java.io.File

/** Play WAV bytes (daemon TTS) via MediaPlayer; errors go to [onError]. */
private fun playWavBytes(ctx: Context, bytes: ByteArray, onError: (String) -> Unit) {
    try {
        val f = File(ctx.cacheDir, "openbot-speak.wav")
        f.writeBytes(bytes)
        val mp = MediaPlayer()
        mp.setDataSource(f.absolutePath)
        mp.prepare()
        mp.setOnCompletionListener { it.release() }
        mp.setOnErrorListener { p, _, _ -> runCatching { p.release() }; onError("audio playback failed"); true }
        mp.start()
    } catch (t: Throwable) {
        onError(t.message ?: "playback failed")
    }
}

@Composable
fun PairScreen(
    initialUrl: String,
    initialCode: String = "",
    onPaired: (token: String, url: String) -> Unit,
) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var url by remember { mutableStateOf(initialUrl) }
    var code by remember { mutableStateOf(initialCode) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var scanning by remember { mutableStateOf(false) }
    val camPerm = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) scanning = true else error = "Camera permission denied"
    }
    val previewView = remember { PreviewView(ctx) }
    val barcodeScanner = remember { BarcodeScanning.getClient() }

    fun connect(u: String, c: String) {
        if (u.isBlank() || c.isBlank()) { error = "Enter server URL and pairing code (shown on desktop)"; return }
        busy = true; error = null
        scope.launch {
            val client = ApiClient(u.trimEnd('/'), "")
            val res = client.pair(c.trim())
            busy = false
            res.onSuccess { pr ->
                ModelDownloader.enqueueAutoDownload(ctx)
                onPaired(pr.token, u.trimEnd('/'))
            }.onFailure { error = it.message }
        }
    }

    Column(Modifier.fillMaxSize().padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Spacer(Modifier.height(24.dp))
        BloubBot(Modifier.size(110.dp), shape = "cercle", expressionId = "attentif", colorHex = "#3b93f0", mood = BotMood.IDLE)
        Text("OpenBot Alt", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold)
        Text(
            "Pair with your computer. Use the server URL from the desktop (Cloudflare or Tailscale) " +
                "and the 6-digit code, or scan the QR payload.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (initialCode.isNotBlank()) {
            Text(
                "Opened from a desktop pairing link — check the server URL and code below, then tap Connect to pair this device.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary,
            )
        }
        OutlinedTextField(url, { url = it }, label = { Text("Server URL") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
        OutlinedTextField(code, { code = it }, label = { Text("Pairing code") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
        Button(onClick = { connect(url, code) }, enabled = !busy, modifier = Modifier.fillMaxWidth()) {
            if (busy) CircularProgressIndicator(Modifier.size(18.dp))
            Text(" Connect")
        }
        OutlinedButton(
            onClick = { camPerm.launch(Manifest.permission.CAMERA) },
            modifier = Modifier.fillMaxWidth(),
        ) { Text("Scan pairing QR") }
        if (scanning) {
            AndroidView(factory = { previewView }, modifier = Modifier.fillMaxWidth().height(280.dp))
            val lifecycleOwner = LocalLifecycleOwner.current
            androidx.compose.runtime.DisposableEffect(scanning) {
                val providerFuture = ProcessCameraProvider.getInstance(ctx)
                providerFuture.addListener({
                    runCatching {
                        val provider = providerFuture.get()
                        val preview = Preview.Builder().build().also { it.setSurfaceProvider(previewView.surfaceProvider) }
                        val analysis = ImageAnalysis.Builder()
                            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                            .build()
                        analysis.setAnalyzer(ContextCompat.getMainExecutor(ctx)) { proxy ->
                            val media = proxy.image
                            if (media != null) {
                                val img = InputImage.fromMediaImage(media, proxy.imageInfo.rotationDegrees)
                                barcodeScanner.process(img)
                                    .addOnSuccessListener { barcodes ->
                                        val raw = barcodes.firstOrNull()?.rawValue.orEmpty()
                                        if (raw.isNotEmpty()) {
                                            val parts = raw.substringAfter("?", "").split("&").associate {
                                                val kv = it.split("=", limit = 2)
                                                kv.getOrElse(0) { "" } to java.net.URLDecoder.decode(kv.getOrElse(1) { "" }, "UTF-8")
                                            }
                                            parts["url"]?.let { url = it }
                                            val c = parts["code"]
                                            scanning = false
                                            if (c != null) { code = c; connect(url, c) }
                                        }
                                    }
                                    .addOnCompleteListener { proxy.close() }
                            } else proxy.close()
                        }
                        provider.unbindAll()
                        provider.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
                    }
                }, ContextCompat.getMainExecutor(ctx))
                onDispose { runCatching { providerFuture.get().unbindAll() } }
            }
            OutlinedButton(onClick = { scanning = false }, modifier = Modifier.fillMaxWidth()) { Text("Cancel scan") }
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        val dl = ModelDownloadState.progress.collectAsState().value
        val dlDone = ModelDownloadState.done.collectAsState().value
        if (!dlDone && dl > 0f) {
            Text("STT model (Cohere Nano, local) downloading… ${(dl * 100).toInt()}%")
            LinearProgressIndicator(progress = { dl }, modifier = Modifier.fillMaxWidth())
        }
    }
}

@Composable
fun AgentsScreen(
    client: ApiClient,
    onOpenAgent: (Agent) -> Unit,
    onConfigureStt: () -> Unit,
    onDisconnect: () -> Unit = {},
) {
    val ctx = LocalContext.current
    var agents by remember { mutableStateOf<List<Agent>>(emptyList()) }
    var harnesses by remember { mutableStateOf<List<HarnessInfo>>(emptyList()) }
    var error by remember { mutableStateOf<String?>(null) }
    var showCreate by remember { mutableStateOf(false) }
    var newName by remember { mutableStateOf("") }
    var newModel by remember { mutableStateOf("") }
    var newHarness by remember { mutableStateOf("opencode") }
    val scope = rememberCoroutineScope()
    // Switch reflects the SERVICE's real state (was local remember state that
    // showed ON even when permission was denied / service never started).
    val serviceListening by AlwaysOnSttService.listening.collectAsState()
    val serviceError by AlwaysOnSttService.error.collectAsState()
    val notifPermLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { }
    val permLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) {
            AlwaysOnSttService.start(ctx)
            if (android.os.Build.VERSION.SDK_INT >= 33) {
                notifPermLauncher.launch(android.Manifest.permission.POST_NOTIFICATIONS)
            }
        }
    }

    LaunchedEffect(client) {
        while (true) {
            client.agents().onSuccess { agents = it }.onFailure { error = it.message }
            client.harnesses().onSuccess { harnesses = it }
            delay(3000)
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("OpenBot Alt") },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
            )
        },
    ) { pad ->
        Column(Modifier.fillMaxSize().padding(pad).padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Always-on local STT (clean mode)", Modifier.weight(1f))
                Switch(serviceListening, { v ->
                    if (v) {
                        permLauncher.launch(Manifest.permission.RECORD_AUDIO)
                        ModelDownloader.enqueueAutoDownload(ctx)
                    } else AlwaysOnSttService.stop(ctx)
                })
            }
            serviceError?.let {
                Text("Dictation service: $it", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Connected to ${client.baseUrl}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                TextButton(onClick = { AlwaysOnSttService.stop(ctx); onDisconnect() }) { Text("Unpair") }
            }
            val dlProgress = ModelDownloadState.progress.collectAsState().value
            val dlDone = ModelDownloadState.done.collectAsState().value
            if (!dlDone) {
                Text("Cohere Transcribe Nano model: ${if (dlProgress > 0) "${(dlProgress * 100).toInt()}%" else "queued"}", style = MaterialTheme.typography.bodySmall)
                LinearProgressIndicator(progress = { dlProgress.coerceAtLeast(0.02f) }, modifier = Modifier.fillMaxWidth())
            }
            Text("Agents", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.weight(1f)) {
                items(agents, key = { it.id.ifEmpty { it.name } }) { a ->
                    val seeded = remember(a.avatarSeed, a.avatarColor, a.avatarHue, a.avatarShape, a.avatarExpression) {
                        seededProfile(a.avatarSeed.ifEmpty { a.id }, a.avatarHue, a.avatarColor)
                    }
                    Card(
                        modifier = Modifier.fillMaxWidth().clickable { onOpenAgent(a) },
                        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
                    ) {
                        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                            BloubBot(
                                Modifier.size(52.dp),
                                shape = a.avatarShape.ifEmpty { seeded.shape },
                                expressionId = a.avatarExpression.ifEmpty { seeded.expression },
                                colorHex = a.avatarColor ?: seeded.colorHex,
                                mood = BotMood.IDLE,
                                cutoutColor = MaterialTheme.colorScheme.surfaceVariant,
                            )
                            Spacer(Modifier.width(10.dp))
                            Column {
                                Text(a.name, fontWeight = FontWeight.SemiBold)
                                Text("${a.harness} · ${a.model}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Spacer(Modifier.weight(1f))
                            var paused by remember(a.id) { mutableStateOf(false) }
                            TextButton(onClick = {
                                paused = !paused
                                scope.launch { client.pauseAgent(a.id, paused).onFailure { error = it.message } }
                            }) { Text(if (paused) "Resume" else "Pause", style = MaterialTheme.typography.labelMedium) }
                            TextButton(onClick = {
                                scope.launch { client.stopAgent(a.id).onFailure { error = it.message } }
                            }) { Text("Stop", style = MaterialTheme.typography.labelMedium) }
                        }
                    }
                }
            }
            if (showCreate) {
                OutlinedTextField(newName, { newName = it }, label = { Text("Agent name") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
                OutlinedTextField(newModel, { newModel = it }, label = { Text("Model (blank = harness default)") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    harnesses.filter { it.installed }.take(6).forEach { h ->
                        OutlinedButton(onClick = { newHarness = h.id }) { Text(h.id) }
                    }
                    if (harnesses.none { it.installed }) Text("No installed harness yet — install on desktop first", style = MaterialTheme.typography.bodySmall)
                }
                Button(onClick = {
                    scope.launch {
                        val seeded = seededProfile("agent-${newName.hashCode()}")
                        val created = client.createAgent(
                            Agent(name = newName.ifBlank { "Buddy" }, harness = newHarness, model = newModel.trim(), avatarSeed = "agent-${newName.hashCode()}",
                                avatarColor = seeded.colorHex, avatarShape = seeded.shape, avatarExpression = seeded.expression)
                        )
                        created.onSuccess { showCreate = false; onOpenAgent(it) }.onFailure { error = it.message }
                    }
                }, modifier = Modifier.fillMaxWidth()) { Text("Create agent ($newHarness)") }
            }
            Button(onClick = { showCreate = !showCreate }, modifier = Modifier.fillMaxWidth()) {
                Icon(Icons.Filled.Add, contentDescription = null); Text(" New agent")
            }
            Text("Notch preview uses the same Bloub bot as desktop. Pairing token stays on this device.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
fun ChatScreen(
    client: ApiClient,
    agent: Agent,
    onBack: () -> Unit,
) {
    val ctx = LocalContext.current
    var messages by remember(agent.id) { mutableStateOf<List<ChatMessage>>(emptyList()) }
    var draft by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var dictMode by remember { mutableStateOf(DictationMode.IDLE) }
    var heldText by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    val level by AlwaysOnSttService.level.collectAsState()
    val serviceError by AlwaysOnSttService.error.collectAsState()
    var pendingHold by remember { mutableStateOf(false) }
    val permLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) {
            AlwaysOnSttService.start(ctx)
            if (pendingHold) { pendingHold = false; dictMode = DictationMode.HOLDING; heldText = "" }
        } else {
            pendingHold = false
            error = "Microphone permission denied — dictation unavailable"
        }
    }

    LaunchedEffect(agent.id) {
        while (true) {
            client.messages(agent.id).onSuccess { messages = it }.onFailure { error = it.message }
            delay(1800)
        }
    }
    LaunchedEffect(Unit) {
        AlwaysOnSttService.transcripts.collect { text ->
            when (dictMode) {
                DictationMode.LOCKED -> draft = (draft + " " + text).trim()
                DictationMode.HOLDING -> heldText = (heldText + " " + text).trim() // invisible until release (spec)
                DictationMode.IDLE -> Unit
            }
        }
    }

    val seeded = remember(agent) { seededProfile(agent.avatarSeed.ifEmpty { agent.id }, agent.avatarHue, agent.avatarColor) }
    val mood = rememberBotMood(messages)
    val dark = true // app theme is dark v1

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        BloubBot(
                            Modifier.size(40.dp),
                            shape = agent.avatarShape.ifEmpty { seeded.shape },
                            expressionId = agent.avatarExpression.ifEmpty { seeded.expression },
                            colorHex = agent.avatarColor ?: seeded.colorHex,
                            mood = if (dictMode != DictationMode.IDLE) BotMood.LISTENING else mood,
                            cutoutColor = MaterialTheme.colorScheme.surface,
                        )
                        Spacer(Modifier.width(8.dp))
                        Column {
                            Text(agent.name, fontWeight = FontWeight.Bold)
                            Text("${agent.harness} · ${agent.model.ifBlank { "default model" }}", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                },
                navigationIcon = { IconButton(onClick = onBack) { Text("‹", style = MaterialTheme.typography.headlineSmall) } },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
            )
        },
    ) { pad ->
        Column(Modifier.fillMaxSize().padding(pad)) {
            error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(12.dp)) }
            LazyColumn(Modifier.weight(1f).padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(messages, key = { it.id }) { m ->
                    val isUser = m.role == "user"
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = if (isUser) Arrangement.End else Arrangement.Start) {
                        Card(
                            colors = CardDefaults.cardColors(
                                containerColor = if (isUser) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceVariant
                            ),
                            shape = RoundedCornerShape(16.dp),
                            modifier = Modifier.fillMaxWidth(0.85f),
                        ) {
                            Column(Modifier.padding(10.dp)) {
                                Text(
                                    m.role + when (m.status) { "pending" -> " · queued"; "running" -> " · running"; "failed" -> " · failed"; else -> "" },
                                    style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                Text(m.text)
                                if (!isUser) {
                                    TextButton(onClick = {
                                        scope.launch {
                                            client.speak(m.text)
                                                .onSuccess { bytes -> playWavBytes(ctx, bytes) { msg -> error = msg } }
                                                .onFailure { error = "TTS: ${it.message}" }
                                        }
                                    }) { Text("Listen", style = MaterialTheme.typography.labelMedium) }
                                }
                            }
                        }
                    }
                }
            }
            serviceError?.let {
                if (dictMode != DictationMode.IDLE) {
                    Text("Dictation service: $it", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 12.dp))
                }
            }
            if (dictMode != DictationMode.IDLE) {
                DictationBar(
                    mode = dictMode, rawLevel = level, dark = dark,
                    onCancel = { dictMode = DictationMode.IDLE; heldText = ""; AlwaysOnSttService.stop(ctx) },
                    onStop = {
                        dictMode = DictationMode.IDLE
                        if (heldText.isNotBlank()) draft = (draft + " " + heldText).trim()
                        heldText = ""
                    },
                    onSend = {
                        val text = (draft + " " + heldText).trim()
                        dictMode = DictationMode.IDLE; heldText = ""
                        // Sending ends dictation: stop the service so the mic
                        // doesn't stay hot in IDLE dropping transcripts.
                        AlwaysOnSttService.stop(ctx)
                        if (text.isNotBlank()) scope.launch { client.send(agent.id, text).onFailure { error = it.message }; draft = "" }
                    },
                )
            }
            Row(Modifier.fillMaxWidth().padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(
                    draft, { draft = it },
                    placeholder = { Text("Message ${agent.name}…") },
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(6.dp))
                MicHoldButton(
                    mode = dictMode, rawLevel = level,
                    onPressBegin = {
                        if (ContextCompat.checkSelfPermission(ctx, Manifest.permission.RECORD_AUDIO) == android.content.pm.PackageManager.PERMISSION_GRANTED) {
                            AlwaysOnSttService.start(ctx)
                            dictMode = DictationMode.HOLDING; heldText = ""
                        } else {
                            // Permission first: starting the mic FGS before the grant
                            // throws/starts dead on API 31+. The launcher callback
                            // begins the hold once granted.
                            pendingHold = true
                            permLauncher.launch(Manifest.permission.RECORD_AUDIO)
                        }
                    },
                    onPressEnd = { lock, cancel, tap ->
                        when {
                            cancel -> { dictMode = DictationMode.IDLE; heldText = ""; AlwaysOnSttService.stop(ctx) }
                            lock || tap -> dictMode = DictationMode.LOCKED // tap-to-lock: transcripts stream to draft
                            else -> {
                                // release: stop-and-send held text; service stops either way
                                val text = heldText.trim()
                                dictMode = DictationMode.IDLE; heldText = ""
                                AlwaysOnSttService.stop(ctx)
                                if (text.isNotBlank()) scope.launch { client.send(agent.id, text).onFailure { error = it.message } }
                            }
                        }
                    },
                )
                Spacer(Modifier.width(4.dp))
                IconButton(onClick = {
                    val text = draft.trim(); if (text.isEmpty()) return@IconButton
                    scope.launch { client.send(agent.id, text).onFailure { error = it.message }; draft = "" }
                }) { Icon(Icons.Filled.Send, contentDescription = "Send") }
            }
        }
    }
}
