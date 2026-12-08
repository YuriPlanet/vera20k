package org.vera20k

import org.junit.Assert.assertEquals
import org.junit.Test

class DrawerWidthTest {
    @Test
    fun theDrawerKeepsTheMinimumTouchWidth() {
        assertEquals(552, drawerWidthPx(300, 1000, 1f, 3f))
    }

    @Test
    fun theDrawerWrapsInsteadOfGrowingPastTheSoftCap() {
        assertEquals(720, drawerWidthPx(900, 1200, 1f, 3f))
    }

    @Test
    fun aLargerFontScaleMayWidenTheSoftCap() {
        assertEquals(828, drawerWidthPx(900, 1200, 1.15f, 3f))
    }

    @Test
    fun theDrawerNeverLeavesLessThanOnePixel() {
        assertEquals(1, drawerWidthPx(900, 0, 1f, 3f))
    }

    @Test
    fun sixTabsKeepAllSixTouchTargets() {
        assertEquals(816, drawerWidthPx(300, 1200, 1f, 3f, tabCount = 6))
        assertEquals(828, drawerWidthPx(900, 1200, 1.15f, 3f, tabCount = 6))
        assertEquals(700, drawerWidthPx(900, 700, 1f, 3f, tabCount = 6))
    }
}
