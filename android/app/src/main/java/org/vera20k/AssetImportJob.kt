package org.vera20k

import java.io.EOFException
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.nio.charset.StandardCharsets
import java.nio.file.FileVisitResult
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.StandardCopyOption
import java.nio.file.attribute.BasicFileAttributes
import java.util.concurrent.atomic.AtomicReference
import java.util.zip.ZipException
import java.util.zip.ZipInputStream

/**
 * Owns one import until copying, publication and cleanup have finished.
 *
 * The copy lands in a staging directory, so a failed or cancelled import leaves
 * the previously working installation alone: only the atomic replacement of
 * `config.toml` at the end makes the new folder visible to the engine.
 */
internal class AssetImportJob private constructor() : AutoCloseable {
    @Volatile
    private var cancelled = false

    private var published = false

    /** What a cancel also stops: a wait inside the platform. */
    private var onCancel: Runnable? = null

    /** Thrown when the player abandons an import part-way through. */
    class Cancelled internal constructor() : IOException("Import cancelled")

    fun interface Copy {
        /**
         * Fills [directory] and returns its game folder: [directory] itself,
         * or the folder inside it that holds the game. The config names that
         * folder once [run] has renamed [directory] into an installation.
         */
        @Throws(IOException::class)
        fun into(directory: File): File
    }

    fun interface Config {
        @Throws(IOException::class)
        fun forDirectory(directory: File): String
    }

    /** Takes the bytes each write added, for the card's progress line. */
    fun interface Progress {
        fun copied(bytes: Long)
    }

    @Synchronized
    private fun cancel(): Boolean {
        if (published) return false
        cancelled = true
        onCancel?.run()
        return true
    }

    /**
     * Runs [action] when the player cancels, or at once if they already have:
     * a wait inside the platform, such as a cloud provider fetching the whole
     * ZIP before its first byte, cannot poll [checkCancelled].
     */
    @Synchronized
    fun whenCancelled(action: Runnable) {
        if (cancelled) action.run() else onCancel = action
    }

    @Throws(Cancelled::class)
    fun checkCancelled() {
        if (cancelled) throw Cancelled()
    }

    /**
     * Copies into a new staging folder, renames it into an installation and
     * only then points config.toml at it. Returns the installed game folder.
     */
    @Throws(IOException::class)
    fun run(filesDirectory: File, copy: Copy, config: Config): File {
        checkCancelled()
        // The old installation stays selected throughout the copy. Only the
        // final atomic config replacement makes this new directory visible.
        val staging = Files.createTempDirectory(filesDirectory.toPath(), STAGING_PREFIX)
        // Where the copy is: staging, then the installation it becomes.
        var current = staging
        try {
            val game = copy.into(staging.toFile()).toPath()
            if (!game.startsWith(staging)) throw IOException("the copy named a folder outside the import")
            return synchronized(this) {
                checkCancelled()
                // Renamed before config.toml can name it: a folder that still
                // has the staging name is never an installation, so the next
                // import may remove it after a kill ([removeAbandoned]).
                val installed = staging.resolveSibling(
                    INSTALLED_PREFIX + staging.fileName.toString().removePrefix(STAGING_PREFIX),
                )
                Files.move(staging, installed, StandardCopyOption.ATOMIC_MOVE)
                current = installed
                val installedGame = installed.resolve(staging.relativize(game)).toFile()
                val contents = config.forDirectory(installedGame)
                val temporary = Files.createTempFile(filesDirectory.toPath(), ".config-", ".tmp")
                try {
                    FileOutputStream(temporary.toFile()).use { output ->
                        output.write(contents.toByteArray(StandardCharsets.UTF_8))
                        output.fd.sync()
                    }
                    Files.move(
                        temporary,
                        File(filesDirectory, "config.toml").toPath(),
                        StandardCopyOption.ATOMIC_MOVE,
                        StandardCopyOption.REPLACE_EXISTING,
                    )
                    published = true
                } finally {
                    Files.deleteIfExists(temporary)
                }
                installedGame
            }
        } finally {
            if (!published) deleteTree(current)
        }
    }

