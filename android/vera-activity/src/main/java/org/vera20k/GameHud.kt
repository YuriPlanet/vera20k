package org.vera20k

import android.app.Activity
import android.view.MotionEvent
import android.view.View

/**
 * A touch HUD supplied by the app that embeds this library, drawn over the match in place of the built-in one
 * (`TouchHud`). The app names a [GameHudFactory] on `VeraActivity` in its manifest:
 *
 * ```xml
 * <activity android:name="org.vera20k.VeraActivity" tools:node="merge">
 *   <meta-data android:name="org.vera20k.HUD_FACTORY" android:value="com.example.MyHudFactory" />
 * </activity>
 * ```
 *
 * Without that entry, or when the class cannot be created, the built-in HUD is used and nothing else changes.
 * The factory needs a public no-argument constructor. What the HUD reads and sends is the engine's touch HUD
 * protocol (docs/en/wasm.md "Touch HUD"): [GameHudBridge.state] is `touch_hud_state`, [GameHudBridge.command] is
 * `touch_hud_command`, [GameHudBridge.picture] is `touch_hud_picture`. All three belong to the UI thread.
 */
interface GameHudBridge {
    /** The HUD state as JSON, or null while the engine has none (no match, HUD off). */
    fun state(): String?

    /** One press, as the command JSON the protocol names. */
    fun command(json: String)

    /** A cameo or superweapon picture as `[width, height, ...argb pixels]`; null when there is none yet. */
    fun picture(id: String): IntArray?
}

/** The view the activity adds over the match, and what it needs to tell it. */
interface GameHud {
    /** The overlay, matched to the window. Added once, after the engine has registered the bridge. */
    val view: View

    /** The activity is in front (true) or paused (false): start and stop polling here. */
    fun setForeground(resumed: Boolean)

    /** Whether a stylus or mouse press at this point is on one of the HUD's controls (else the battlefield takes it). */
    fun ownsHardwarePress(event: MotionEvent): Boolean
}

fun interface GameHudFactory {
    fun create(activity: Activity, bridge: GameHudBridge): GameHud
}
