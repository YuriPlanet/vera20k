package org.vera20k

import java.io.File
import java.io.IOException

/**
 * The launch protocol a launcher in the same APK uses to start one match
 * (`docs/en/android.md`, "Launching a match from a launcher").
 *
 * The launcher prepares a run directory the way the desktop launcher does
 * (`spawn.ini`, the scenario file, `config.toml`) and starts [VeraActivity]
 * with [ACTION_SPAWN] and the directory in [EXTRA_RUN_DIR]. The engine runs
 * the desktop `-SPAWN` launch in it, and the activity answers with
 * [EXTRA_EXIT_CODE] when the match ends.
 */
object RunDir {
    /** The action of the intent that starts a match. */
    const val ACTION_SPAWN = "org.vera20k.action.SPAWN"

    /** The absolute path of the prepared run directory. */
    const val EXTRA_RUN_DIR = "org.vera20k.RUN_DIR"

    /** The result extra: the engine's exit status, 0 for a clean end. */
    const val EXTRA_EXIT_CODE = "org.vera20k.EXIT_CODE"

    /**
     * What [VeraActivity.takeRunDir] tells the engine when [ACTION_SPAWN]
     * arrived with a directory that [validate] refused. The engine then ends
     * the process with [REJECTED_EXIT_CODE] instead of showing the menu a
     * launcher did not ask for.
     */
    const val REJECTED = "rejected"

    /** The exit status of a launch that was refused or could not start. */
    const val REJECTED_EXIT_CODE = 2

    /**
     * The run directory `raw` names, or null when it must not be used: it has
     * to be an absolute path to an existing directory strictly inside the
     * app's private [filesDir]. Both sides are resolved through symbolic links
     * first, so a link or a `..` cannot lead out of the private folder, and the
     * files folder itself is refused because it holds the app's own settings.
     */
    fun validate(raw: String?, filesDir: File): File? {
        if (raw.isNullOrEmpty() || raw.indexOf('\u0000') >= 0) return null
        val requested = File(raw)
        if (!requested.isAbsolute) return null
        return try {
            val root = filesDir.canonicalFile
            val dir = requested.canonicalFile
            if (dir != root && dir.isDirectory && dir.toPath().startsWith(root.toPath())) {
                dir
            } else {
                null
            }
        } catch (error: IOException) {
            null
        }
    }
}
