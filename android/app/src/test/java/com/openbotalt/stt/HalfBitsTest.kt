package com.openbotalt.stt

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** JVM tests for the float16 bit conversions used by the q4f16 decoder tensors. */
class HalfBitsTest {
    @Test
    fun knownValues() {
        assertEquals(0x0000, floatToHalfBits(0f).toInt() and 0xFFFF)
        assertEquals(0x8000, floatToHalfBits(-0f).toInt() and 0xFFFF)
        assertEquals(0x3C00, floatToHalfBits(1f).toInt() and 0xFFFF)
        assertEquals(0x3800, floatToHalfBits(0.5f).toInt() and 0xFFFF)
        assertEquals(0xC100, floatToHalfBits(-2.5f).toInt() and 0xFFFF)
        assertEquals(0x7C00, floatToHalfBits(Float.POSITIVE_INFINITY).toInt() and 0xFFFF)
        assertEquals(0xFC00, floatToHalfBits(Float.NEGATIVE_INFINITY).toInt() and 0xFFFF)
        assertEquals(0x7E00, floatToHalfBits(Float.NaN).toInt() and 0xFFFF)
        assertEquals(0x7BFF, floatToHalfBits(65504f).toInt() and 0xFFFF)
    }

    @Test
    fun decodeKnownValues() {
        assertEquals(1f, halfBitsToFloat(0x3C00.toShort()), 0f)
        assertEquals(0.5f, halfBitsToFloat(0x3800.toShort()), 0f)
        assertEquals(-2.5f, halfBitsToFloat(0xC100.toShort()), 0f)
        assertEquals(Float.POSITIVE_INFINITY, halfBitsToFloat(0x7C00.toShort()), 0f)
        assertTrue(halfBitsToFloat(0x7E00.toShort()).isNaN())
        assertEquals(0f, halfBitsToFloat(0x0000.toShort()), 0f)
    }

    @Test
    fun roundTripRepresentableValues() {
        val values = floatArrayOf(0f, 1f, -1f, 0.25f, -0.75f, 3.5f, 100f, -1000f, 65504f, 0.00006103515625f)
        for (v in values) {
            val back = halfBitsToFloat(floatToHalfBits(v))
            assertEquals("roundtrip $v", v, back, 0f)
        }
    }

    @Test
    fun overflowBecomesInfinity() {
        assertEquals(0x7C00, floatToHalfBits(1e30f).toInt() and 0xFFFF)
        assertEquals(0xFC00, floatToHalfBits(-1e30f).toInt() and 0xFFFF)
    }

    @Test
    fun tinyUnderflowsToZeroOrSubnormal() {
        val h = floatToHalfBits(1e-10f).toInt() and 0xFFFF
        assertTrue("expected 0 or subnormal, got $h", h == 0 || (h and 0x7C00) == 0)
    }
}
