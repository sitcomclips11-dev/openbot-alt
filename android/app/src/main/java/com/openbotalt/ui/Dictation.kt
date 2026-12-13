package com.openbotalt.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.Send
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameMillis
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.sin

/**
 * DotScope — LED dot-matrix oscilloscope port of opencode-android
 * (DotScopeSimulation): two braided traces (agent = user × 0.85, dictation
 * forces agent colours := yours), level smoothing τ .035/.095, reservoir/
 * energy, carrier phase, envelope τ .022/.15, grid pitch 3.5dp, unlit alpha
 * .06 dark / .075 light, dot radius (.25+.17·P^.6)·pitch, brightness P² core.
 * Pearl palettes: dark #DBD4C4→#FAF5EB, light #9E8766→#786142.
 */
class DotScopeSim {
    var level = 0f; private set
    var energy = 0f; private set
    var envelope = 0f; private set
    private var reservoir = 0f
    private var carrier = 0.0
    private var t = 0.0
    private var quietS = 0.0

    fun step(raw: Float, dt: Float): Boolean {
        val h = dt.coerceIn(0f, 0.1f)
        t += h
        val tau = if (raw > level) 0.035f else 0.095f
        level += (raw - level) * (1 - exp(-h / tau))
        reservoir += (1.75f * level * level - reservoir / 1.8f) * h
        energy = 1 - exp(-1.45f * reservoir)
        carrier += h * energy * (0.14 + 0.22 * energy) * PI * 0.5
        val etau = if (level > envelope) 0.022f else 0.15f
        envelope += (level - envelope) * (1 - exp(-h / etau))
        if (level <= 0.02f) quietS += h else quietS = 0.0
        if (quietS > 1.5) return ((t * 60).toLong() % 2L) == 0L
        return true
    }

    fun traceY(x: Float, which: Float): Float {
        val delay = x * 0.7
        val tt = t - delay
        val freqs = doubleArrayOf(3.3, 5.7, 9.1, 13.7)
        val speeds = doubleArrayOf(0.8, 1.25, 1.85, 2.6)
        val amps = doubleArrayOf(0.55, 0.42, 0.3, 0.2)
        val amp = envelope * if (which > 0.5f) 0.85f else 1f
        var y = 0.0
        for (g in 0..3) {
            val ph = tt * speeds[g] * PI * 0.5 + carrier + g * 1.7 + which * PI
            y += amps[g] * sin(x * freqs[g] * PI * 0.32 + ph)
        }
        y *= amp
        val rest = sin(x * 2.2 * PI * 2 + carrier + which * PI) * 0.08 * (1 - amp)
        return (y + rest).toFloat()
    }
}

@Composable
fun DotScope(
    modifier: Modifier = Modifier,
    rawLevel: Float,
    dark: Boolean = true,
    sim: DotScopeSim = remember { DotScopeSim() },
) {
    var frame by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(Unit) {
        while (true) {
            withFrameMillis { frame += 1f / 60f }
        }
    }
    val density = LocalDensity.current
    val pitchPx = with(density) { 3.5.dp.toPx() }
    val youBase = if (dark) Color(0xFFDBD4C4) else Color(0xFF9E8766)
    val youCore = if (dark) Color(0xFFFAF5EB) else Color(0xFF786142)
    val unlitAlpha = if (dark) 0.06f else 0.075f
    Canvas(modifier = modifier) {
        val draw = sim.step(rawLevel, 1f / 60f)
        if (!draw) return@Canvas
        val cols = (size.width / pitchPx).toInt().coerceAtLeast(8)
        var rows = (size.height / pitchPx).toInt().coerceAtLeast(5)
        if (rows % 2 == 0) rows++
        val cy = size.height / 2f
        for (c in 0 until cols) {
            val xNorm = c / cols.toFloat()
            val px = (c + 0.5f) * pitchPx
            val yUser = cy + sim.traceY(xNorm, 0f) * size.height * 0.36f
            val yAgent = cy + sim.traceY(xNorm, 1f) * size.height * 0.36f
            for (r in 0 until rows) {
                val py = if (rows > 1) r / (rows - 1).toFloat() * size.height else cy
                fun bright(traceY: Float): Float {
                    val d = kotlin.math.abs(py - traceY) / pitchPx
                    val g = exp(-d * d * 1.8f)
                    return (g * (0.35f + sim.energy * 0.65f)).coerceIn(0f, 1f)
                }
                val pu = bright(yUser); val pa = bright(yAgent)
                val p = maxOf(pu, pa * 0.9f)
                val radius = (0.25f + 0.17f * p.powFloat(0.6f)) * pitchPx * (0.7f + p * 0.6f)
                val col = mixColor(youBase, youCore, (p * p).coerceIn(0f, 1f))
                val a = if (p < 0.04f) unlitAlpha else (0.15f + 0.85f * p)
                drawCircle(color = col.copy(alpha = a), radius = radius.coerceAtLeast(0.5f), center = Offset(px, py))
            }
        }
    }
}

private fun Float.powFloat(p: Float): Float = java.lang.Math.pow(this.toDouble(), p.toDouble()).toFloat()

enum class DictationMode { IDLE, HOLDING, LOCKED }

/**
 * Dictation bar + hold layer (opencode-android specs):
 * scope bar × · DotScope · Stop ■ · Send ↑ (34dp circles, 48dp targets,
 * 400ms tap-guard after lock); hold circle 34→68dp after 90ms guides timer,
 * swell (18/s up, 6/s down, scale ×(1+swell·0.1)); lock target 38dp at
 * mic-centre −83dp; chevron at −49dp; gestures: tap<0.3s/<10dp locks,
 * slide up 56dp arms lock, left 96dp arms cancel (hysteresis 9dp).
 */