    /**
     * Deletes the staging folders of imports the process died in. Their
     * cleanup never ran and nothing else removes them, and each can hold the
     * space this import needs. Only the job that holds admission calls this,
     * so no running import's folder is among them. Installations, from this
     * version or earlier, never carry the staging name.
     */
    fun removeAbandoned(filesDirectory: File) {
        val leftovers = filesDirectory.listFiles().orEmpty()
            .filter { it.isDirectory && it.name.startsWith(STAGING_PREFIX) }
        for (leftover in leftovers) {
            try {
                deleteTree(leftover.toPath())
            } catch (_: IOException) {
                // What stays costs only space, and the free-space check says so.
            }
        }
    }

    /**
     * Streams a ZIP of the installation into [directory] and returns its game
     * folder: the one folder nearest the top that holds the retail archives,
     * usually the folder that was zipped.
     *
     * A stream reaches the ZIP's own list of entries only at its end, so the
     * archives are checked once every entry is out, still before [run]
     * publishes anything.
     */
    @Throws(IOException::class)
    fun unzip(input: InputStream, directory: File, progress: Progress): File {
        var entries = 0
        try {
            // A name without the ZIP's UTF-8 flag decodes as Latin-1, which
            // takes every byte: a folder named in a Windows code page must not
            // stop the import. The retail files' own names are ASCII either way.
            // The buffer matters: ZipInputStream reads its source 512 bytes at a
            // time.
            ZipInputStream(input.buffered(BUFFER_BYTES), StandardCharsets.ISO_8859_1).use { zip ->
                val buffer = ByteArray(BUFFER_BYTES)
                while (true) {
                    checkCancelled()
                    val entry = zip.nextEntry ?: break
                    entries++
                    val out = entryFile(directory, entry.name)
                    if (entry.isDirectory || entry.name.endsWith('\\')) {
                        makeDirectory(out)
                        continue
                    }
                    makeDirectory(out.parentFile ?: throw IOException("cannot create ${entry.name}"))
                    FileOutputStream(out).buffered(BUFFER_BYTES).use { output ->
                        while (true) {
                            checkCancelled()
                            val count = zip.read(buffer)
                            if (count < 0) break
                            output.write(buffer, 0, count)
                            progress.copied(count.toLong())
                        }
                    }
                }
            }
        } catch (damaged: IOException) {
            // The stream's own words for a damaged or cut-off ZIP, or one it
            // cannot stream (an uncompressed entry whose size follows its
            // data), tell a player nothing on their own.
            if (damaged !is ZipException && damaged !is EOFException) throw damaged
            throw IOException(
                "cannot read that ZIP (${damaged.message}); copy it again or zip the game folder again",
                damaged,
            )
        }
        // Not a ZIP at all, or one part of a split ZIP: no entry starts it.
        if (entries == 0) throw IOException("found no files in that ZIP")
        return gameFolder(directory)
    }

    override fun close() {
        ACTIVE.compareAndSet(this, null)
    }

