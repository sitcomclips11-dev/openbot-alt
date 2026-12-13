package com.openbotalt.ui

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.translate
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.math.pow
import androidx.compose.runtime.withFrameMillis

/**
 * Bloub bot — Kotlin port of the same numbers as crates/ob-core/src/bloub.rs
 * (from @norbert_bodziony/bloub 0.7.0, MIT — see NOTICE).
 * Radial-profile silhouette (64 samples) morphed per state, spherical-gaze
 * capsule eyes (mask cut-outs in the original; here filled with the page
 * background colour for the identical cut-out look), layered radial
 * gradients + specular for the 3D plush volume. No flat shapes.
 */

private const val TAU = (PI * 2).toDouble()
private const val EYE_SPLIT = 15.46
private const val EYE_W = 0.186
private const val EYE_H = 0.412

private fun clamp(v: Double, lo: Double = 0.0, hi: Double = 1.0) = v.coerceIn(lo, hi)
private fun lerp(a: Double, b: Double, t: Double) = a + (b - a) * t

// ----- silhouette generators (bloub skins.ts) -----
private fun angles() = List(64) { it / 64.0 * TAU }

private fun profileFromPolygon(poly: List<Pair<Double, Double>>, cx: Double, cy: Double): DoubleArray {
    val out = DoubleArray(64)
    val ang = angles()
    for (k in 0 until 64) {
        val dx = cos(ang[k]); val dy = sin(ang[k])
        var best = 0.0
        for (i in poly.indices) {
            val a = poly[i]; val b = poly[(i + 1) % poly.size]
            val ex = b.first - a.first; val ey = b.second - a.second
            val den = dx * ey - dy * ex
            if (kotlin.math.abs(den) < 1e-9) continue
            val px = a.first - cx; val py = a.second - cy
            val t = (px * ey - py * ex) / den
            val u = (px * dy - py * dx) / den
            if (t > best && u in 0.0..1.0) best = t
        }
        out[k] = best
    }
    return out
}

private fun hullOfCircles(x1: Double, y1: Double, r1: Double, x2: Double, y2: Double, r2v: Double, steps: Int = 96): List<Pair<Double, Double>> {
    val dx = x2 - x1; val dy = y2 - y1
    val dist = sqrt(dx * dx + dy * dy).coerceAtLeast(1e-6)
    val base = kotlin.math.atan2(dy, dx)
    val spread = kotlin.math.acos(((r1 - r2v) / dist).coerceIn(-1.0, 1.0))
    val pts = mutableListOf<Pair<Double, Double>>()
    for (i in 0..steps / 2) {
        val a = base + spread + ((TAU - 2 * spread) * i) / (steps / 2.0)
        pts += (x1 + cos(a) * r1) to (y1 + sin(a) * r1)
    }
    for (i in 0..steps / 2) {
        val a = base - spread + ((2 * spread) * i) / (steps / 2.0)
        pts += (x2 + cos(a) * r2v) to (y2 + sin(a) * r2v)
    }
    return pts
}

private fun unionOfCircles(circles: List<Triple<Double, Double, Double>>): DoubleArray {
    val out = DoubleArray(64); val ang = angles()
    for (i in 0 until 64) {
        val dx = cos(ang[i]); val dy = sin(ang[i])
        var best = 0.0
        for ((cx, cy, r) in circles) {
            val b = dx * cx + dy * cy
            val disc = b * b - (cx * cx + cy * cy - r * r)
            if (disc < 0) continue
            val t = b + sqrt(disc)
            if (t > best) best = t
        }
        out[i] = best
    }
    return out
}

