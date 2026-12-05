package org.vera20k

import org.junit.Assert.assertEquals
import org.junit.Test

class HudPaletteTest {
    @Test
    fun factionSidesSelectTheirPalettesAndUnknownFallsBackToAllied() {
        assertEquals(HudPalette.Allied, HudPalette.forSide("allied"))
        assertEquals(HudPalette.Soviet, HudPalette.forSide("soviet"))
        assertEquals(HudPalette.Yuri, HudPalette.forSide("yuri"))
        assertEquals(HudPalette.Allied, HudPalette.forSide("custom"))
        assertEquals(HudPalette.Allied, HudPalette.forSide(null))
    }
}
