package org.vera20k

/** Where the touch HUD's category dock sits on the right edge. */
internal enum class DockMode { BottomRight, TopRight }

/** The dock snaps to the half it was dragged into. */
internal fun snapDockMode(centerY: Float, height: Int): DockMode =
    if (centerY < height / 2f) DockMode.TopRight else DockMode.BottomRight

/** Y of the dock when it sits below the top row. */
internal fun topDockTop(topHeight: Int, margin: Int): Int = topHeight + margin