private fun roundedPolygon(verts: List<Pair<Double, Double>>, rc: Double, arcSteps: Int = 10): List<Pair<Double, Double>> {
    fun normal(a: Pair<Double, Double>, b: Pair<Double, Double>): Double {
        val dx = b.first - a.first; val dy = b.second - a.second
        val len = sqrt(dx * dx + dy * dy).coerceAtLeast(1.0)
        return kotlin.math.atan2(-dx / len, dy / len)
    }
    val out = mutableListOf<Pair<Double, Double>>()
    val n = verts.size
    for (i in 0 until n) {
        val prev = verts[(i + n - 1) % n]; val cur = verts[i]; val next = verts[(i + 1) % n]
        val a0 = normal(prev, cur); val a1 = normal(cur, next)
        var d = a1 - a0
        while (d > PI) d -= TAU
        while (d < -PI) d += TAU
        for (k in 0..arcSteps) {
            val a = a0 + (d * k) / arcSteps
            out += (cur.first + cos(a) * rc) to (cur.second + sin(a) * rc)
        }
    }
    return out
}

private fun regularPolygon(sides: Int, radius: Double, rc: Double, rotDeg: Double): DoubleArray {
    val rot = rotDeg * PI / 180
    val verts = (0 until sides).map { i ->
        val a = rot + i / sides.toDouble() * TAU
        (cos(a) * (radius - rc)) to (sin(a) * (radius - rc))
    }
    return profileFromPolygon(roundedPolygon(verts, rc), 0.0, 0.0)
}

private fun superellipse(n: Double): DoubleArray {
    val ang = angles()
    return DoubleArray(64) { i ->
        val c = kotlin.math.abs(cos(ang[i])).pow(n)
        val s = kotlin.math.abs(sin(ang[i])).pow(n)
        (c + s).pow(-1.0 / n)
    }
}


private fun normalize(radii: DoubleArray, max: Double): DoubleArray {
    val peak = radii.max()
    if (peak <= 0) return radii
    val k = max / peak
    return DoubleArray(radii.size) { radii[it] * k }
}

private fun rectangle(x0: Double, y0: Double, x1: Double, y1: Double) =
    profileFromPolygon(listOf(x0 to y0, x1 to y0, x1 to y1, x0 to y1), 0.0, 0.0)

private fun hem(n: Int, demi: Double, y: Double, r: Double, releve: Double = 0.0) =
    (0 until n).map { i ->
        val t = if (n > 1) i / (n - 1).toDouble() * 2 - 1 else 0.0
        Triple(t * demi, y - releve * t * t, r)
    }

private fun unionProfiles(vararg list: DoubleArray): DoubleArray =
    DoubleArray(64) { i -> list.maxOf { it[i] } }

val BLOUB_SHAPES: Map<String, DoubleArray> by lazy {
    val ang = angles()
    val pebble = normalize(DoubleArray(64) { i -> 1 + 0.075 * cos(2 * ang[i] + 0.5) + 0.035 * cos(3 * ang[i] + 2.1) }, 1.02)
    val cloud = normalize(unionOfCircles(listOf(
        Triple(-0.44, 0.2, 0.54), Triple(0.46, 0.2, 0.5), Triple(0.02, 0.3, 0.6),
        Triple(-0.24, -0.3, 0.48), Triple(0.3, -0.24, 0.44))), 1.02)
    val droplet = normalize(profileFromPolygon(hullOfCircles(0.0, 0.28, 0.66, 0.0, -0.96, 0.05), 0.0, 0.0), 1.04)
    val ghost = normalize(unionProfiles(
        unionOfCircles(listOf(Triple(0.0, -0.12, 0.8))),
        rectangle(-0.8, -0.12, 0.8, 0.62),
        unionOfCircles(hem(3, 0.54, 0.66, 0.27))), 1.1)
    val jellyPoly = (0..40).map { i ->
        val a = PI + i / 40.0 * PI
        (cos(a) * 0.9) to (sin(a) * 0.86 + 0.18)
    }
    val jellyfish = normalize(unionProfiles(
        profileFromPolygon(jellyPoly, 0.0, 0.0),
        rectangle(-0.9, 0.0, 0.9, 0.3),
        unionOfCircles(hem(6, 0.72, 0.38, 0.17, 0.08))), 1.1)
    val octopus = normalize(unionProfiles(
        unionOfCircles(listOf(Triple(0.0, -0.18, 0.78))),
        rectangle(-0.66, -0.1, 0.66, 0.5),
        unionOfCircles(hem(4, 0.78, 0.6, 0.22, 0.16))), 1.1)
    val capsule = profileFromPolygon(hullOfCircles(-0.42, 0.0, 0.62, 0.42, 0.0, 0.62), 0.0, 0.0)
    mapOf(
        "cercle" to DoubleArray(64) { 1.0 },
        "galet" to pebble,
        "squircle" to normalize(superellipse(4.2), 1.15),
        "capsule" to capsule,
        "triangle" to regularPolygon(3, 1.12, 0.34, -90.0),
        "hexagone" to regularPolygon(6, 1.04, 0.26, 0.0),
        "nuage" to cloud,
        "goutte" to droplet,
        "carre" to regularPolygon(4, 1.2, 0.24, 45.0),
        "losange" to regularPolygon(4, 1.14, 0.3, -90.0),
        "pentagone" to regularPolygon(5, 1.08, 0.28, -90.0),
        "fantome" to ghost,
        "meduse" to jellyfish,
        "poulpe" to octopus,
    )
}

