package org.vera20k

import android.app.AlertDialog
import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.Gravity
import android.view.MotionEvent
import android.view.RoundedCorner
import android.view.View
import android.view.View.MeasureSpec
import android.view.WindowInsets
import android.view.ViewConfiguration
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.hypot
import kotlin.math.abs
import kotlin.math.roundToInt

/** Android's window layer; the engine still owns selection, orders and the radar. */
internal class TouchHud(
    context: Context,
    private val readState: () -> String?,
    private val sendCommand: (String) -> Unit,
    private val readPicture: (String) -> IntArray?,
) : FrameLayout(context) {
    private enum class Panel { Build, Orders, Teams, Units, Powers }

    private val main = Handler(Looper.getMainLooper())
    private var foreground = false
    private var state = JSONObject()
    private var lastWire = ""
    private var playing = false
    private var panel: Panel? = null
    private var activeTab = 0
    private var chatDialog: AlertDialog? = null
    private var hardwarePress = false
    private val cutout = Rect()
    private val safeCutout = Rect()
    private val hitRect = Rect()
    private val screenOrigin = IntArray(2)
    private val bitmaps = mutableMapOf<String, Bitmap?>()
    private val waitingPictures = mutableSetOf<String>()
    private val panelKeys = mutableListOf<String>()
    private var rowViews = emptyList<HudRow>()
    private var renderedPanel: Panel? = null
    private var renderedTab = -1
    private var appliedPalette = hudPalette
    private var lastDrawerWire = ""
    private var lastDockWire = ""
    private var lastSafeWire = ""
    private val prefs = context.getSharedPreferences("touch_hud", Context.MODE_PRIVATE)
    private val wideScreen get() = resources.configuration.smallestScreenWidthDp >= 600
    private var dockMode = DockMode.BottomRight
    private var dockDragging = false
    private var dockDownX = 0f
    private var dockDownY = 0f
    private val dockDragDelay = Runnable {
        if (!canDragDock()) return@Runnable
        dockDragging = true
        dock.alpha = 0.7f
    }

    private val stats = text()
    private val chat = button(R.string.hud_chat, ::openChat)
    private val top = row().apply {
        addView(stats, wrap())
        addView(chat, wrap())
        addView(button(R.string.hud_menu, ::requestMenu), wrap())
    }
    private val event = button(R.string.hud_alert) { command("event") }
    private val mapTools = row().apply {
        addView(button(R.string.hud_base) { command("base") }, wrap())
        addView(event, wrap())
    }
    private val build = toggle(R.string.hud_build, Panel.Build)
    private val orders = toggle(R.string.hud_orders, Panel.Orders)
    private val teams = toggle(R.string.hud_teams, Panel.Teams)
    private val units = toggle(R.string.hud_units, Panel.Units)
    private val powers = toggle(R.string.hud_powers, Panel.Powers)
    private val dockGrip = text().apply {
        text = "\u22ee\u22ee"
        setPadding(dp(4), 0, dp(4), 0)
        alpha = 0.7f
    }
    private val dock = row().apply {
        addView(dockGrip, wrap())
        listOf(build, orders, teams, units, powers).forEach { addView(it, wrap()) }
    }
    private val tabs = row()
    private val list = column()
    private val scroll = ScrollView(context).apply { addView(list) }
    private val drawer = column().apply {
        background = hudBackground(PanelColor)
        setPadding(dp(4), dp(3), dp(4), dp(3))
        addView(tabs, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        addView(scroll, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
    }
    private val aim = row().apply {
        addView(button(R.string.hud_confirm) { command("confirm") }, wrap())
        addView(button(R.string.hud_cancel) { command("cancelAim") }, wrap())
    }
    private val infoName = text()
    private val infoType = button(R.string.hud_select_all_type) {
        state.optJSONObject("info")?.let { command("selectAllType", "id" to it.optString("type")) }
    }
    private val infoSelect = button(R.string.hud_select) {
        state.optJSONObject("info")?.let { command("selectObject", "id" to it.optLong("id")) }
    }
    private val info = column().apply {
        background = hudBackground(PanelColor)
        addView(infoName, wrap())
        addView(row().apply {
            addView(infoSelect, wrap())
            addView(infoType, wrap())
            addView(button(R.string.hud_close) { command("closeInfo") }, wrap())
        }, wrap())
    }
    private val camera = HudCamera(context, ::panCamera)
    private val controls get() = listOf(top, mapTools, dock, drawer, aim, info, camera)

    private val poll = object : Runnable {
        override fun run() {
            if (!foreground) return
            val wire = readState().orEmpty()
            if (wire != lastWire) {
                lastWire = wire
                state = if (wire.isEmpty()) JSONObject() else JSONObject(wire)
                val nowPlaying = state.optInt("v") == 1 && state.optBoolean("inGame")
                if (playing && !nowPlaying) resetMatch()
                playing = nowPlaying
                render()
            } else if (drawer.isShown && waitingPictures.isNotEmpty() &&
                (panel == Panel.Build || panel == Panel.Powers)
            ) {
                panel?.let(::renderPanel)
            }
            main.postDelayed(
                this,
                if (playing && !state.isNull("aim")) 33L else if (playing) 100L else 250L,
            )
        }
    }

    init {
        dockMode = if (prefs.getString("dock_mode", "bottom") == "top") {
            DockMode.TopRight
        } else {
            DockMode.BottomRight
        }
        installDockDrag()
        visibility = GONE
        isMotionEventSplittingEnabled = false
        controls.forEach { addView(it) }
        listOf(R.string.hud_structures, R.string.hud_defences, R.string.hud_infantry, R.string.hud_vehicles)
            .forEachIndexed { index, label ->
                tabs.addView(button(label) {
                    activeTab = index
                    command("tab", "tab" to index)
                    render()
                }, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
            }
        setOnApplyWindowInsetsListener { _, insets ->
            updateSafeInsets(insets)
            placeControls()
            insets
        }
    }

    private fun updateSafeInsets(insets: WindowInsets?) {
        if (insets == null || Build.VERSION.SDK_INT < 28) return
        val display = insets.displayCutout
        val cutoutLeft = display?.safeInsetLeft ?: 0
        val cutoutTop = display?.safeInsetTop ?: 0
        val cutoutRight = display?.safeInsetRight ?: 0
        val cutoutBottom = display?.safeInsetBottom ?: 0
        var left = cutoutLeft
        var top = cutoutTop
        var right = cutoutRight
        var bottom = cutoutBottom
        if (Build.VERSION.SDK_INT >= 31) {
            fun radius(position: Int): Int =
                insets.getRoundedCorner(position)?.radius ?: 0
            val topLeft = radius(RoundedCorner.POSITION_TOP_LEFT)
            val topRight = radius(RoundedCorner.POSITION_TOP_RIGHT)
            val bottomLeft = radius(RoundedCorner.POSITION_BOTTOM_LEFT)
            val bottomRight = radius(RoundedCorner.POSITION_BOTTOM_RIGHT)
            safeCutout.set(
                maxOf(cutoutLeft, topLeft, bottomLeft),
                maxOf(cutoutTop, topLeft, topRight),
                maxOf(cutoutRight, topRight, bottomRight),
                maxOf(cutoutBottom, bottomLeft, bottomRight),
            )
            // A phone keeps the original vertical insets so the corner radius
            // does not eat the drawer's rows; only its sides clear the corners.
            left = safeCutout.left
            top = if (wideScreen) safeCutout.top else cutoutTop
            right = safeCutout.right
            bottom = if (wideScreen) safeCutout.bottom else cutoutBottom
        } else {
            safeCutout.set(cutoutLeft, cutoutTop, cutoutRight, cutoutBottom)
        }
        cutout.set(left, top, right, bottom)
    }

    fun setForeground(resumed: Boolean) {
        foreground = resumed
        main.removeCallbacks(poll)
        if (resumed) {
            lastWire = ""
            lastDrawerWire = ""
            lastDockWire = ""
            lastSafeWire = ""
            main.post(poll)
        } else {
            cancelDockDrag()
            visibility = GONE
            camera.release()
            chatDialog?.dismiss()
            hardwarePress = false
        }
    }

    override fun onDetachedFromWindow() {
        setForeground(false)
        super.onDetachedFromWindow()
    }

    /** A mouse or stylus keeps its native path unless its press started on a control. */
    fun ownsHardwarePress(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            hardwarePress = isShown && (event.buttonState and MotionEvent.BUTTON_SECONDARY) == 0 &&
                (event.buttonState and MotionEvent.BUTTON_TERTIARY) == 0 && controls.any { child ->
                    child.isShown && child.getGlobalVisibleRect(hitRect) &&
                        hitRect.contains(event.rawX.toInt(), event.rawY.toInt())
                }
        }
        val owned = hardwarePress
        if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            hardwarePress = false
        }
        return owned
    }

    override fun onConfigurationChanged(newConfig: Configuration?) {
        super.onConfigurationChanged(newConfig)
        cancelDockDrag()
        dockGrip.show(wideScreen && !state.optBoolean("observer") && !state.optBoolean("replay"))
        placeControls()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        placeControls()
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        reportDrawer()
        reportDock()
        reportSafe()
    }

    private fun placeControls() {
        if (width <= 0 || height <= 0) return
        updateSafeInsets(rootWindowInsets)
        val margin = dp(6)
        val start = cutout.left + margin
        val end = cutout.right + margin
        val upper = cutout.top + margin
        val lower = cutout.bottom + margin
        val radar = state.optJSONArray("radar")
        val radarBottom = if (radar != null && radar.length() >= 4) {
            ((radar.optDouble(1, 0.0) + radar.optDouble(3, 0.0)) * height).roundToInt()
        } else {
            dp(108)
        }
        val mapTop = (radarBottom + margin).coerceIn(upper, maxOf(upper, height - lower - dp(128)))
        val drawerWidth = minOf(width - start - end - dp(92), (width * 0.44f).roundToInt()
            .coerceIn(dp(228), dp(360))).coerceAtLeast(dp(128))
        place(top, Gravity.TOP or Gravity.RIGHT, right = end, top = upper)
        top.measure(
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
        )
        val topHeight = maxOf(top.measuredHeight, dp(36))
        place(mapTools, Gravity.TOP or Gravity.LEFT, left = start, top = mapTop)
        if (!dockDragging) {
            when (if (wideScreen) dockMode else DockMode.BottomRight) {
                DockMode.BottomRight ->
                    place(dock, Gravity.BOTTOM or Gravity.RIGHT, right = end, bottom = lower)
                DockMode.TopRight ->
                    place(dock, Gravity.TOP or Gravity.RIGHT, right = end,
                        top = upper + topDockTop(topHeight, margin))
            }
        }
        dock.measure(
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
        )
        val dockHeight = maxOf(dock.measuredHeight, dp(36))
        val dockedTop = wideScreen && dockMode == DockMode.TopRight
        val dockTop = if (dockedTop) {
            upper + topDockTop(topHeight, margin)
        } else {
            height - lower - dockHeight
        }
        val drawerTop = if (dockedTop) {
            dockTop + dockHeight + margin
        } else {
            upper + topHeight + margin
        }
        // A bottom dock sets the drawer's floor; a docked one leaves the drawer
        // at the safe bottom, where the bottom dock's edge would be.
        val drawerBottom = if (dockedTop) height - lower else dockTop - margin
        place(drawer, Gravity.TOP or Gravity.RIGHT, drawerWidth,
            (drawerBottom - drawerTop).coerceAtLeast(dp(58)),
            right = end, top = drawerTop)
        place(camera, Gravity.BOTTOM or Gravity.LEFT, dp(76), dp(76), left = start, bottom = lower)
        place(info, Gravity.BOTTOM or Gravity.LEFT, left = start, bottom = lower + dp(80))
        placeAim(margin, upper, lower)
    }

    private fun canDragDock(): Boolean =
        wideScreen && !state.optBoolean("observer") && !state.optBoolean("replay") &&
            state.isNull("aim") && !state.optBoolean("menu")

    private fun cancelDockDrag() {
        main.removeCallbacks(dockDragDelay)
        if (dockDragging) {
            dockDragging = false
            dock.alpha = 1f
            placeControls()
        }
    }

    /**
     * A long press on the dock's grip drags the dock; releasing in the upper or
     * lower half snaps it below the top row or back to the bottom right, and the
     * choice survives the next launch. Touching the grip otherwise does nothing.
     */
    private fun installDockDrag() {
        dockGrip.setOnTouchListener { _, event ->
            if (!wideScreen) return@setOnTouchListener false
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    if (!canDragDock()) return@setOnTouchListener false
                    dockDownX = event.rawX
                    dockDownY = event.rawY
                    dockDragging = false
                    main.removeCallbacks(dockDragDelay)
                    main.postDelayed(dockDragDelay, 250L)
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    if (!dockDragging &&
                        hypot(event.rawX - dockDownX, event.rawY - dockDownY) > dp(8)
                    ) {
                        main.removeCallbacks(dockDragDelay)
                    }
                    if (dockDragging) {
                        getLocationOnScreen(screenOrigin)
                        val localX = event.rawX - screenOrigin[0]
                        val localY = event.rawY - screenOrigin[1]
                        val margin = dp(6)
                        val maxLeft = (width - cutout.right - margin - dock.width)
                            .coerceAtLeast(cutout.left + margin)
                        val maxTop = (height - cutout.bottom - margin - dock.height)
                            .coerceAtLeast(cutout.top + margin)
                        // Keep the grip's centre under the finger, not the
                        // whole dock's centre, so grabbing the grip does not
                        // jump the dock sideways.
                        val gripX = dockGrip.left + dockGrip.width / 2f
                        val gripY = dockGrip.top + dockGrip.height / 2f
                        val left = (localX - gripX).roundToInt()
                            .coerceIn(cutout.left + margin, maxLeft)
                        val top = (localY - gripY).roundToInt()
                            .coerceIn(cutout.top + margin, maxTop)
                        place(dock, Gravity.TOP or Gravity.LEFT, left = left, top = top)
                    }
                    true
                }
                MotionEvent.ACTION_UP -> {
                    main.removeCallbacks(dockDragDelay)
                    if (dockDragging) {
                        dockDragging = false
                        dock.alpha = 1f
                        getLocationOnScreen(screenOrigin)
                        val localY = event.rawY - screenOrigin[1]
                        dockMode = snapDockMode(localY, height)
                        prefs.edit()
                            .putString("dock_mode", if (dockMode == DockMode.TopRight) "top" else "bottom")
                            .apply()
                        placeControls()
                    }
                    true
                }
                MotionEvent.ACTION_CANCEL -> {
                    cancelDockDrag()
                    true
                }
                else -> true
            }
        }
    }

    /**
     * The confirm/cancel row above the aimed target: the building's SHP or the
     * superweapon icon. It is moved aside from the corner controls and the
     * minimap; the bottom center stays only when the engine publishes no
     * target rectangle (unknown art, hardware-only cursor).
     */
    private fun placeAim(margin: Int, upper: Int, lower: Int) {
        val aiming = !state.isNull("aim")
        val json = state.optJSONObject("aimAt")
        if (aiming && json != null) {
            aim.measure(
                MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
                MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
            )
            val anchor = AimAnchor(
                json.optDouble("x", 0.0).toFloat(),
                json.optDouble("y", 0.0).toFloat(),
                json.optDouble("w", 0.0).toFloat(),
                json.optDouble("h", 0.0).toFloat(),
                json.optDouble("fieldX", 0.0).toFloat(),
                json.optDouble("fieldY", 0.0).toFloat(),
                json.optDouble("fieldW", 0.0).toFloat(),
                json.optDouble("fieldH", 0.0).toFloat(),
            )
            val rect = aimRect(
                anchor, width, height, aim.measuredWidth, aim.measuredHeight,
                cutout.left, cutout.right, upper, margin, aimObstacles(),
            )
            place(aim, Gravity.TOP or Gravity.LEFT, rect.width, rect.height,
                left = rect.left, top = rect.top)
        } else {
            place(aim, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL, bottom = lower + dp(49))
        }
    }

    /** The controls the aim row must not cover, the minimap included. */
    private fun aimObstacles(): List<AimRect> {
        val obstacles = mutableListOf<AimRect>()
        state.optJSONArray("radar")?.takeIf { it.length() >= 4 }?.let { radar ->
            obstacles += AimRect(
                (radar.optDouble(0) * width).roundToInt(),
                (radar.optDouble(1) * height).roundToInt(),
                (radar.optDouble(2) * width).roundToInt(),
                (radar.optDouble(3) * height).roundToInt(),
            )
        }
        for (view in listOf(top, mapTools, drawer, dock, camera, info)) {
            if (!view.isShown) continue
            val rect = Rect()
            if (!view.getGlobalVisibleRect(rect)) continue
            obstacles += AimRect(rect.left, rect.top, rect.width(), rect.height())
        }
        return obstacles
    }

    private fun place(
        view: View, gravity: Int, w: Int = LayoutParams.WRAP_CONTENT,
        h: Int = LayoutParams.WRAP_CONTENT, left: Int = 0, top: Int = 0,
        right: Int = 0, bottom: Int = 0,
    ) {
        val old = view.layoutParams as? LayoutParams
        if (old != null && old.width == w && old.height == h && old.gravity == gravity &&
            old.leftMargin == left && old.topMargin == top && old.rightMargin == right &&
            old.bottomMargin == bottom
        ) return
        view.layoutParams = LayoutParams(w, h, gravity).apply { setMargins(left, top, right, bottom) }
    }

    private fun render() {
        applyPalette(state.optString("side", "allied"))
        val visible = foreground && playing && !state.optBoolean("menu")
        show(visible)
        if (!visible) {
            cancelDockDrag()
            camera.release()
            return
        }
        val power = state.optJSONObject("power")
        stats.text = if (power == null) money(state.optInt("credits")) else {
            money(state.optInt("credits")) + "\n" +
                context.getString(R.string.hud_power_values, power.optInt("out"), power.optInt("drain"))
        }
        stats.setTextColor(if (power?.optBoolean("low") == true) WarningColor else TextColor)
        val replay = state.optBoolean("replay")
        val observer = state.optBoolean("observer") || replay
        chat.show(!replay)
        val aiming = !state.isNull("aim")
        if (observer || aiming) cancelDockDrag()
        val alert = state.optJSONArray("alert")
        event.show(alert != null)
        aim.show(aiming && !observer)
        dockGrip.show(wideScreen && !observer)
        build.show(!observer)
        orders.show(!observer)
        teams.show(!observer)
        units.show(!observer)
        powers.show(state.optJSONArray("supers").objects().isNotEmpty() && !observer)
        val displayed = panel?.takeIf { !observer && !aiming }
        drawer.show(displayed != null)
        listOf(build, orders, teams, units, powers).forEachIndexed { i, button ->
            button.background = hudBackground(if (displayed?.ordinal == i) ActiveColor else PanelColor)
        }
        if (displayed != null) renderPanel(displayed)
        renderInfo(state.optJSONObject("info").takeUnless { aiming })
        placeControls()
        if (!isLayoutRequested) {
            reportDrawer()
            reportDock()
            reportSafe()
        }
    }

    /**
     * Tell the engine the cutout-and-rounded-corner safe rect, so the timer
     * lines can end at its bottom right when the dock is at the top.
     */
    private fun reportSafe() {
        if (!foreground || !playing || state.optBoolean("menu") || width <= 0 || height <= 0) return
        val left = safeCutout.left
        val top = safeCutout.top
        val right = width - safeCutout.right
        val bottom = height - safeCutout.bottom
        if (right <= left || bottom <= top) return
        val wire = "$left,$top,$right,$bottom,$width,$height"
        if (wire == lastSafeWire) return
        lastSafeWire = wire
        command(
            "safe",
            "x" to left.toDouble() / width,
            "y" to top.toDouble() / height,
            "w" to (right - left).toDouble() / width,
            "h" to (bottom - top).toDouble() / height,
        )
    }

    /**
     * Tell the engine where the category dock is, so the superweapon timer
     * lines stay above it. Sent only when the rect changes and not mid-drag.
     */
    private fun reportDock() {
        if (!foreground || !playing || state.optBoolean("menu") || width <= 0 || height <= 0 || dockDragging) return
        val shown = dock.isShown && dock.width > 0 && dock.height > 0
        val wire = if (shown) {
            "${dock.left},${dock.top},${dock.right},${dock.bottom},$width,$height"
        } else {
            "-"
        }
        if (wire == lastDockWire) return
        lastDockWire = wire
        if (!shown) {
            command("dock", "open" to false)
        } else {
            command(
                "dock",
                "open" to true,
                "x" to dock.left.toDouble() / width,
                "y" to dock.top.toDouble() / height,
                "w" to dock.width.toDouble() / width,
                "h" to dock.height.toDouble() / height,
            )
        }
    }

    /**
     * Tell the engine where the open production drawer ends, so the superweapon
     * timer lines can stay left of it. Sent only when the rect changes.
     */
    private fun reportDrawer() {
        if (!foreground || !playing || state.optBoolean("menu") || width <= 0 || height <= 0) return
        val open = drawer.isShown && drawer.width > 0 && drawer.height > 0
        val wire = if (open) {
            "${drawer.left},${drawer.top},${drawer.right},${drawer.bottom},$width,$height"
        } else {
            "-"
        }
        if (wire == lastDrawerWire) return
        lastDrawerWire = wire
        if (!open) {
            command("drawer", "open" to false)
        } else {
            command(
                "drawer",
                "open" to true,
                "x" to drawer.left.toDouble() / width,
                "y" to drawer.top.toDouble() / height,
                "w" to drawer.width.toDouble() / width,
                "h" to drawer.height.toDouble() / height,
            )
        }
    }

    private fun applyPalette(side: String) {
        val next = HudPalette.forSide(side)
        if (next == appliedPalette && next == hudPalette) return
        hudPalette = next
        appliedPalette = next
        drawer.background = hudBackground(PanelColor)
        info.background = hudBackground(PanelColor)
        for (group in listOf(top, mapTools, dock, tabs, aim, info)) retint(group)
        camera.invalidate()
        rowViews.forEach { it.applyPalette() }
    }

    private fun retint(view: View) {
        if (view is TextView) {
            if (view.background is GradientDrawable) view.background = hudBackground(PanelColor)
            view.setTextColor(TextColor)
        }
        if (view is android.view.ViewGroup) {
            for (index in 0 until view.childCount) retint(view.getChildAt(index))
        }
    }

    private fun renderPanel(panel: Panel) {
        tabs.show(panel == Panel.Build)
        val jsonTabs = state.optJSONArray("tabs")
        if (panel == Panel.Build) {
            for (index in 0 until tabs.childCount) {
                val tab = tabs.getChildAt(index)
                tab.isEnabled = jsonTabs?.optJSONObject(index)?.optBoolean("disabled") != true
                tab.alpha = if (tab.isEnabled) 1f else 0.4f
                tab.background = hudBackground(if (index == activeTab) ActiveColor else PanelColor)
            }
        }
        val data = when (panel) {
            Panel.Build -> buildRows()
            Panel.Orders -> orderRows()
            Panel.Teams -> teamRows()
            Panel.Units -> unitRows()
            Panel.Powers -> powerRows()
        }.ifEmpty { listOf(Row("empty", context.getString(R.string.hud_empty), enabled = false)) }
        val keys = data.map { it.key }
        if (panel != renderedPanel || activeTab != renderedTab || keys != panelKeys) {
            list.removeAllViews()
            rowViews = data.map {
                HudRow(context).also { view ->
                    list.addView(view, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(49)))
                }
            }
            if (panel != renderedPanel || activeTab != renderedTab) scroll.scrollTo(0, 0)
            panelKeys.clear()
            panelKeys.addAll(keys)
            renderedPanel = panel
            renderedTab = activeTab
        }
        data.zip(rowViews).forEach { (row, view) ->
            view.bind(row, row.picture?.let(::picture))
        }
    }

    private fun buildRows(): List<Row> = state.optJSONArray("items").objects()
        .filter { it.optInt("tab") == activeTab }
        .map { item ->
            val id = item.optString("id")
            val count = item.optInt("queued")
            val busy = item.optBoolean("building")
            val hold = item.optBoolean("hold")
            val ready = item.optBoolean("ready")
            val status = when {
                ready -> context.getString(R.string.hud_ready)
                hold -> context.getString(R.string.hud_held)
                else -> money(item.optInt("cost"))
            }
            val endless = if (item.optBoolean("endless")) "  " + context.getString(R.string.hud_endless_mark) else ""
            Row(id, item.optString("name", id), status + (if (count > 0) "  ×$count" else "") + endless,
                picture = id, progress = if (busy || hold) progress(item) else null,
                enabled = item.optBoolean("enabled") || ready || busy || hold || count > 0,
                tap = { command("cameo", "id" to id) },
                hold = { command("cameo", "id" to id, "right" to true) },
                swipe = { anchor -> openCameoMenu(anchor, id, item.optBoolean("many"), item.optBoolean("endless")) })
        }

    private fun orderRows(): List<Row> {
        fun order(id: String, label: Int, lockable: Boolean = false): Row {
            val lock = state.optString("orderLock") == id
            val active = state.optBoolean(id)
            return Row(id, context.getString(label),
                when {
                    lock -> context.getString(R.string.hud_locked)
                    active -> context.getString(R.string.hud_armed)
                    else -> ""
                },
                tap = { command("order", "order" to id) },
                hold = if (lockable) ({ command("order", "order" to id, "lock" to !lock) }) else null)
        }
        val building = state.optJSONObject("building")
        val actions = if (building != null) {
            val options = mutableListOf(
                Row("repairBuilding", context.getString(R.string.hud_repair_selected),
                    tap = { command("building", "action" to "repair") }),
                Row("sellBuilding", context.getString(R.string.hud_sell_selected),
                    tap = { command("building", "action" to "sell") }),
            )
            if (building.optBoolean("factory")) options.add(
                Row("primary", context.getString(R.string.hud_primary),
                    tap = { command("building", "action" to "primary") }),
            )
            options
        } else emptyList()
        return listOf(
            order("attackMove", R.string.hud_attack_move, true),
            order("forceFire", R.string.hud_force_fire, true),
            order("stop", R.string.hud_stop), order("guard", R.string.hud_guard),
            order("deploy", R.string.hud_deploy), order("scatter", R.string.hud_scatter),
            order("follow", R.string.hud_follow), order("formation", R.string.hud_formation),
            Row("repair", context.getString(R.string.hud_repair), mode("repair"), tap = { command("repair") }),
            Row("sell", context.getString(R.string.hud_sell), mode("sell"), tap = { command("sell") }),
        ) + actions
    }

    private fun teamRows(): List<Row> = (1..5).map { team ->
        val size = state.optJSONArray("groups")?.optInt(team - 1) ?: 0
        Row("team$team", context.getString(R.string.hud_team_number, team),
            context.getString(R.string.hud_team_size, size),
            tap = { command("group", "n" to team) },
            hold = { command("group", "n" to team, "assign" to true) })
    }

    private fun unitRows(): List<Row> {
        fun combat(key: String, label: Int) = Row(key, context.getString(label), tap = {
            if (key == "all") command("combat") else command("combat", "kind" to key)
        })
        val selected = state.optJSONArray("selection").objects().map { selected ->
            val id = selected.optString("id")
            val count = selected.optInt("count")
            val hp = (selected.optDouble("hp", 0.0) * 100).roundToInt()
            Row("selected:$id", selected.optString("name", id),
                context.getString(R.string.hud_selection_status, count, hp),
                tap = { command("selectType", "id" to id) },
                hold = { command("selectAllType", "id" to id) })
        }
        return selected + listOf(
            combat("all", R.string.hud_combatants), combat("infantry", R.string.hud_infantry),
            combat("vehicle", R.string.hud_vehicles), combat("aircraft", R.string.hud_aircraft),
            Row("deselect", context.getString(R.string.hud_deselect), tap = { command("deselect") }),
        )
    }

    private fun powerRows(): List<Row> = state.optJSONArray("supers").objects().map { power ->
        val section = power.optString("section")
        val online = power.optBoolean("online")
        val ready = power.optBoolean("ready")
        val status = when {
            power.optBoolean("armed") -> R.string.hud_armed
            !online -> R.string.hud_held
            ready -> R.string.hud_ready
            else -> R.string.hud_charging
        }
        Row(section, power.optString("name", section), context.getString(status),
            picture = section, enabled = online && ready, progress = progress(power),
            tap = { command("super", "section" to section) })
    }

    /** A card swiped left: build 1, 5 or 10, endlessly, hold or cancel all
     * (`input::cameo_menu`). A structure builds one at a time. */
    private fun openCameoMenu(anchor: View, id: String, many: Boolean, endless: Boolean) {
        val menu = PopupMenu(context, anchor, Gravity.START)
        val choices = listOfNotNull(
            "1" to R.string.hud_menu_build_1,
            ("5" to R.string.hud_menu_build_5).takeIf { many },
            ("10" to R.string.hud_menu_build_10).takeIf { many },
            ("endless" to R.string.hud_menu_endless).takeIf { many },
            "hold" to R.string.hud_menu_hold,
            "cancel" to R.string.hud_menu_cancel,
        )
        choices.forEachIndexed { index, (key, label) ->
            val entry = menu.menu.add(0, index, index, label)
            if (key == "endless") {
                entry.isCheckable = true
                entry.isChecked = endless
            }
        }
        menu.setOnMenuItemClickListener { entry ->
            choices.getOrNull(entry.itemId)?.let { (key, _) ->
                command("cameoMenu", "id" to id, "action" to key)
            }
            true
        }
        menu.show()
    }

    private fun renderInfo(objectInfo: JSONObject?) {
        info.show(objectInfo != null)
        if (objectInfo == null) return
        val name = objectInfo.optString("name", objectInfo.optString("type"))
        val cost = if (objectInfo.isNull("cost")) "" else " · " + money(objectInfo.optInt("cost"))
        infoName.text = name + "\n" + context.getString(
            R.string.hud_health_values, objectInfo.optInt("hp"), objectInfo.optInt("max"),
        ) + cost
        val mine = objectInfo.optBoolean("mine")
        infoSelect.show(mine)
        infoType.show(mine)
    }

    private fun picture(id: String): Bitmap? {
        if (bitmaps.containsKey(id)) return bitmaps[id]
        val data = readPicture(id)
        if (data == null) {
            waitingPictures.add(id)
            return null
        }
        waitingPictures.remove(id)
        val w = data.getOrNull(0) ?: 0
        val h = data.getOrNull(1) ?: 0
        val bitmap = if (w > 0 && h > 0 && w.toLong() * h == data.size.toLong() - 2L) {
            Bitmap.createBitmap(data, 2, w, w, h, Bitmap.Config.ARGB_8888)
        } else null
        bitmaps[id] = bitmap
        return bitmap
    }

    private fun command(name: String, vararg params: Pair<String, Any>) {
        if (!foreground || !playing || state.optBoolean("menu")) return
        val json = JSONObject().put("c", name)
        params.forEach { (key, value) -> json.put(key, value) }
        sendCommand(json.toString())
    }

    private fun panCamera(dx: Float, dy: Float) {
        command("pan", "dx" to dx.toDouble(), "dy" to dy.toDouble())
    }

    private fun requestMenu() {
        camera.release()
        command("menu")
    }

    private fun openChat() {
        if (chatDialog != null) return
        val input = EditText(context).apply {
            setSingleLine(true)
            imeOptions = EditorInfo.IME_ACTION_SEND
        }
        val dialog = AlertDialog.Builder(context).setTitle(R.string.hud_chat).setView(input)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(R.string.hud_send) { _, _ -> sendChat(input) }.create()
        input.setOnEditorActionListener { _, id, _ ->
            if (id != EditorInfo.IME_ACTION_SEND) false else {
                sendChat(input)
                dialog.dismiss()
                true
            }
        }
        dialog.setOnDismissListener { chatDialog = null }
        chatDialog = dialog
        dialog.show()
        input.requestFocus()
        dialog.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE)
    }

    private fun sendChat(input: EditText) {
        val line = input.text.toString().trim()
        if (line.isNotEmpty()) command("chat", "text" to line)
    }

    private fun resetMatch() {
        cancelDockDrag()
        camera.release()
        panel = null
        activeTab = 0
        renderedPanel = null
        lastDrawerWire = ""
        lastDockWire = ""
        lastSafeWire = ""
        bitmaps.clear()
        waitingPictures.clear()
        chatDialog?.dismiss()
    }

    private fun toggle(label: Int, destination: Panel) = button(label) {
        panel = if (panel == destination) null else destination
        render()
    }

    private fun money(amount: Int) = context.getString(R.string.hud_money, amount)
    private fun mode(key: String) = if (state.optBoolean(key)) context.getString(R.string.hud_armed) else ""
    private fun progress(item: JSONObject) = (100 * item.optDouble("progress", 0.0)).coerceIn(0.0, 100.0).roundToInt()

    private fun row() = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }
    private fun column() = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private fun wrap() = LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT)
    private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()

    private fun text() = TextView(context).apply {
        setTextColor(TextColor)
        setTextSize(12f)
        setPadding(dp(8), dp(4), dp(8), dp(4))
        background = hudBackground(PanelColor)
        gravity = Gravity.CENTER_VERTICAL
        minHeight = dp(44)
    }

    private fun button(label: Int, action: () -> Unit) = text().apply {
        setText(label)
        gravity = Gravity.CENTER
        minWidth = dp(44)
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
        setOnClickListener { action() }
    }

    private fun View.show(visible: Boolean) {
        val next = if (visible) VISIBLE else GONE
        if (visibility != next) visibility = next
    }
}

