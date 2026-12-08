package org.vera20k

import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.math.hypot

class HudCameraTest {
    @Test
    fun aFingerRestingNearTheCenterDoesNotMoveTheMap() {
        assertEquals(0f to 0f, stickDirection(2f, 2f, 30f))
        assertEquals(0f to 0f, stickDirection(2f, 2f, 0f))
    }

    @Test
    fun draggingPastTheRingKeepsDirectionWithoutAddingSpeed() {
        val (x, y) = stickDirection(60f, -80f, 30f)
        assertEquals(0.6f, x, 0.001f)
        assertEquals(-0.8f, y, 0.001f)
        assertEquals(1f, hypot(x, y), 0.001f)
    }
}
