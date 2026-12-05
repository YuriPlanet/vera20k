package org.vera20k

import kotlin.math.roundToInt

/** The narrowest drawer that still keeps the four tabs' 44 dp touch targets. */
internal const val DRAWER_MIN_DP = 184

/** Layouts wider than this wrap their row titles to two lines instead. */
internal const val DRAWER_SOFT_MAX_DP = 240

/**
 * The drawer width for the measured content: 184 dp minimum, 240 dp soft cap
 * (scaled with the user's font size), never wider than the screen leaves.
 */
internal fun drawerWidthPx(
    requiredPx: Int,
    availablePx: Int,
    fontScale: Float,
    density: Float,
): Int {
    val available = availablePx.coerceAtLeast(1)
    val min = (DRAWER_MIN_DP * density).roundToInt().coerceAtMost(available)
    val max = (DRAWER_SOFT_MAX_DP * density * fontScale.coerceAtLeast(1f))
        .roundToInt().coerceAtLeast(min).coerceAtMost(available)
    return requiredPx.coerceIn(min, max)
}
