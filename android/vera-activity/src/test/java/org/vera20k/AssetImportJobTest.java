package org.vera20k;

import static org.junit.Assert.*;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

public class AssetImportJobTest {
    @Rule public TemporaryFolder temporary = new TemporaryFolder();

    @Test public void rejectsTraversalAndSymlinksOutsideTheImportFolder() throws Exception {
        File directory = temporary.newFolder("import");
        Path outside = temporary.newFile("config.toml").toPath();
        assertThrows(IOException.class, () -> AssetImportJob.child(directory, "../config.toml"));
        assertThrows(IOException.class, () -> AssetImportJob.child(directory, "..\\config.toml"));
        assertEquals(new File(directory, "ra2md.mix").getCanonicalFile(),
                AssetImportJob.child(directory, "ra2md.mix"));
        boolean symlinkCreated;
        try {
            Files.createSymbolicLink(directory.toPath().resolve("rules.ini"), outside);
            symlinkCreated = true;
        } catch (IOException | UnsupportedOperationException | SecurityException unavailable) {
            // Windows may require a privilege that the contributor does not have.
            symlinkCreated = false;
        }
        if (symlinkCreated) {
            assertThrows(IOException.class, () -> AssetImportJob.child(directory, "rules.ini"));
        }
    }

    @Test public void failedCopyLeavesTheOldInstallAndRetryHasNoStaleRules() throws Exception {
        File files = temporary.newFolder("files");
        Path oldRules = Files.createDirectory(files.toPath().resolve("old")).resolve("RULESMD.INI");
        write(oldRules, "old rules");
        Path config = files.toPath().resolve("config.toml");
        write(config, "old config");
        File[] failedDirectory = new File[1];
        try (AssetImportJob job = begin()) {
            assertThrows(IOException.class, () -> job.run(files, directory -> {
                failedDirectory[0] = directory;
                write(AssetImportJob.child(directory, "RULESMD.INI").toPath(), "stale");
                throw new IOException("copy failed");
            }, directory -> {
                throw new AssertionError("a failed copy must not publish config");
            }));
            assertFalse(failedDirectory[0].exists());
            assertEquals("old config", read(config));
            assertEquals("old rules", read(oldRules));
        }
        try (AssetImportJob retry = begin()) {
            File installed = retry.run(files, directory -> {
                assertFalse(AssetImportJob.child(directory, "RULESMD.INI").exists());
                write(AssetImportJob.child(directory, "ra2md.mix").toPath(), "new assets");
                assertEquals("old config", read(config));
                return directory;
            }, directory -> {
                assertEquals("old config", read(config));
                return "new config";
            });
            assertNotEquals(failedDirectory[0], installed);
            assertFalse(AssetImportJob.child(installed, "RULESMD.INI").exists());
            assertEquals("new assets", read(installed.toPath().resolve("ra2md.mix")));
            assertEquals("new config", read(config));
            assertEquals("old rules", read(oldRules));
        }
    }

    @Test public void cancellationKeepsAdmissionUntilCleanupAndCloseWithoutPublishing() throws Exception {
        File files = temporary.newFolder("files");
        Path config = files.toPath().resolve("config.toml");
        write(config, "old config");
        File[] cancelledDirectory = new File[1];
        int[] stopped = new int[1];
        try (AssetImportJob job = begin()) {
            assertThrows(AssetImportJob.Cancelled.class, () -> job.run(files, directory -> {
                cancelledDirectory[0] = directory;
                job.whenCancelled(() -> stopped[0]++);
                write(AssetImportJob.child(directory, "ra2md.mix").toPath(), "partial");
                assertTrue(AssetImportJob.cancelActive());
                assertEquals("a platform wait stops with the import", 1, stopped[0]);
                job.whenCancelled(() -> stopped[0]++);
                assertEquals("a wait that starts after Cancel stops at once", 2, stopped[0]);
                assertBusy();
                job.checkCancelled();
                return directory;
            }, directory -> {
                throw new AssertionError("a cancelled copy must not publish config");
            }));
            assertFalse(cancelledDirectory[0].exists());
            assertEquals("old config", read(config));
            assertBusy();
        }
        try (AssetImportJob retry = begin()) {
            retry.checkCancelled();
        }
    }

    @Test public void theNextImportRemovesAKilledImportsFolderButNoInstallation() throws Exception {
        File files = temporary.newFolder("files");
        String[] staging = new String[1];
        try (AssetImportJob job = begin()) {
            assertThrows(IOException.class, () -> job.run(files, directory -> {
                staging[0] = directory.getName();
                throw new IOException("copy failed");
            }, directory -> {
                throw new AssertionError("a failed copy must not publish config");
            }));
        }
        // A killed import never reaches that cleanup, so its folder stays.
        Path killed = Files.createDirectories(files.toPath().resolve(staging[0]).resolve("Maps"));
        write(killed.resolve("tour.map"), "partial");
        File installed;
        try (AssetImportJob job = begin()) {
            job.removeAbandoned(files);
            assertFalse(Files.exists(killed.getParent()));
            installed = job.run(files, directory -> {
                write(AssetImportJob.child(directory, "ra2md.mix").toPath(), "assets");
                return directory;
            }, directory -> "new config");
        }
        try (AssetImportJob job = begin()) {
            job.removeAbandoned(files);
        }
        assertEquals("assets", read(installed.toPath().resolve("ra2md.mix")));
    }

