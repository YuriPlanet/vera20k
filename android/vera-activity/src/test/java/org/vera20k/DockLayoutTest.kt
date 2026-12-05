package org.vera20k

import org.junit.Assert.assertEquals
import org.junit.Test

class DockLayoutTest {
    @Test
    fun theDockSnapsToTheHalfItWasDraggedInto() {
        assertEquals(DockMode.TopRight, snapDockMode(200f, 1000))
        assertEquals(DockMode.BottomRight, snapDockMode(800f, 1000))
    }

    @Test
    fun theDockedDockSitsBelowTheTopRow() {
        assertEquals(48, topDockTop(42, 6))
    }
}
