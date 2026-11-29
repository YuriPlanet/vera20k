package org.vera20k

import android.os.Bundle
import android.view.WindowManager
import com.google.androidgamesdk.GameActivity

/**
 * The map-picture helper's activity, in the `:mappic` process.
 *
 * `android_main` in `libvera20k_mappic.so` runs the hidden map-picture run that
 * draws one HD map preview, then ends the process; this class exists only to
 * give that library a GameActivity to start from.
 */
class MapPictureActivity : GameActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        // The picture is drawn offscreen: a visible window would flash black
        // over the game and take its focus.
        window.setFlags(
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE,
        )
        window.attributes = window.attributes.apply { alpha = 0f }
        super.onCreate(savedInstanceState)
        window.attributes = window.attributes.apply { alpha = 0f }
    }

    private companion object {
        init {
            // GameActivity calls initializeNativeCode from onCreate.
            System.loadLibrary("vera20k_mappic")
        }
    }
}
