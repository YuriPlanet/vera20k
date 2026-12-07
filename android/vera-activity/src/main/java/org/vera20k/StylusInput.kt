package org.vera20k

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import kotlin.math.hypot

/** The touch mapper's long press (`touch.rs`), so a pen hold feels the same. */
private const val LONG_PRESS_MS = 400L

/** The pen pressure (`AXIS_PRESSURE`, 0..1) a heavy hold needs. */
private const val HEAVY_PRESSURE = 0.25f

/**
 * The stylus half of the hardware-pointer bridge.
 *
 * Winit's Android backend reads every MotionEvent as a touch, so a stylus has to
 * bypass it like a mouse does. This class owns the two vendor pieces that are
 * not MotionEvent button state: the ColorOS Pencil's wheel pulse and its
 * double-click broadcast. Rust receives a normalised pointer event and does not
 * branch on the device manufacturer.
 */
class StylusInput(
    private val activity: Activity,
    private val pointer: (MotionEvent, Boolean) -> Unit,
    private val assist: (Long) -> Unit,
    private val hold: (Float, Float, Long) -> Unit,
) {
    private var receiver: BroadcastReceiver? = null
    private val handler = Handler(Looper.getMainLooper())
    private var holdRunnable: Runnable? = null
    private var downX = 0f
    private var downY = 0f
    /** The pressure the pen last reported, so a hold needs real force by then. */
    private var lastPressure = 0f
    private val holdDeadZone: Float by lazy { 8f * activity.resources.displayMetrics.density }

    /** Whether the event came from a hardware mouse, touchpad or stylus. */
    fun isHardwarePointer(event: MotionEvent): Boolean {
        val source = event.source
        // Every pointer of the event: a pen may land as pointer 1 beside a
        // resting palm or finger.
        val tools = (0 until event.pointerCount).map { event.getToolType(it) }
        val mouse = source and InputDevice.SOURCE_MOUSE == InputDevice.SOURCE_MOUSE
        val touchpad = source and InputDevice.SOURCE_TOUCHPAD == InputDevice.SOURCE_TOUCHPAD
        // A pen-capable screen reports its fingers from the stylus source
        // too: fingers alone stay a touch, so two-finger pan keeps working there.
        val pen = tools.any { it == MotionEvent.TOOL_TYPE_STYLUS || it == MotionEvent.TOOL_TYPE_ERASER }
        val stylus = pen || (source and InputDevice.SOURCE_STYLUS == InputDevice.SOURCE_STYLUS &&
            tools.any { it != MotionEvent.TOOL_TYPE_FINGER })
        return mouse || touchpad || stylus || tools.any { it == MotionEvent.TOOL_TYPE_MOUSE }
    }

    /**
     * Hardware pointing devices bypass winit's Android backend, which reads
     * every MotionEvent as a touch and drops hover, wheel and button actions.
     * They go to Rust, which turns them back into cursor and mouse events.
     */
    fun forward(event: MotionEvent) {
        trackHold(event)
        pointer(event, isPencil(event))
    }

    fun register() {
        if (receiver != null) return
        val permission = "com.oplus.ipemanager.permission.receiver.DOUBLE_CLICK"
        val listener = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                if (intent?.action == "com.oplus.ipemanager.action.PENCIL_DOUBLE_CLICK") {
                    assist(SystemClock.uptimeMillis())
                }
            }
        }
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                activity.registerReceiver(
                    listener,
                    IntentFilter("com.oplus.ipemanager.action.PENCIL_DOUBLE_CLICK"),
                    permission,
                    null,
                    Context.RECEIVER_EXPORTED,
                )
            } else {
                activity.registerReceiver(
                    listener,
                    IntentFilter("com.oplus.ipemanager.action.PENCIL_DOUBLE_CLICK"),
                    permission,
                    null,
                )
            }
            receiver = listener
        } catch (error: SecurityException) {
            android.util.Log.w("Vera20k", "pencil double-click receiver unavailable: ${error.message}")
        }
    }

    fun unregister() {
        receiver?.let { activity.unregisterReceiver(it) }
        receiver = null
    }

    fun pause() {
        unregister()
        cancelHold()
    }

    private fun cancelHold() {
        holdRunnable?.let { handler.removeCallbacks(it) }
        holdRunnable = null
    }

    /** A heavy press held still for the touch mapper's long press right-clicks. */
    private fun trackHold(event: MotionEvent) {
        val tool = event.getToolType(0)
        if (tool != MotionEvent.TOOL_TYPE_STYLUS && tool != MotionEvent.TOOL_TYPE_ERASER) return
        lastPressure = event.pressure
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                cancelHold()
                downX = event.x
                downY = event.y
                // A pen's first sample can be light: a Wacom Intuos Pro reports
                // 0.02-0.2 on ACTION_DOWN and only passes 0.25 as the tip bears
                // down, so the timer arms on contact and the fire checks the
                // pressure the pen has reached by then.
                val x = event.x
                val y = event.y
                val runnable = Runnable {
                    holdRunnable = null
                    if (activity.isFinishing || activity.isDestroyed) return@Runnable
                    if (lastPressure < HEAVY_PRESSURE) return@Runnable
                    hold(x, y, SystemClock.uptimeMillis())
                }
                holdRunnable = runnable
                handler.postDelayed(runnable, LONG_PRESS_MS)
            }
            MotionEvent.ACTION_MOVE -> {
                if (holdRunnable != null) {
                    val distance = hypot(event.x - downX, event.y - downY)
                    if (distance > holdDeadZone) {
                        cancelHold()
                    }
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> cancelHold()
        }
    }

    /** Whether the event comes from a pen's own mouse device, not a real mouse. */
    private fun isPencil(event: MotionEvent): Boolean {
        val name = InputDevice.getDevice(event.deviceId)?.name ?: return false
        return name.contains("Pencil", ignoreCase = true) ||
            name.contains("Stylus", ignoreCase = true)
    }
}
