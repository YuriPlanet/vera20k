package org.vera20k

/**
 * The engine's headless commands for a launcher that cannot run a command
 * line (docs/en/android.md, "Headless commands from a launcher").
 *
 * Needs no Activity, Application or window; any process of the APK may call it.
 */
object VeraHeadless {
    init {
        // Loading is per process and idempotent, so a process that also runs
        // VeraActivity (which loads the same library) is fine.
        System.loadLibrary("vera20k_android")
    }

    /**
     * Runs one desktop command and returns the JSON line it prints on stdout.
     *
     * @param args the desktop command line without the program name, e.g.
     *   `["--probe", "--ra2-dir", "/x", "--map", "/y"]`, `["--version"]`,
     *   `["--generate-map", "--code", "VR1-..", "--output", "/z.map"]`.
     * @param workDir the absolute directory whose config.toml and VERA.INI the
     *   command reads. Pass the same directory (the app's files directory) on
     *   every call.
     * @throws RuntimeException with the text the desktop command prints on
     *   stderr when the command fails.
     * @throws IllegalArgumentException when [args] is not a headless command.
     *
     * Blocking and possibly slow (it reads the game's archives): call it off
     * the UI thread. Calls are serialized.
     */
    @JvmStatic
    fun run(args: Array<String>, workDir: String): String {
        HeadlessArgs.validate(args, workDir)
        return nativeRun(args, workDir)
    }

    /** The JNI binding of [run]; call [run], which checks the arguments first. */
    @JvmStatic
    external fun nativeRun(args: Array<String>, workDir: String): String
}
