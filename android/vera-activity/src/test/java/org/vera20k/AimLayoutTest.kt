package org.vera20k

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AimLayoutTest {
    private fun anchor(
        y: Float = 0.3f,
        x: Float = 0.5f,
        fieldY: Float = 0.1f,
    ) = AimAnchor(
        x = x,
        y = y,
        w = 0.1f,
        h = 0.2f,
        fieldX = 0.1f,
        fieldY = fieldY,
        fieldW = 0.8f,
        fieldH = 0.8f,
    )

    private fun rect(anchor: AimAnchor, obstacles: List<AimRect> = emptyList()) =
        aimRect(anchor, 1000, 600, 200, 80, 0, 0, 0, 6, obstacles)

    @Test
    fun theRowSitsAboveTheTargetInTheUpperHalf() {
        val placed = rect(anchor())
        assertEquals(94, placed.top)
        assertEquals(450, placed.left)
    }

    @Test
    fun theRowStillSitsAboveATargetInTheLowerHalf() {
        val placed = rect(anchor(y = 0.8f))
        assertTrue(placed.top + placed.height <= (0.8f * 600).toInt())
        assertEquals(394, placed.top)
    }

    @Test
    fun aTargetNearTheTopKeepsTheRowInTheSafeArea() {
        val placed = rect(anchor(y = 0.05f))
        assertEquals(6, placed.top)
    }

    @Test
    fun aBottomCornerControlMovesTheRowAside() {
        val control = AimRect(400, 200, 200, 80)
        val placed = rect(anchor(y = 0.5f), listOf(control))
        assertFalse(placed.intersects(control))
    }

    @Test
    fun theMinimapMovesTheRowAside() {
        val minimap = AimRect(0, 0, 320, 160)
        val placed = rect(anchor(y = 0.3f, x = 0.2f), listOf(minimap))
        assertFalse(placed.intersects(minimap))
    }

    @Test
    fun aRowNearTheRightEdgeStaysInsideTheSafeArea() {
        val placed = rect(anchor(x = 0.95f))
        assertEquals(794, placed.left)
        assertEquals(994, placed.left + placed.width)
    }

    @Test
    fun theRowIsStillAboveTheTargetWhereNoControlCollides() {
        val placed = rect(anchor(y = 0.5f), listOf(AimRect(0, 0, 40, 40)))
        assertEquals(214, placed.top)
    }
}