private fun JSONArray?.objects(): List<JSONObject> =
    if (this == null) emptyList() else (0 until length()).mapNotNull(::optJSONObject)

internal data class HudPalette(
    val panel: Int,
    val active: Int,
    val border: Int,
    val text: Int,
    val warning: Int,
) {
    companion object {
        val Allied = HudPalette(
            panel = 0xE113242E.toInt(),
            active = 0xF5224F4F.toInt(),
            border = 0x9670A5AA.toInt(),
            text = 0xFFEAF5F6.toInt(),
            warning = 0xFFFFC869.toInt(),
        )
        val Soviet = HudPalette(
            panel = 0xE1341719.toInt(),
            active = 0xF5722A26.toInt(),
            border = 0x96C67C76.toInt(),
            text = 0xFFF8EEEC.toInt(),
            warning = 0xFFFFD06E.toInt(),
        )
        val Yuri = HudPalette(
            panel = 0xE1271834.toInt(),
            active = 0xF556306E.toInt(),
            border = 0x96AE86C6.toInt(),
            text = 0xFFF4EDF9.toInt(),
            warning = 0xFFFFD06E.toInt(),
        )

        fun forSide(side: String?): HudPalette = when (side) {
            "soviet" -> Soviet
            "yuri" -> Yuri
            else -> Allied
        }
    }
}