val BLOUB_COLORS = mapOf(
    "encre" to "#0a0a0c", "brun" to "#8b5e3c", "rouge" to "#e8483f", "orange" to "#f08a24",
    "ambre" to "#f0b429", "vert" to "#3ecf8e", "turquoise" to "#2fbfa0", "bleu" to "#3b93f0",
    "violet" to "#8b5cf6", "rose" to "#e152b0", "gris" to "#a3a3a3", "creme" to "#f1efe9",
)

fun parseHexColor(hex: String): Color {
    val h = hex.trimStart('#')
    val v = h.toLongOrNull(16) ?: 0x0a0a0c
    return Color(
        ((v shr 16) and 0xFF).toInt() / 255f,
        ((v shr 8) and 0xFF).toInt() / 255f,
        (v and 0xFF).toInt() / 255f,
    )
}

fun mixColor(c: Color, other: Color, t: Float): Color = Color(
    c.red + (other.red - c.red) * t,
    c.green + (other.green - c.green) * t,
    c.blue + (other.blue - c.blue) * t,
    c.alpha,
)

data class EyeCfg(val w: Double, val h: Double, val open: Double = 1.0, val tilt: Double = 0.0)
data class Gaze(val yaw: Double, val pitch: Double, val roll: Double)
val REST_GAZE = Gaze(28.49, 28.62, -13.0)

private fun pair(w: Double, h: Double) = listOf(EyeCfg(w, h), EyeCfg(w, h))
private fun pairTilt(w: Double, h: Double, tilt: Double, open: Double = 1.0) =
    listOf(EyeCfg(w, h, open, tilt), EyeCfg(w, h, open, -tilt))

data class BotExpression(val gaze: Gaze, val split: Double, val eyes: List<EyeCfg>)

fun botExpression(id: String): BotExpression = when (id) {
    "attentif" -> BotExpression(Gaze(4.0, 5.0, -4.0), 16.0, pair(0.21, 0.44))
    "surpris" -> BotExpression(Gaze(3.0, -3.0, 0.0), 19.0, pair(0.45, 0.47))
    "excite" -> BotExpression(Gaze(6.0, -14.0, 0.0), 19.5, pairTilt(0.4, 0.56, -10.0))
    "heureux" -> BotExpression(Gaze(5.0, 9.0, 0.0), 17.0, pairTilt(0.27, 0.17, 14.0))
    "hilare" -> BotExpression(Gaze(4.0, 14.0, 0.0), 18.0, pairTilt(0.34, 0.13, 20.0))
    "colere" -> BotExpression(Gaze(3.0, 7.0, 0.0), 17.0, pairTilt(0.34, 0.15, 30.0))
    "triste" -> BotExpression(Gaze(3.0, -13.0, 0.0), 16.0, pairTilt(0.22, 0.4, -28.0))
    "effraye" -> BotExpression(Gaze(2.0, -20.0, 0.0), 20.5, pair(0.4, 0.6))
    "mefiant" -> BotExpression(Gaze(12.0, 6.0, -6.0), 16.0, listOf(EyeCfg(0.21, 0.4), EyeCfg(0.22, 0.15)))
    "confus" -> BotExpression(Gaze(-14.0, 3.0, 8.0), 16.5, listOf(EyeCfg(0.2, 0.44, 1.0, -18.0), EyeCfg(0.28, 0.17, 1.0, 14.0)))
    "curieux" -> BotExpression(Gaze(16.0, -9.0, -15.0), 16.5, listOf(EyeCfg(0.24, 0.46, 1.0, -8.0), EyeCfg(0.2, 0.38, 1.0, -8.0)))
    "fier" -> BotExpression(Gaze(5.0, 17.0, 0.0), 17.0, pairTilt(0.3, 0.15, 18.0))
    "timide" -> BotExpression(Gaze(-19.0, -14.0, -7.0), 14.0, pair(0.17, 0.3))
    "blase" -> BotExpression(Gaze(-22.0, 2.0, 0.0), 16.0, pair(0.3, 0.12))
    "somnolent" -> BotExpression(Gaze(6.0, -9.0, -3.0), 16.0, pairTilt(0.2, 0.42, 0.0, 0.42))
    else -> BotExpression(REST_GAZE, EYE_SPLIT, pair(EYE_W, EYE_H)) // neutre
}