@Composable
fun DictationBar(
    mode: DictationMode,
    rawLevel: Float,
    dark: Boolean,
    modifier: Modifier = Modifier,
    onCancel: () -> Unit,
    onStop: () -> Unit,
    onSend: () -> Unit,
) {
    Row(
        modifier = modifier.padding(horizontal = 6.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CircleButton(size = 34, bg = MaterialTheme.colorScheme.surfaceVariant, onClick = onCancel) {
            Icon(Icons.Filled.Close, contentDescription = "Cancel dictation", tint = MaterialTheme.colorScheme.onSurface, modifier = Modifier.size(18.dp))
        }
        Spacer(Modifier.width(6.dp))
        DotScope(
            modifier = Modifier.weight(1f).height(44.dp),
            rawLevel = rawLevel, dark = dark,
        )
        Spacer(Modifier.width(6.dp))
        CircleButton(size = 34, bg = MaterialTheme.colorScheme.surfaceVariant, onClick = onStop) {
            Icon(Icons.Filled.Stop, contentDescription = "Stop", tint = MaterialTheme.colorScheme.onSurface, modifier = Modifier.size(12.dp))
        }
        Spacer(Modifier.width(4.dp))
        CircleButton(
            size = 34,
            bg = if (dark) Color(0xFFDBDBDB) else Color(0xFF242424),
            onClick = onSend,
        ) {
            Icon(Icons.Filled.Send, contentDescription = "Send", tint = if (dark) Color(0xFF242424) else Color(0xFFDBDBDB), modifier = Modifier.size(18.dp))
        }
    }
}

@Composable
private fun CircleButton(size: Int, bg: Color, onClick: () -> Unit, content: @Composable () -> Unit) {
    Box(
        modifier = Modifier.size(size.dp).background(bg, CircleShape).clickable { onClick() },
        contentAlignment = Alignment.Center,
    ) { content() }
}

/** Mic hold button with the hold-layer visuals (growing circle + lock target + chevron). */
@Composable
fun MicHoldButton(
    mode: DictationMode,
    rawLevel: Float,
    onPressBegin: () -> Unit,
    onPressEnd: (lock: Boolean, cancel: Boolean, tap: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    var swell by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(rawLevel, mode) {
        if (mode == DictationMode.HOLDING) {
            val rate = if (rawLevel > swell) 18f else 6f
            swell += (rawLevel - swell) * minOf(1f, rate * (1f / 60f))
        }
    }
    var guides by remember { mutableStateOf(false) }
    var dragX by remember { mutableFloatStateOf(0f) }
    var dragY by remember { mutableFloatStateOf(0f) }
    val density = LocalDensity.current
    Box(modifier = modifier, contentAlignment = Alignment.Center) {
        // guides: lock target 83dp above mic centre + chevron 49dp above
        if (guides && mode == DictationMode.HOLDING) {
            val lockArmed = dragY <= with(density) { -56.dp.toPx() }
            Box(
                modifier = Modifier.offset(y = (-83).dp).size(38.dp)
                    .background(if (lockArmed) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.surfaceVariant, CircleShape),
                contentAlignment = Alignment.Center,
            ) {
                Text("lock", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.surface)
            }
            Text(
                "⌃",
                modifier = Modifier.offset(y = (-49).dp).alpha(1f - minOf(1f, -dragY / with(density) { 56.dp.toPx() })),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        val dia = if (mode == DictationMode.HOLDING || mode == DictationMode.LOCKED) 68f else 34f
        val scale = 1f + swell * 0.1f
        Box(
            modifier = Modifier
                .size((dia * scale).dp)
                .background(
                    if (mode == DictationMode.HOLDING || mode == DictationMode.LOCKED) MaterialTheme.colorScheme.onSurface
                    else MaterialTheme.colorScheme.surfaceVariant,
                    CircleShape,
                )
                .pointerInput(mode) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        onPressBegin()
                        guides = false
                        dragX = 0f; dragY = 0f
                        val t0 = System.nanoTime()
                        var maxTravel = 0f
                        // 90ms guides timer equivalent: checked on release/move timestamps below
                        var cancelled = false
                        while (true) {
                            val ev = awaitPointerEvent()
                            val change = ev.changes.firstOrNull() ?: break
                            if (!change.pressed) break
                            dragX = change.position.x - down.position.x
                            dragY = change.position.y - down.position.y
                            maxTravel = maxOf(maxTravel, kotlin.math.sqrt(dragX * dragX + dragY * dragY))
                            if (System.nanoTime() - t0 > 90_000_000) guides = true
                        }
                        val durMs = (System.nanoTime() - t0) / 1_000_000
                        val lockPx = 56.dp.toPx(); val cancelPx = 96.dp.toPx()
                        val lock = dragY <= -lockPx && -dragY / lockPx >= -dragX / cancelPx
                        val cancel = dragX <= -cancelPx && -dragX / cancelPx > -dragY / lockPx
                        val tap = durMs < 300 && maxTravel < 10.dp.toPx()
                        guides = false
                        onPressEnd(lock || tap, cancel && !tap, tap && !cancelled)
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                Icons.Filled.Mic, contentDescription = "Hold to dictate",
                tint = if (mode == DictationMode.HOLDING || mode == DictationMode.LOCKED) MaterialTheme.colorScheme.surface
                else MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.size(if (mode == DictationMode.IDLE) 18.dp else 26.dp),
            )
        }
    }
}