internal var hudPalette = HudPalette.Allied
internal val TextColor get() = hudPalette.text
internal val WarningColor get() = hudPalette.warning
internal val PanelColor get() = hudPalette.panel
internal val ActiveColor get() = hudPalette.active

internal fun hudBackground(color: Int) = GradientDrawable().apply {
    setColor(color)
    setStroke(1, hudPalette.border)
    cornerRadius = 9f
}

internal data class Row(
    val key: String, val title: String, val detail: String = "", val picture: String? = null,
    val enabled: Boolean = true, val progress: Int? = null,
    val tap: (() -> Unit)? = null, val hold: (() -> Unit)? = null,
    /** A swipe to the left, with the row. */
    val swipe: ((View) -> Unit)? = null,
)

/** Reused while the game updates a queue so progress never steals a pending long press. */
internal class HudRow(context: Context) : LinearLayout(context) {
    private var current: Row? = null
    private val icon = ImageView(context).apply { scaleType = ImageView.ScaleType.FIT_CENTER }
    private val title = TextView(context).apply {
        setTextColor(TextColor)
        textSize = 13f
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
    }
    private val detail = TextView(context).apply {
        setTextColor(WarningColor)
        textSize = 11f
        maxLines = 1
    }
    private val bar = ProgressBar(context, null, android.R.attr.progressBarStyleHorizontal)

    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(dp(5), 0, dp(5), 0)
        addView(icon, LayoutParams(dp(49), dp(36)))
        addView(LinearLayout(context).apply {
            orientation = VERTICAL
            setPadding(dp(5), 0, dp(2), 0)
            addView(title)
            addView(detail)
            addView(bar, LayoutParams(LayoutParams.MATCH_PARENT, dp(5)))
        }, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        setOnClickListener { current?.tap?.invoke() }
        setOnLongClickListener {
            val action = current?.hold ?: return@setOnLongClickListener false
            action()
            true
        }
        applyPalette()
    }