private fun mulberry(seedIn: Int): () -> Double {
    var a = seedIn
    return {
        a += 0x6D2B79F5.toInt()
        var t = a
        t = (t xor (t ushr 15)) * (t or 1)
        t = t xor (t + ((t xor (t ushr 7)) * (t or 61)))
        ((t xor (t ushr 14)).toLong() and 0xFFFFFFFFL).toDouble() / 4294967296.0
    }
}

private val BLINKS: List<Double> by lazy {
    val rng = mulberry(0x5EED)
    val out = mutableListOf<Double>()
    var t = 1.4
    while (t < 900) {
        out += t
        t += 1.9 + rng() * 2.7
        if (rng() < 0.18) { out += t; t += 0.24 }
    }
    out
}

private fun loopNoise(t: Double, period: Double, seed: Double): Double {
    val p = (t / period) * TAU
    return 0.55 * sin(p + seed) + 0.3 * sin(2 * p + seed * 1.7 + 1.1) + 0.15 * sin(3 * p + seed * 2.3 + 2.4)
}

class Liveliness(val dYaw: Double, val dPitch: Double, val dRoll: Double, val lid: Double, val driftX: Double, val driftY: Double, val breath: Double)

fun liveliness(t: Double): Liveliness {
    var lid = 1.0
    for (s in BLINKS) {
        if (t < s) break
        val k = (t - s) / 0.18
        if (k in 0.0..1.0) { lid = if (k < 0.45) 1 - k / 0.45 else (k - 0.45) / 0.55; break }
    }
    return Liveliness(
        loopNoise(t, 11.3, 0.4) * 5.5 + loopNoise(t, 3.7, 2.1) * 1.6,
        loopNoise(t, 9.1, 1.3) * 4.2 + loopNoise(t, 4.3, 0.7) * 1.3,
        loopNoise(t, 13.7, 3.2) * 2.2,
        lid,
        loopNoise(t, 7.9, 1.9) * 0.006,
        loopNoise(t, 5.3, 0.3) * 0.007,
        1 + sin((t / 3.4) * TAU) * 0.005,
    )
}

data class EyePose(val x: Double, val y: Double, val a: Double, val b: Double, val c: Double, val d: Double, val depth: Double)

private fun spin(u: DoubleArray, v: DoubleArray, deg: Double): Pair<DoubleArray, DoubleArray> {
    val a = deg * PI / 180; val cs = cos(a); val sn = sin(a)
    return doubleArrayOf(u[0] * cs + v[0] * sn, u[1] * cs + v[1] * sn, u[2] * cs + v[2] * sn) to
        doubleArrayOf(v[0] * cs - u[0] * sn, v[1] * cs - u[1] * sn, v[2] * cs - u[2] * sn)
}

