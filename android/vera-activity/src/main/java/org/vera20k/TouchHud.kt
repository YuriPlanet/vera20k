package org.vera20k

import android.app.AlertDialog
import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.Layout
import android.text.TextUtils
import android.util.TypedValue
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
import java.util.Locale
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
    private var tabCount = 4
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
    private var drawerRequiredWidth = 0
    private var flashing = false
    private var lastFlashLit = false
    private var tabDesiredWidth = 0
    private val titlePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = sp(13f)
    }
    private val detailPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = sp(11f)
    }
    private var appliedPalette = hudPalette
    private var appliedSide = ""
    private var hudLang = ""
    private var hudContext: Context = context
    private val labeledButtons = mutableListOf<Pair<TextView, Int>>()
    private val labeledIcons = mutableListOf<Pair<ImageView, Int>>()
    private var menuIsClose = false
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

    private val powerIcon = hudStatIcon(R.drawable.ic_hud_power)
    private val powerValue = valueText()
    private val powerBlock = row().apply {
        background = hudBackground(PanelColor)
        setPaddingRelative(dp(4), 0, dp(8), 0)
        addView(powerIcon, LinearLayout.LayoutParams(dp(24), dp(44)))
        addView(powerValue, wrap())
    }
    private val moneyIcon = hudStatIcon(R.drawable.ic_hud_money)
    private val moneyValue = valueText()
    private val moneyBlock = row().apply {
        background = hudBackground(PanelColor)
        setPaddingRelative(dp(4), 0, dp(8), 0)
        addView(moneyIcon, LinearLayout.LayoutParams(dp(24), dp(44)))
        addView(moneyValue, wrap())
    }
    private val chat = hudIcon(R.drawable.ic_hud_chat, R.string.hud_chat, ::openChat)
    private val menu = hudIcon(R.drawable.ic_hud_menu, R.string.hud_menu, ::requestMenu)
    private val top = row().apply {
        addView(moneyBlock, wrap())
        addView(powerBlock, wrap())
        addView(chat, wrap())
        addView(menu, wrap())
    }
    private val event = hudIcon(R.drawable.ic_hud_alert, R.string.hud_alert) { command("event") }
    private val mapTools = row().apply {
        addView(hudIcon(R.drawable.ic_hud_base, R.string.hud_base) { command("base") }, wrap())
        addView(event, wrap())
    }
    private val repair = hudIcon(R.drawable.ic_hud_repair, R.string.hud_repair) { command("repair") }
    private val sell = hudIcon(R.drawable.ic_hud_sell, R.string.hud_sell) { command("sell") }
    private val build = dockIcon(R.drawable.ic_hud_factory, R.string.hud_build, Panel.Build)
    private val orders = dockIcon(R.drawable.ic_hud_orders, R.string.hud_orders, Panel.Orders)
    private val teams = dockIcon(R.drawable.ic_hud_teams, R.string.hud_teams, Panel.Teams)
    private val units = dockIcon(R.drawable.ic_hud_units, R.string.hud_units, Panel.Units)
    private val powers = dockIcon(R.drawable.ic_hud_powers, R.string.hud_powers, Panel.Powers)
    private val dockGrip = text().apply {
        text = "\u22ee\u22ee"
        setPadding(dp(4), 0, dp(4), 0)
        alpha = 0.7f
    }
    private val dock = row().apply {
        addView(dockGrip, wrap())
        addView(repair, LinearLayout.LayoutParams(dp(44), dp(44)))
        addView(sell, LinearLayout.LayoutParams(dp(44), dp(44)))
        listOf(build, orders, teams, units).forEach {
            addView(it, LinearLayout.LayoutParams(dp(44), dp(44)))
        }
        addView(powers, LinearLayout.LayoutParams(dp(44), dp(44)))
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
            val pictureWait = drawer.isShown && waitingPictures.isNotEmpty() &&
                (panel == Panel.Build || panel == Panel.Powers)
            val flashFlip = flashing && flashLit() != lastFlashLit
            if (wire != lastWire) {
                lastWire = wire
                state = if (wire.isEmpty()) JSONObject() else JSONObject(wire)
                val nowPlaying = state.optInt("v") == 1 && state.optBoolean("inGame")
                if (playing && !nowPlaying) resetMatch()
                playing = nowPlaying
                render()
            } else if (flashFlip) {
                render()
            } else if (pictureWait) {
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
        listOf(
            R.drawable.ic_hud_structures,
            R.drawable.ic_hud_defences,
            R.drawable.ic_hud_infantry,
            R.drawable.ic_hud_vehicles,
            R.drawable.ic_hud_aircraft,
            R.drawable.ic_hud_naval,
        ).forEachIndexed { index, icon ->
            val label = listOf(
                R.string.hud_structures,
                R.string.hud_defences,
                R.string.hud_infantry,
                R.string.hud_vehicles,
                R.string.hud_aircraft,
                R.string.hud_naval,
            )[index]
            val button = ImageView(context).apply {
                setImageResource(icon)
                scaleType = ImageView.ScaleType.CENTER
                setPadding(dp(10), dp(10), dp(10), dp(10))
                minimumWidth = dp(44)
                minimumHeight = dp(44)
                isClickable = true
                isFocusable = true
                background = hudBackground(PanelColor)
                imageTintList = ColorStateList.valueOf(TextColor)
                contentDescription = hudContext.getString(label)
                tooltipText = contentDescription
                show(index < tabCount)
                setOnClickListener {
                    activeTab = index
                    command("tab", "tab" to index)
                    render()
                }
            }
            labeledIcons += button to label
            tabs.addView(button, LinearLayout.LayoutParams(0, dp(44), 1f))
        }
        layoutTabs()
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
        if (hudLang.isNotEmpty()) {
            hudContext = localizedContext(hudLang)
        }
        titlePaint.textSize = sp(13f)
        detailPaint.textSize = sp(11f)
        layoutTabs()
        drawerRequiredWidth = 0
        cancelDockDrag()
        dockGrip.show(
            wideScreen && !state.optBoolean("observer") && !state.optBoolean("replay") &&
                !state.optBoolean("watching"),
        )
        if (drawer.isShown) {
            panel?.let(::renderPanel)
        }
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
        val drawerWidth = drawerWidthPx(
            drawerRequiredWidth,
            width - start - end,
            resources.configuration.fontScale,
            resources.displayMetrics.density,
            tabCount,
        )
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
            !state.optBoolean("watching") && state.isNull("aim") && !state.optBoolean("menu")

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
        applyLanguage(state.optString("lang"))
        applyPalette(state.optString("side", "allied"))
        val visible = foreground && playing && !state.optBoolean("menu")
        show(visible)
        if (!visible) {
            cancelDockDrag()
            camera.release()
            return
        }
        val power = state.optJSONObject("power")
        val credits = state.optInt("credits")
        moneyValue.text = java.text.NumberFormat.getIntegerInstance(
            hudContext.resources.configuration.locales[0],
        ).format(credits)
        moneyValue.setTextColor(TextColor)
        moneyIcon.contentDescription = hudContext.getString(R.string.hud_money, credits)
        powerBlock.show(power != null)
        if (power != null) {
            powerValue.text = "${power.optInt("out")} / ${power.optInt("drain")}"
            powerValue.setTextColor(if (power.optBoolean("low")) WarningColor else TextColor)
            powerIcon.contentDescription = hudContext.getString(
                R.string.hud_power_values,
                power.optInt("out"),
                power.optInt("drain"),
            )
        }
        val replay = state.optBoolean("replay")
        val watching = state.optBoolean("watching")
        val observer = state.optBoolean("observer") || replay || watching
        chat.show(!replay && !watching)
        applyMenuIcon(replay || watching)
        val aiming = !state.isNull("aim")
        if (observer || aiming) cancelDockDrag()
        val alert = state.optJSONArray("alert")
        event.show(alert != null)
        aim.show(aiming && !observer)
        dockGrip.show(wideScreen && !observer)
        repair.show(!observer)
        sell.show(!observer)
        repair.background = hudBackground(if (state.optBoolean("repair")) ActiveColor else PanelColor)
        sell.background = hudBackground(if (state.optBoolean("sell")) ActiveColor else PanelColor)
        val factoryReady = state.optBoolean("factoryReady")
        val superReady = state.optBoolean("superReady")
        flashing = factoryReady || superReady
        build.show(!observer)
        orders.show(!observer)
        teams.show(!observer)
        units.show(!observer)
        powers.show(state.optJSONArray("supers").objects().isNotEmpty() && !observer)
        val displayed = panel?.takeIf { !observer && !aiming }
        val nextTabs = if (state.optJSONArray("tabs")?.length() == 6) 6 else 4
        if (nextTabs != tabCount) {
            tabCount = nextTabs
            if (activeTab >= tabCount) activeTab = 3
            for (index in 0 until tabs.childCount) {
                tabs.getChildAt(index).show(index < tabCount)
            }
            drawerRequiredWidth = 0
            layoutTabs()
            tabs.requestLayout()
        }
        drawer.show(displayed != null)
        val lit = flashLit()
        lastFlashLit = lit
        listOf(build, orders, teams, units, powers).forEachIndexed { i, button ->
            val selected = displayed?.ordinal == i
            val flash = when (i) {
                0 -> factoryReady && displayed != Panel.Build
                4 -> superReady && displayed != Panel.Powers
                else -> false
            }
            button.background = hudBackground(
                if (selected || (flash && lit)) ActiveColor else PanelColor,
            )
        }
        if (displayed != null) renderPanel(displayed)
        renderInfo(state.optJSONObject("info").takeUnless { aiming }, observer)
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

    private fun localizedContext(tag: String): Context {
        val locale = Locale.forLanguageTag(tag)
        val config = Configuration(resources.configuration).apply {
            setLocale(locale)
            setLayoutDirection(locale)
        }
        return context.createConfigurationContext(config)
    }

    /**
     * Follow the engine's selected language (which can differ from the Android
     * system locale and change inside the in-game pause menu) for every static
     * button, formatted row string, RTL layout direction, and drawer width.
     */
    private fun applyLanguage(tag: String) {
        if (tag.isEmpty() || tag == hudLang) return
        hudLang = tag
        hudContext = localizedContext(tag)
        val locale = Locale.forLanguageTag(tag)
        layoutDirection = if (TextUtils.getLayoutDirectionFromLocale(locale) == LAYOUT_DIRECTION_RTL) {
            LAYOUT_DIRECTION_RTL
        } else {
            LAYOUT_DIRECTION_LTR
        }
        for ((button, label) in labeledButtons) {
            button.text = hudContext.getString(label)
        }
        for ((icon, label) in labeledIcons) {
            icon.contentDescription = hudContext.getString(label)
            icon.tooltipText = icon.contentDescription
        }
        updateMenuLabel()
        camera.updateLabels(hudContext)
        drawerRequiredWidth = 0
        layoutTabs()
        tabs.requestLayout()
        requestLayout()
    }

    private fun applyMenuIcon(close: Boolean) {
        if (menuIsClose == close) return
        menuIsClose = close
        menu.setImageResource(if (close) R.drawable.ic_hud_close else R.drawable.ic_hud_menu)
        updateMenuLabel()
    }

    private fun updateMenuLabel() {
        val label = if (menuIsClose) R.string.hud_close else R.string.hud_menu
        menu.contentDescription = hudContext.getString(label)
        menu.tooltipText = menu.contentDescription
    }

    private fun applyPalette(side: String) {
        if (side != appliedSide) {
            appliedSide = side
            moneyIcon.setImageResource(
                if (side == "allied") R.drawable.ic_hud_money else R.drawable.ic_hud_ruble,
            )
        }
        val next = HudPalette.forSide(side)
        if (next == appliedPalette && next == hudPalette) return
        hudPalette = next
        appliedPalette = next
        drawer.background = hudBackground(PanelColor)
        info.background = hudBackground(PanelColor)
        powerBlock.background = hudBackground(PanelColor)
        moneyBlock.background = hudBackground(PanelColor)
        for (group in listOf(top, mapTools, dock, tabs, aim, info)) retint(group)
        camera.invalidate()
        rowViews.forEach { it.applyPalette() }
    }

    private fun retint(view: View) {
        if (view is TextView) {
            if (view.background is GradientDrawable) view.background = hudBackground(PanelColor)
            view.setTextColor(TextColor)
        }
        if (view is ImageView) {
            if (view.background is GradientDrawable) view.background = hudBackground(PanelColor)
            view.imageTintList = ColorStateList.valueOf(TextColor)
        }
        if (view is android.view.ViewGroup) {
            for (index in 0 until view.childCount) retint(view.getChildAt(index))
        }
    }

    private fun renderPanel(panel: Panel) {
        tabs.show(panel == Panel.Build)
        val jsonTabs = state.optJSONArray("tabs")
        val lit = flashLit()
        if (panel == Panel.Build) {
            val readyTabs = readyBuildTabs()
            for (index in 0 until tabs.childCount) {
                val tab = tabs.getChildAt(index)
                tab.show(index < tabCount)
                if (index >= tabCount) continue
                tab.isEnabled = jsonTabs?.optJSONObject(index)?.optBoolean("disabled") != true
                tab.alpha = if (tab.isEnabled) 1f else 0.4f
                val active = index == activeTab
                val blink = index in 0..1 && readyTabs[index] && !active
                tab.background = hudBackground(if (active || (blink && lit)) ActiveColor else PanelColor)
            }
        }
        val data = when (panel) {
            Panel.Build -> buildRows()
            Panel.Orders -> orderRows()
            Panel.Teams -> teamRows()
            Panel.Units -> unitRows()
            Panel.Powers -> powerRows()
        }.ifEmpty { listOf(Row("empty", hudContext.getString(R.string.hud_empty), enabled = false)) }
        val keys = data.map { it.key }
        if (panel != renderedPanel || activeTab != renderedTab || keys != panelKeys) {
            list.removeAllViews()
            rowViews = data.map {
                HudRow(context).also { view ->
                    list.addView(view, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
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
            view.setReadyBlink(row.ready, lit)
        }
        rememberDrawerWidth(data)
    }

    private fun readyBuildTabs(): BooleanArray {
        val ready = BooleanArray(4)
        state.optJSONArray("items")?.objects()?.forEach { item ->
            if (item.optBoolean("ready")) {
                val tab = item.optInt("tab", -1)
                if (tab in ready.indices) ready[tab] = true
            }
        }
        return ready
    }

    /** Fixed 1.33 s full cycle (0.665 s lit, 0.665 s idle), independent of sim speed. */
    private fun flashLit(): Boolean =
        (android.os.SystemClock.uptimeMillis() / 665L) % 2L == 0L

    /**
     * Measure the widest title/detail this panel has shown so far and let the
     * drawer grow to it, up to the soft cap. Monotonic so paging or unlocking a
     * building never makes the drawer jump narrower.
     */
    private fun rememberDrawerWidth(rows: List<Row>) {
        var required = minOf(tabDesiredWidth, dp(DRAWER_SOFT_MAX_DP))
        for (row in rows) {
            val text = maxOf(
                titlePaint.measureText(row.title),
                detailPaint.measureText(row.detail),
            )
            val chrome = if (row.picture != null) dp(74) else dp(25)
            required = maxOf(required, chrome + text.roundToInt() + dp(8))
        }
        if (required > drawerRequiredWidth) {
            drawerRequiredWidth = required
            placeControls()
        }
    }

    /** Equal 44 dp icon tabs plus the drawer's 8 dp horizontal padding (184 dp for 4, 272 dp for 6). */
    private fun layoutTabs() {
        for (index in 0 until tabs.childCount) {
            (tabs.getChildAt(index).layoutParams as LinearLayout.LayoutParams).weight = 1f
        }
        tabDesiredWidth = dp(drawerMinDp(tabCount))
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
                ready -> hudContext.getString(R.string.hud_ready)
                hold -> hudContext.getString(R.string.hud_held)
                else -> money(item.optInt("cost"))
            }
            val endless = if (item.optBoolean("endless")) "  " + hudContext.getString(R.string.hud_endless_mark) else ""
            Row(id, item.optString("name", id), status + (if (count > 0) "  ×$count" else "") + endless,
                picture = id, progress = if (busy || hold) progress(item) else null,
                enabled = item.optBoolean("enabled") || ready || busy || hold || count > 0,
                tap = { command("cameo", "id" to id) },
                hold = { command("cameo", "id" to id, "right" to true) },
                ready = ready,
                swipe = { anchor -> openCameoMenu(anchor, id, item.optBoolean("many"), item.optBoolean("endless")) })
        }

    private fun orderRows(): List<Row> {
        fun order(id: String, label: Int, lockable: Boolean = false): Row {
            val lock = state.optString("orderLock") == id
            val active = state.optBoolean(id)
            return Row(id, hudContext.getString(label),
                when {
                    lock -> hudContext.getString(R.string.hud_locked)
                    active -> hudContext.getString(R.string.hud_armed)
                    else -> ""
                },
                tap = { command("order", "order" to id) },
                hold = if (lockable) ({ command("order", "order" to id, "lock" to !lock) }) else null)
        }
        val building = state.optJSONObject("building")
        val actions = if (building != null) {
            val options = mutableListOf(
                Row("repairBuilding", hudContext.getString(R.string.hud_repair_selected),
                    tap = { command("building", "action" to "repair") }),
                Row("sellBuilding", hudContext.getString(R.string.hud_sell_selected),
                    tap = { command("building", "action" to "sell") }),
            )
            if (building.optBoolean("factory")) options.add(
                Row("primary", hudContext.getString(R.string.hud_primary),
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
            Row("repair", hudContext.getString(R.string.hud_repair), mode("repair"), tap = { command("repair") }),
            Row("sell", hudContext.getString(R.string.hud_sell), mode("sell"), tap = { command("sell") }),
        ) + actions
    }

    private fun teamRows(): List<Row> = (1..5).map { team ->
        val size = state.optJSONArray("groups")?.optInt(team - 1) ?: 0
        Row("team$team", hudContext.getString(R.string.hud_team_number, team),
            hudContext.getString(R.string.hud_team_size, size),
            tap = { command("group", "n" to team) },
            hold = { command("group", "n" to team, "assign" to true) })
    }

    private fun unitRows(): List<Row> {
        fun combat(key: String, label: Int) = Row(key, hudContext.getString(label), tap = {
            if (key == "all") command("combat") else command("combat", "kind" to key)
        })
        val selected = state.optJSONArray("selection").objects().map { selected ->
            val id = selected.optString("id")
            val count = selected.optInt("count")
            val hp = (selected.optDouble("hp", 0.0) * 100).roundToInt()
            Row("selected:$id", selected.optString("name", id),
                hudContext.getString(R.string.hud_selection_status, count, hp),
                tap = { command("selectType", "id" to id) },
                hold = { command("selectAllType", "id" to id) })
        }
        return selected + listOf(
            combat("all", R.string.hud_combatants), combat("infantry", R.string.hud_infantry),
            combat("vehicle", R.string.hud_vehicles), combat("aircraft", R.string.hud_aircraft),
            Row("deselect", hudContext.getString(R.string.hud_deselect), tap = { command("deselect") }),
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
        Row(section, power.optString("name", section), hudContext.getString(status),
            picture = section, enabled = online && ready, progress = progress(power),
            tap = { command("super", "section" to section) }, ready = online && ready)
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
            val entry = menu.menu.add(0, index, index, hudContext.getString(label))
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

    private fun renderInfo(objectInfo: JSONObject?, observer: Boolean) {
        info.show(objectInfo != null)
        if (objectInfo == null) return
        val name = objectInfo.optString("name", objectInfo.optString("type"))
        val cost = if (objectInfo.isNull("cost")) "" else " · " + money(objectInfo.optInt("cost"))
        infoName.text = name + "\n" + hudContext.getString(
            R.string.hud_health_values, objectInfo.optInt("hp"), objectInfo.optInt("max"),
        ) + cost
        val mine = objectInfo.optBoolean("mine") && !observer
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
        val dialog = AlertDialog.Builder(context)
            .setTitle(hudContext.getString(R.string.hud_chat))
            .setView(input)
            .setNegativeButton(hudContext.getString(android.R.string.cancel), null)
            .setPositiveButton(hudContext.getString(R.string.hud_send)) { _, _ -> sendChat(input) }
            .create()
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
        drawerRequiredWidth = 0
        flashing = false
        camera.release()
        panel = null
        activeTab = 0
        tabCount = 4
        for (index in 0 until tabs.childCount) {
            tabs.getChildAt(index).show(index < tabCount)
        }
        layoutTabs()
        renderedPanel = null
        lastDrawerWire = ""
        lastDockWire = ""
        lastSafeWire = ""
        bitmaps.clear()
        waitingPictures.clear()
        chatDialog?.dismiss()
        applyMenuIcon(false)
    }

    private fun valueText() = text().apply {
        background = null
        setPaddingRelative(dp(2), 0, dp(4), 0)
        maxLines = 1
    }

    private fun hudStatIcon(icon: Int) = ImageView(context).apply {
        setImageResource(icon)
        scaleType = ImageView.ScaleType.CENTER
        imageTintList = ColorStateList.valueOf(TextColor)
    }

    private fun hudIcon(icon: Int, label: Int, action: () -> Unit) = ImageView(context).apply {
        setImageResource(icon)
        scaleType = ImageView.ScaleType.CENTER
        setPadding(dp(10), dp(10), dp(10), dp(10))
        minimumWidth = dp(44)
        minimumHeight = dp(44)
        isClickable = true
        isFocusable = true
        background = hudBackground(PanelColor)
        imageTintList = ColorStateList.valueOf(TextColor)
        contentDescription = hudContext.getString(label)
        tooltipText = contentDescription
        setOnClickListener { action() }
    }.also { labeledIcons += it to label }

    private fun dockIcon(icon: Int, label: Int, destination: Panel) = ImageView(context).apply {
        setImageResource(icon)
        scaleType = ImageView.ScaleType.CENTER
        setPadding(dp(10), dp(10), dp(10), dp(10))
        minimumWidth = dp(44)
        minimumHeight = dp(44)
        isClickable = true
        isFocusable = true
        background = hudBackground(PanelColor)
        imageTintList = ColorStateList.valueOf(TextColor)
        contentDescription = hudContext.getString(label)
        tooltipText = contentDescription
        setOnClickListener {
            panel = if (panel == destination) null else destination
            render()
        }
    }.also { labeledIcons += it to label }


    private fun money(amount: Int) = hudContext.getString(R.string.hud_money, amount)
    private fun mode(key: String) = if (state.optBoolean(key)) hudContext.getString(R.string.hud_armed) else ""
    private fun progress(item: JSONObject) = (100 * item.optDouble("progress", 0.0)).coerceIn(0.0, 100.0).roundToInt()

    private fun row() = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }
    private fun column() = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private fun wrap() = LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT)
    private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()
    private fun sp(value: Float) =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, value, resources.displayMetrics)

    private fun text() = TextView(context).apply {
        setTextColor(TextColor)
        setTextSize(12f)
        setPadding(dp(8), dp(4), dp(8), dp(4))
        background = hudBackground(PanelColor)
        gravity = Gravity.CENTER_VERTICAL
        minHeight = dp(44)
    }

    private fun button(label: Int, action: () -> Unit) = text().apply {
        text = hudContext.getString(label)
        labeledButtons += this to label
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
    val ready: Boolean = false,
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
        maxLines = 2
        ellipsize = TextUtils.TruncateAt.END
        includeFontPadding = false
        setLineSpacing(0f, 0.92f)
        breakStrategy = Layout.BREAK_STRATEGY_BALANCED
        hyphenationFrequency = Layout.HYPHENATION_FREQUENCY_NORMAL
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
        setPaddingRelative(dp(5), 0, dp(5), 0)
        minimumHeight = dp(49)
        addView(icon, LayoutParams(dp(49), dp(36)))
        addView(LinearLayout(context).apply {
            orientation = VERTICAL
            setPaddingRelative(dp(5), 0, dp(2), 0)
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

    fun setReadyBlink(ready: Boolean, lit: Boolean) {
        background = if (ready) {
            hudBackground(if (lit) ActiveColor else PanelColor)
        } else {
            null
        }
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
