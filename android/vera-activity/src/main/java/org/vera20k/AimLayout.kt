package org.vera20k

import kotlin.math.abs
import kotlin.math.roundToInt

/** Where the aimed building or superweapon icon is, as window fractions. */
internal data class AimAnchor(
    val x: Float,
    val y: Float,
    val w: Float,
    val h: Float,
    val fieldX: Float,
    val fieldY: Float,
    val fieldW: Float,
    val fieldH: Float,
)

internal data class AimRect(val left: Int, val top: Int, val width: Int, val height: Int) {
    fun intersects(other: AimRect): Boolean =
        left < other.left + other.width && other.left < left + width &&
            top < other.top + other.height && other.top < top + height
}

/** The aimed target's SHP rectangle in window pixels. */
internal fun aimTargetRect(anchor: AimAnchor, screenW: Int, screenH: Int): AimRect =
    AimRect(
        (anchor.x * screenW).roundToInt(),
        (anchor.y * screenH).roundToInt(),
        (anchor.w * screenW).roundToInt(),
        (anchor.h * screenH).roundToInt(),
    )

/**
 * The confirm row's rectangle above the aimed target, always above it (the
 * target's SHP y decides the height), kept in the safe area and moved aside
 * from the corner controls, the minimap and the target itself where possible.
 */
internal fun aimRect(
    anchor: AimAnchor,
    screenW: Int,
    screenH: Int,
    rowW: Int,
    rowH: Int,
    insetLeft: Int,
    insetRight: Int,
    insetTop: Int,
    margin: Int,
    obstacles: List<AimRect>,
): AimRect {
    val target = aimTargetRect(anchor, screenW, screenH)
    val safeLeft = insetLeft + margin
    val maxLeft = (screenW - insetRight - margin - rowW).coerceAtLeast(safeLeft)
    val minTop = insetTop + margin
    val centerX = (target.left + target.width / 2f - rowW / 2f).roundToInt()
    val aboveTop = (target.top - rowH - margin).coerceAtLeast(minTop)
    val xs = linkedSetOf(centerX, safeLeft, maxLeft)
    for (obstacle in obstacles) {
        xs += obstacle.left - rowW - margin
        xs += obstacle.left + obstacle.width + margin
    }
    xs += target.left - rowW - margin
    xs += target.left + target.width + margin
    val ys = linkedSetOf(aboveTop, minTop)
    var best = AimRect(centerX.coerceIn(safeLeft, maxLeft), aboveTop, rowW, rowH)
    var bestScore = Double.MAX_VALUE
    for (x in xs) {
        for (y in ys) {
            val candidate = AimRect(x.coerceIn(safeLeft, maxLeft), y.coerceAtLeast(minTop), rowW, rowH)
            var score = abs(candidate.left - centerX) * 0.01
            for (obstacle in obstacles) score += overlapArea(candidate, obstacle).toDouble()
            // Covering the target is worse than covering a control.
            score += overlapArea(candidate, target) * 4.0
            if (score < bestScore) {
                bestScore = score
                best = candidate
            }
        }
    }
    return best
}

private fun overlapArea(a: AimRect, b: AimRect): Int {
    val width = (minOf(a.left + a.width, b.left + b.width) - maxOf(a.left, b.left)).coerceAtLeast(0)
    val height = (minOf(a.top + a.height, b.top + b.height) - maxOf(a.top, b.top)).coerceAtLeast(0)
    return width * height
}