    /** A finger moving left from the row swipes it ([Row.swipe]); up and
     * down stay the list's scroll. */
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private var downX = 0f
    private var downY = 0f
    private var swiped = false

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        // A greyed-out card opens no menu.
        val swipe = current?.takeIf { it.enabled }?.swipe
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                swiped = false
            }
            MotionEvent.ACTION_MOVE -> if (!swiped && swipe != null) {
                val left = downX - event.x
                if (left > slop * 2 && left > abs(event.y - downY)) {
                    swiped = true
                    parent?.requestDisallowInterceptTouchEvent(true)
                    val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                    super.dispatchTouchEvent(cancel)
                    cancel.recycle()
                    swipe(this)
                    return true
                }
            }
        }
        if (swiped) {
            if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
                swiped = false
            }
            return true
        }
        return super.dispatchTouchEvent(event)
    }

    fun bind(row: Row, bitmap: Bitmap?) {
        current = row
        title.text = row.title
        detail.text = row.detail
        detail.visibility = if (row.detail.isEmpty()) GONE else VISIBLE
        icon.visibility = if (bitmap == null) GONE else VISIBLE
        if (bitmap != null && (icon.drawable as? android.graphics.drawable.BitmapDrawable)?.bitmap != bitmap) {
            icon.setImageBitmap(bitmap)
        }
        bar.visibility = if (row.progress == null) GONE else VISIBLE
        bar.progress = row.progress ?: 0
        isEnabled = row.enabled && row.tap != null
        isLongClickable = row.hold != null
        alpha = if (isEnabled) 1f else 0.55f
        contentDescription = if (row.detail.isBlank()) row.title else row.title + ", " + row.detail
    }

    fun applyPalette() {
        title.setTextColor(TextColor)
        detail.setTextColor(WarningColor)
        val fill = ColorStateList.valueOf(hudPalette.border or 0xFF000000.toInt())
        bar.progressTintList = fill
        bar.indeterminateTintList = fill
        bar.progressBackgroundTintList = ColorStateList.valueOf(ActiveColor)
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()
}
