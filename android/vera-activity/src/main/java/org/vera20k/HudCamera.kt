package org.vera20k

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.roundToInt

/** A camera stick outside the battlefield, which keeps single-finger box select available. */
internal class HudCamera(context: Context, private val pan: (Float, Float) -> Unit) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var pointer = -1
    private var offset = Pair(0f, 0f)
    private var previous = 0L
    private val frame = object : Runnable {
        override fun run() {
            if (pointer < 0) return
            val now = SystemClock.uptimeMillis()
            val dt = (now - previous).coerceIn(0L, 48L) / 1000f
            previous = now
            if (offset.first != 0f || offset.second != 0f) {
                pan(offset.first * dt * 400f, offset.second * dt * 400f)
            }
            postOnAnimation(this)
        }
    }

    init {
        contentDescription = context.getString(R.string.hud_camera)
        isClickable = true
    }

    fun updateLabels(localized: Context) {
        contentDescription = localized.getString(R.string.hud_camera)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        // A FrameLayout child without explicit LayoutParams measures as
        // MATCH_PARENT; keep the stick's intended 76 dp even before TouchHud's
        // first placement pass.
        val size = (76 * resources.displayMetrics.density).roundToInt()
        setMeasuredDimension(
            resolveSize(size, widthMeasureSpec),
            resolveSize(size, heightMeasureSpec),
        )
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                pointer = event.getPointerId(0)
                update(event)
                previous = SystemClock.uptimeMillis()
                postOnAnimation(frame)
            }
            MotionEvent.ACTION_MOVE -> update(event)
            MotionEvent.ACTION_POINTER_UP -> {
                if (event.getPointerId(event.actionIndex) == pointer) release()
            }
            MotionEvent.ACTION_UP -> {
                release()
                performClick()
            }
            MotionEvent.ACTION_CANCEL -> release()
        }
        return true
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    fun release() {
        if (pointer < 0) return
        pointer = -1
        offset = Pair(0f, 0f)
        removeCallbacks(frame)
        invalidate()
    }

    private fun update(event: MotionEvent) {
        val index = event.findPointerIndex(pointer)
        if (index < 0) return
        offset = stickDirection(event.getX(index) - width / 2f, event.getY(index) - height / 2f,
            min(width, height) * 0.39f)
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val r = min(width, height) * 0.47f
        val x = width / 2f
        val y = height / 2f
        paint.color = PanelColor
        canvas.drawCircle(x, y, r, paint)
        paint.color = hudPalette.border
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = resources.displayMetrics.density
        canvas.drawCircle(x, y, r - paint.strokeWidth / 2, paint)
        paint.style = Paint.Style.FILL
        paint.color = TextColor
        paint.alpha = if (pointer < 0) 126 else 220
        canvas.drawCircle(x + offset.first * r * 0.62f, y + offset.second * r * 0.62f, r * 0.20f, paint)
        paint.alpha = 255
    }
}

internal fun stickDirection(x: Float, y: Float, radius: Float): Pair<Float, Float> {
    val distance = hypot(x, y)
    if (radius <= 0f || distance <= radius * 0.12f) return Pair(0f, 0f)
    val amount = ((distance / radius - 0.12f) / 0.88f).coerceAtMost(1f)
    return Pair(x / distance * amount, y / distance * amount)
}
