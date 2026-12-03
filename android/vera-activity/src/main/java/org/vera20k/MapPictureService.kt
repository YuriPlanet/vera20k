package org.vera20k

import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.os.Process

/**
 * The map-picture helper's home, in the `:mappic` process.
 *
 * A service, not an activity: starting an activity pauses the game's own and
 * winit stops its surface and audio, so a picture froze the menus for the
 * seconds it took. With no activity nothing pauses: the picture renders
 * offscreen in this process and the game keeps playing.
 */
class MapPictureService : Service() {
    private companion object {
        init {
            System.loadLibrary("vera20k_mappic")
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        Thread({
            try {
                nativeRun()
            } finally {
                stopSelf(startId)
                // The process loaded a map; a fresh one renders the next.
                Process.killProcess(Process.myPid())
            }
        }, "mappic").start()
        return START_NOT_STICKY
    }

    /** Draws the request in `files/tmp/mappic-request`; true when it wrote one. */
    private external fun nativeRun(): Boolean
}