    @Test public void zipEntriesOutsideTheImportFolderRefuseTheZip() throws Exception {
        File files = temporary.newFolder("files");
        Path config = files.toPath().resolve("config.toml");
        write(config, "old config");
        for (String escape : new String[] {"../config.toml", "/config.toml"}) {
            byte[] archive = zip("ra2md.mix", "assets", "ra2.mix", "assets", escape, "taken over");
            File[] staging = new File[1];
            try (AssetImportJob job = begin()) {
                IOException refused = assertThrows(IOException.class, () -> job.run(files, directory -> {
                    staging[0] = directory;
                    return job.unzip(new ByteArrayInputStream(archive), directory, copied -> {});
                }, directory -> {
                    throw new AssertionError("a ZIP that escapes its folder must not publish config");
                }));
                assertTrue(refused.getMessage(), refused.getMessage().contains(escape));
            }
            assertFalse(staging[0].exists());
            assertEquals("old config", read(config));
        }
    }

    @Test public void zipWithoutTheArchivesIsRefusedBeforePublishing() throws Exception {
        File files = temporary.newFolder("files");
        Path config = files.toPath().resolve("config.toml");
        write(config, "old config");
        byte[] archive = zip("RA2/ra2md.mix", "assets", "RA2/rulesmd.ini", "rules");
        File[] staging = new File[1];
        try (AssetImportJob job = begin()) {
            IOException refused = assertThrows(IOException.class, () -> job.run(files, directory -> {
                staging[0] = directory;
                return job.unzip(new ByteArrayInputStream(archive), directory, copied -> {});
            }, directory -> {
                throw new AssertionError("a ZIP without ra2.mix must not publish config");
            }));
            assertEquals("that ZIP has no ra2.mix", refused.getMessage());
        }
        assertFalse(staging[0].exists());
        assertEquals("old config", read(config));
    }

    @Test public void zipWithOneTopFolderPublishesThatFolder() throws Exception {
        File files = temporary.newFolder("files");
        Path config = files.toPath().resolve("config.toml");
        // A zipped folder, as macOS writes it: its own top folder, a
        // `__MACOSX` folder beside it and archive names in any case. Zipping
        // the folder above it as well still finds the game.
        for (String above : new String[] {"", "Games/"}) {
            byte[] archive = zip(
                    above + "Yuri's Revenge/", "",
                    above + "Yuri's Revenge/RA2MD.MIX", "expansion",
                    above + "Yuri's Revenge/ra2.mix", "base",
                    above + "Yuri's Revenge/Maps/", "",
                    above + "Yuri's Revenge/Maps/tour.map", "map",
                    "__MACOSX/" + above + "Yuri's Revenge/._ra2.mix", "fork");
            long[] copied = new long[1];
            try (AssetImportJob job = begin()) {
                File installed = job.run(files,
                        directory -> job.unzip(new ByteArrayInputStream(archive), directory,
                                bytes -> copied[0] += bytes),
                        directory -> "ra2_dir = " + directory.getName());
                assertTrue(installed.toPath().startsWith(files.toPath()));
                assertTrue(installed.toString(), installed.toPath().endsWith(above + "Yuri's Revenge"));
                assertEquals("expansion", read(installed.toPath().resolve("RA2MD.MIX")));
                assertEquals("map", read(installed.toPath().resolve("Maps/tour.map")));
                assertEquals("ra2_dir = Yuri's Revenge", read(config));
            }
            assertEquals("expansion".length() + "base".length() + "map".length() + "fork".length(),
                    copied[0]);
        }
    }

    // Android's java.nio.file.Files, which these tests compile against, has no
    // readString or writeString.
    private static void write(Path file, String text) throws IOException {
        Files.write(file, text.getBytes(StandardCharsets.UTF_8));
    }

    private static String read(Path file) throws IOException {
        return new String(Files.readAllBytes(file), StandardCharsets.UTF_8);
    }

    /** A ZIP of `name, contents` pairs; a name ending in `/` is a folder. */
    private static byte[] zip(String... entries) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (ZipOutputStream zip = new ZipOutputStream(bytes)) {
            for (int i = 0; i < entries.length; i += 2) {
                zip.putNextEntry(new ZipEntry(entries[i]));
                zip.write(entries[i + 1].getBytes(StandardCharsets.UTF_8));
                zip.closeEntry();
            }
        }
        return bytes.toByteArray();
    }

    private static AssetImportJob begin() {
        AssetImportJob job = AssetImportJob.begin();
        assertNotNull("a completed job must release admission", job);
        return job;
    }

    private static void assertBusy() {
        AssetImportJob unexpected = AssetImportJob.begin();
        if (unexpected != null) unexpected.close();
        assertNull("an active job must keep admission until close", unexpected);
    }
}