fun eyePoses(gaze: Gaze, split: Double): List<EyePose> {
    var f = doubleArrayOf(0.0, 0.0, 1.0); var right = doubleArrayOf(1.0, 0.0, 0.0); var down = doubleArrayOf(0.0, 1.0, 0.0)
    spin(f, right, gaze.yaw).let { f = it.first; right = it.second }
    spin(down, f, gaze.pitch).let { down = it.first; f = it.second }
    spin(right, down, gaze.roll).let { right = it.first; down = it.second }
    return listOf(-1.0, 1.0).map { side ->
        val (ef, er) = spin(f, right, split * side)
        EyePose(ef[0], ef[1], er[0], er[1], down[0], down[1], ef[2])
    }
}

fun dotPulse(t: Double, index: Double): Double {
    val p = (((t - index * 0.5) / 1.5) % 1 + 1) % 1
    val k = if (p < 0.5) 0.5 - 0.5 * cos(p * TAU) else 0.0
    return clamp(k * 2)
}

enum class BotMood { IDLE, WORKING, WAITING, FAILED, RESPONDED, CONNECTING, ASLEEP, LISTENING }

data class SeedProfile(val shape: String, val expression: String, val colorHex: String)

/** OpenBot seeded avatar (bloub-avatar.ts): deterministic per seed. */
fun seededProfile(seed: String, hue: Int? = null, colorHexOverride: String? = null): SeedProfile {
    fun idx(s: String, n: Int): Int {
        var h = 0xcbf29ce484222325uL.toLong() // fnv offset basis (bit pattern)
        for (ch in s) { h = h xor ch.code.toLong(); h *= 0x100000001b3uL.toLong() }
        return (((h % n) + n) % n).toInt()
    }
    val seededShapes = listOf("cercle", "galet", "squircle", "capsule", "triangle", "hexagone", "nuage", "goutte", "carre", "losange", "pentagone")
    var shape = seededShapes[idx("$seed:shape", seededShapes.size)]
    if (shape == "goutte") {
        val repl = seededShapes.filter { it != "goutte" }
        shape = repl[idx("$seed:shape:replacement", repl.size)]
    }
    val exprs = listOf("neutre", "attentif", "surpris", "excite", "heureux", "hilare", "colere", "triste", "effraye", "mefiant", "confus", "curieux", "fier", "timide", "blase", "somnolent")
    val auto = listOf("rouge", "orange", "ambre", "vert", "turquoise", "bleu", "violet", "rose")
    val hues = mapOf(0 to "#e8483f", 30 to "#f08a24", 55 to "#f0b429", 100 to "#8ece34", 150 to "#3ecf8e", 185 to "#2fbfa0", 215 to "#3b93f0", 245 to "#5d67ee", 280 to "#8b5cf6", 320 to "#e152b0")
    val color = colorHexOverride ?: hue?.let { hues[it] } ?: BLOUB_COLORS[auto[idx("$seed:color", auto.size)]]
    ?: "#3b93f0"
    return SeedProfile(shape, exprs[idx("$seed:expression", exprs.size)], color)
}

private fun Path.fromClosedPoints(pts: List<Pair<Double, Double>>): Path {
    if (pts.isEmpty()) return this
    val n = pts.size
    moveTo(pts[0].first.toFloat(), pts[0].second.toFloat())
    for (i in 0 until n) {
        val p0 = pts[(i + n - 1) % n]; val p1 = pts[i]; val p2 = pts[(i + 1) % n]; val p3 = pts[(i + 2) % n]
        val t = 1.0 / 6.0
        cubicTo(
            (p1.first + (p2.first - p0.first) * t).toFloat(), (p1.second + (p2.second - p0.second) * t).toFloat(),
            (p2.first - (p3.first - p1.first) * t).toFloat(), (p2.second - (p3.second - p1.second) * t).toFloat(),
            p2.first.toFloat(), p2.second.toFloat(),
        )
    }
    close()
    return this
}