    // `@JvmStatic` keeps `begin`, `cancelActive` and `child` callable as
    // `AssetImportJob.begin()` from Java, as AssetImportJobTest calls them;
    // without it Java sees them only on `AssetImportJob.Companion`.
    companion object {
        private val ACTIVE = AtomicReference<AssetImportJob?>(null)

        /** What the engine opens directly; a folder without these is not RA2. */
        private val REQUIRED_ARCHIVES = listOf("ra2md.mix", "ra2.mix")

        /** How much a ZIP copy reads and writes at a time. */
        private const val BUFFER_BYTES = 1 shl 16

        /** A folder an import is still filling. */
        private const val STAGING_PREFIX = "ra2-staging-"

        /** A published installation; config.toml names one of these. */
        private const val INSTALLED_PREFIX = "ra2-import-"

        /**
         * Which retail archives a folder of [names] lacks, compared without
         * case. The engine opens both directly, so a folder without them cannot
         * be a Yuri's Revenge installation.
         */
        fun missingArchives(names: Iterable<String>): List<String> {
            val present = names.mapTo(HashSet()) { it.lowercase() }
            return REQUIRED_ARCHIVES.filterNot(present::contains)
        }

        /** The import this process is running, or `null` when one already is. */
        @JvmStatic
        fun begin(): AssetImportJob? {
            val job = AssetImportJob()
            return if (ACTIVE.compareAndSet(null, job)) job else null
        }

        /** Ask the running import to stop; false when it already published. */
        @JvmStatic
        fun cancelActive(): Boolean = ACTIVE.get()?.cancel() ?: false

        /**
         * A child of [directory] named by the chosen provider.
         *
         * A DocumentsProvider controls display names; they are not trusted
         * paths.
         * https://developer.android.com/privacy-and-security/risks/untrustworthy-contentprovider-provided-filename
         */
        @JvmStatic
        @Throws(IOException::class)
        fun child(directory: File, name: String): File {
            if (name.isEmpty() || name == "." || name == ".." ||
                name.indexOf('/') >= 0 || name.indexOf('\\') >= 0 || name.indexOf('\u0000') >= 0 ||
                File(name).isAbsolute
            ) {
                throw IOException("Invalid file name in the chosen folder")
            }
            val child = File(directory, name).canonicalFile
            if (directory.canonicalFile != child.parentFile) {
                throw IOException("File escapes the import folder")
            }
            return child
        }

        /**
         * The file a ZIP entry names inside [directory].
         *
         * A ZIP names its own entries: an absolute name or a `..` step would
         * write outside the import (zip slip), so either refuses the whole ZIP,
         * and every step still passes [child]. `\` separates steps too, as some
         * Windows tools write it.
         * https://developer.android.com/privacy-and-security/risks/zip-path-traversal
         */
        @Throws(IOException::class)
        private fun entryFile(directory: File, name: String): File {
            val steps = name.split('/', '\\')
            if (name.startsWith('/') || name.startsWith('\\') || ".." in steps) {
                throw IOException("the ZIP has a path outside its folder: $name")
            }
            return steps.filter { it.isNotEmpty() && it != "." }.fold(directory, ::child)
        }

        @Throws(IOException::class)
        private fun makeDirectory(directory: File) {
            if (!directory.isDirectory && !directory.mkdirs()) {
                throw IOException("cannot create ${directory.name}")
            }
        }

        /**
         * The unpacked ZIP's game folder: the one folder that holds the retail
         * archives, searched a level at a time from [directory] down. A zipped
         * folder keeps everything under its own name, sometimes under the
         * folder above it too, and a name in a Windows code page whose second
         * byte is `\` unpacks as one folder more. Two at the same level refuse
         * the ZIP: either could be the game.
         */
        @Throws(IOException::class)
        private fun gameFolder(directory: File): File {
            var level = listOf(directory)
            var closest = REQUIRED_ARCHIVES
            while (level.isNotEmpty()) {
                val below = mutableListOf<File>()
                val games = mutableListOf<File>()
                for (folder in level) {
                    val (folders, files) = folder.listFiles().orEmpty().partition { it.isDirectory }
                    val missing = missingArchives(files.map { it.name })
                    if (missing.isEmpty()) games += folder
                    if (missing.size < closest.size) closest = missing
                    below += folders
                }
                when (games.size) {
                    0 -> level = below
                    1 -> return games[0]
                    else -> throw IOException("that ZIP holds more than one game folder")
                }
            }
            throw IOException("that ZIP has no " + closest.joinToString(" or "))
        }

        @Throws(IOException::class)
        private fun deleteTree(root: Path) {
            Files.walkFileTree(
                root,
                object : SimpleFileVisitor<Path>() {
                    override fun visitFile(
                        file: Path,
                        attributes: BasicFileAttributes,
                    ): FileVisitResult {
                        Files.delete(file)
                        return FileVisitResult.CONTINUE
                    }

                    override fun postVisitDirectory(
                        directory: Path,
                        error: IOException?,
                    ): FileVisitResult {
                        if (error != null) throw error
                        Files.delete(directory)
                        return FileVisitResult.CONTINUE
                    }
                },
            )
        }
    }
}
