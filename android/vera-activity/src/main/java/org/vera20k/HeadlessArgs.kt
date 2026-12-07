package org.vera20k

/**
 * Argument check for [VeraHeadless.run], kept apart so a JVM test can run it
 * without loading the native library.
 */
internal object HeadlessArgs {
    /** The desktop commands a launcher runs, each the first argument. */
    private val COMMANDS = setOf("--version", "--probe", "--generate-map")

    /** @throws IllegalArgumentException when [args] or [workDir] cannot be a headless command. */
    fun validate(args: Array<String>, workDir: String) {
        require(args.isNotEmpty() && args[0] in COMMANDS) {
            "not a headless command: expected one of ${COMMANDS.joinToString()}"
        }
        require(args.none { it.contains('\u0000') }) { "an argument contains a NUL character" }
        require(workDir.startsWith("/")) { "workDir must be an absolute path" }
    }
}
