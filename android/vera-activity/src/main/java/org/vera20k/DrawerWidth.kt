package org.vera20k

import kotlin.math.roundToInt

/** Minimum touch target width for one icon tab. */
internal const val TAB_TARGET_DP = 44

/** Horizontal drawer padding around the tab strip (4 dp on each side). */
internal const val DRAWER_CHROME_PAD_DP = 8

/** The narrowest drawer that still keeps four tabs' 44 dp touch targets. */
internal const val DRAWER_MIN_DP = 4 * TAB_TARGET_DP + DRAWER_CHROME_PAD_DP

/** Layouts wider than this wrap their row titles to two lines instead. */
internal const val DRAWER_SOFT_MAX_DP = 240

/** Minimum drawer width for `tabCount` 44 dp icon tabs (184 dp for 4, 272 dp for 6). */
internal fun drawerMinDp(tabCount: Int): Int =
    tabCount.coerceAtLeast(4) * TAB_TARGET_DP + DRAWER_CHROME_PAD_DP

/**
 * Effective tab count that sets a drawer's minimum width: when
 * `compactOtherDrawers` is on, non-production drawers keep the 4-tab minimum
 * (`184 dp`) even while 6-tab mode widens the Build drawer to `272 dp`.
 */
internal fun drawerTabCount(
    isBuildPanel: Boolean,
    tabCount: Int,
    compactOtherDrawers: Boolean,
): Int = if (isBuildPanel || !compactOtherDrawers) tabCount else 4

/**
 * The drawer width for the measured content: `drawerMinDp(tabCount)` minimum,
 * 240 dp soft cap (scaled with the user's font size, at least `min`), never
 * wider than the screen leaves.
 */
internal fun drawerWidthPx(
    requiredPx: Int,
    availablePx: Int,
    fontScale: Float,
    density: Float,
    tabCount: Int = 4,
): Int {
    val available = availablePx.coerceAtLeast(1)
    val min = (drawerMinDp(tabCount) * density).roundToInt().coerceAtMost(available)
    val max = (DRAWER_SOFT_MAX_DP * density * fontScale.coerceAtLeast(1f))
        .roundToInt().coerceAtLeast(min).coerceAtMost(available)
    return requiredPx.coerceIn(min, max)
}
