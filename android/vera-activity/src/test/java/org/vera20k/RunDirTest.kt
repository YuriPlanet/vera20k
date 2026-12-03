package org.vera20k

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class RunDirTest {
    @get:Rule
    val temp = TemporaryFolder()

    private fun filesDir(): File = temp.newFolder("files")

    @Test
    fun aDirectoryInsideTheFilesFolderIsAccepted() {
        val files = filesDir()
        val run = File(files, "run/1").also { it.mkdirs() }
        assertEquals(run.canonicalFile, RunDir.validate(run.path, files))
    }

    @Test
    fun anythingThatIsNotAnExistingAbsoluteDirectoryIsRefused() {
        val files = filesDir()
        File(files, "plain.txt").writeText("x")
        assertNull(RunDir.validate(null, files))
        assertNull(RunDir.validate("", files))
        assertNull(RunDir.validate("run/1", files))
        assertNull(RunDir.validate(File(files, "missing").path, files))
        assertNull(RunDir.validate(File(files, "plain.txt").path, files))
        assertNull(RunDir.validate(File(files, "run\u0000x").path, files))
    }

    @Test
    fun theFilesFolderItselfAndItsNeighboursAreRefused() {
        val files = filesDir()
        val sibling = temp.newFolder("files-evil")
        val outside = temp.newFolder("other")
        assertNull(RunDir.validate(files.path, files))
        assertNull(RunDir.validate(sibling.path, files))
        assertNull(RunDir.validate(outside.path, files))
    }

    @Test
    fun dotDotCannotLeaveTheFilesFolder() {
        val files = filesDir()
        val outside = temp.newFolder("other")
        File(files, "run").mkdirs()
        assertNull(RunDir.validate("${files.path}/run/../../other", files))
        assertEquals(
            File(files, "run").canonicalFile,
            RunDir.validate("${files.path}/run/../run", files),
        )
        assertNull(RunDir.validate(outside.path, files))
    }

    @Test
    fun aLinkCannotLeadOutOfTheFilesFolder() {
        val files = filesDir()
        val outside = temp.newFolder("other")
        val link = File(files, "link")
        try {
            Files.createSymbolicLink(link.toPath(), outside.toPath())
        } catch (error: Exception) {
            assumeTrue("symbolic links unavailable", false)
        }
        assertNull(RunDir.validate(link.path, files))
    }
}