@Composable
fun BloubBot(
    modifier: Modifier = Modifier,
    shape: String = "cercle",
    expressionId: String = "neutre",
    colorHex: String = "#3b93f0",
    mood: BotMood = BotMood.IDLE,
    /** page background colour — eyes/notif drawn in this so they read as cut-outs */
    cutoutColor: Color = Color(0xFF101014),
    animated: Boolean = true,
) {
    var timeSec by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(animated) {
        if (!animated) return@LaunchedEffect
        val start = System.nanoTime()
        while (true) {
            withFrameMillis { timeSec = (System.nanoTime() - start) / 1e9f }
        }
    }
    val base = remember(colorHex) { parseHexColor(colorHex) }
    val light = remember(base) { mixColor(base, Color.White, 0.45f) }
    val dark = remember(base) { mixColor(base, Color.Black, 0.55f) }

    Canvas(modifier = modifier) {
        val t = timeSec.toDouble()
        val cx = size.width / 2f; val cy = size.height / 2f
        val R = minOf(size.width, size.height) * 0.335f
        val live = liveliness(t)

        // --- resolve state + expression (AgentAvatar PLUSH_MOODS mapping) ---
        val radii = BLOUB_SHAPES[shape]?.copyOf() ?: DoubleArray(64) { 1.0 }
        var silRadii = radii
        var gaze = REST_GAZE; var split = EYE_SPLIT
        var eyesCfg = pair(EYE_W, EYE_H)
        var eyeAlpha = 1f
        var dots: List<Triple<Double, Double, Double>> = emptyList()
        var notif: Triple<Double, Double, Double>? = null
        var rings = 0
        var breatheAmp = 0.0
        val expr = botExpression(expressionId)
        when (mood) {
            BotMood.WORKING, BotMood.CONNECTING -> {
                // thinking: body becomes middle dot, side dots pulse L->R
                val dotX = listOf(-0.557, -0.013, 0.532)
                val mid = dotPulse(t, 1.0)
                silRadii = DoubleArray(64) { 0.165 * (1 + 0.25 * mid) }
                eyeAlpha = 0f
                dots = listOf(0, 2).map { i ->
                    val k = dotPulse(t, i.toDouble())
                    val emerge = 0.3 + 0.7 * (1 - (1 - clamp(t / 0.3)).pow(3))
                    Triple(dotX[i] * emerge, 0.0, 0.165 * (1 + 0.25 * k))
                }
                rings = if (mood == BotMood.CONNECTING) 3 else 0
                breatheAmp = 0.03
            }
            BotMood.WAITING -> {
                gaze = Gaze(-21.94, -5.82, -12.2); split = 18.89; eyesCfg = pair(0.505, 0.498)
                val a = -42.0 * PI / 180
                notif = Triple(cos(a) * 1.003, sin(a) * 1.003, 0.15)
            }
            BotMood.FAILED -> { gaze = botExpression("triste").gaze; split = 16.0; eyesCfg = botExpression("triste").eyes }
            BotMood.RESPONDED -> { gaze = botExpression("heureux").gaze; split = 17.0; eyesCfg = botExpression("heureux").eyes }
            BotMood.ASLEEP -> {
                silRadii = DoubleArray(64) { 0.1585 }
                eyeAlpha = 0f
                dots = listOf(Triple(0.0, 0.11 + sin(t * (TAU / 0.6)) * 0.19, 0.1585))
            }
            BotMood.LISTENING -> { gaze = Gaze(0.0, -6.0, 0.0); split = 17.0; eyesCfg = pair(0.24, 0.52); rings = 1; breatheAmp = 0.015 }
            BotMood.IDLE -> { gaze = expr.gaze; split = expr.split; eyesCfg = expr.eyes }
        }
        gaze = Gaze(gaze.yaw + live.dYaw, gaze.pitch + live.dPitch, gaze.roll + live.dRoll)

        fun bodyPath(scaleMul: Double, offX: Double, offY: Double): Path {
            val ang = angles()
            val breathe = (1.0 + breatheAmp * sin(t * TAU / 3.2) * 0.5) * live.breath
            val pts = (0 until 64).map { i ->
                val r = silRadii[i] * scaleMul
                ((r * cos(ang[i]) * breathe + offX + live.driftX) * R + cx) to
                    ((r * sin(ang[i]) * breathe + offY + live.driftY) * R + cy)
            }
            return Path().fromClosedPoints(pts)
        }

        // working rings (swirl arcs rotating)
        if (rings > 0) {
            for (i in 0 until rings) {
                val startAngle = (t * 160 + i * 120).toFloat()
                drawArc(
                    color = light.copy(alpha = 0.55f),
                    startAngle = startAngle, sweepAngle = 100f, useCenter = false,
                    topLeft = Offset(cx - R * 1.35f, cy - R * 1.35f),
                    size = Size(R * 2.7f, R * 2.7f),
                    style = Stroke(width = R * 0.08f),
                )
            }
        }
        // rim shadow
        drawPath(bodyPath(1.03, 0.04, 0.10), color = dark.copy(alpha = 0.35f))
        // base with offset radial gradient (fake 3D light from up-left)
        val grad = Brush.radialGradient(
            colors = listOf(light, base, dark),
            center = Offset(cx - R * 0.35f, cy - R * 0.4f),
            radius = R * 1.9f,
        )
        drawPath(bodyPath(1.0, 0.0, 0.0), brush = grad)
        // light layer
        drawPath(bodyPath(0.8, -0.18, -0.22), color = light.copy(alpha = 0.5f))
        // specular
        rotate(degrees = -30f, pivot = Offset(cx - R * 0.38f, cy - R * 0.48f)) {
            drawOval(
                color = Color.White.copy(alpha = 0.4f),
                topLeft = Offset(cx - R * 0.68f, cy - R * 0.64f),
                size = Size(R * 0.6f, R * 0.32f),
            )
        }
        // eyes (cut-outs)
        if (eyeAlpha > 0.01f) {
            val poses = eyePoses(gaze, split)
            for (idx in 0..1) {
                val ep = poses[idx]; val cfg = eyesCfg[idx]
                val pts = stadium(cfg.w, cfg.h, cfg.tilt).map { (x, y) ->
                    val tx = ep.a * x + ep.c * y
                    var ty = ep.b * x + ep.d * y
                    val lid = (0.06 + 0.94 * clamp(live.lid)) * lerp(0.25, 1.0, cfg.open)
                    ty *= lid
                    ((ep.x + tx) * R + cx) to ((ep.y + ty) * R + cy)
                }
                drawPath(Path().fromClosedPoints(pts), color = cutoutColor.copy(alpha = eyeAlpha))
            }
        }
        // dots
        for ((x, y, r) in dots) {
            drawCircle(color = cutoutColor, radius = (r * R).toFloat(), center = Offset(cx + (x * R).toFloat(), cy + (y * R).toFloat()))
        }
        // notification badge
        notif?.let { (x, y, r) ->
            drawCircle(color = Color(0xFF2496E8), radius = (r * R).toFloat(), center = Offset(cx + (x * R).toFloat(), cy + (y * R).toFloat()))
        }
    }
}

private fun stadium(w: Double, h: Double, tiltDeg: Double): List<Pair<Double, Double>> {
    val hw = (w / 2).coerceAtLeast(0.005); val hh = (h / 2).coerceAtLeast(0.005)
    val r = minOf(hw, hh)
    val tilt = tiltDeg * PI / 180; val ct = cos(tilt); val st = sin(tilt)
    val pts = mutableListOf<Pair<Double, Double>>()
    fun arc(cx: Double, cy: Double, a0: Double, a1: Double, n: Int) {
        for (i in 0..n) {
            val a = a0 + (a1 - a0) * i / n
            val x = cx + cos(a) * r; val y = cy + sin(a) * r
            pts += (x * ct - y * st) to (x * st + y * ct)
        }
    }
    arc(0.0, -hh + r, PI, 0.0, 7)
    arc(0.0, hh - r, 0.0, PI, 7)
    return pts
}

@Composable
fun rememberBotMood(messages: List<com.openbotalt.data.ChatMessage>): BotMood {
    val last = messages.lastOrNull { it.status == "done" && it.role == "assistant" }
    return remember(messages) {
        when {
            messages.any { it.status == "failed" } -> BotMood.FAILED
            messages.any { it.status == "running" } -> BotMood.WORKING
            messages.any { it.status == "pending" } -> BotMood.WAITING
            last != null && System.currentTimeMillis() - last.ts < 4000 -> BotMood.RESPONDED
            else -> BotMood.IDLE
        }
    }
}
