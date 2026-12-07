package org.vera20k

import org.junit.Assert.assertThrows
import org.junit.Test

class HeadlessArgsTest {
    @Test
    fun theThreeLauncherCommandsAreAccepted() {
        HeadlessArgs.validate(arrayOf("--version"), "/data")
        HeadlessArgs.validate(arrayOf("--probe", "--map", "/m"), "/data")
        HeadlessArgs.validate(arrayOf("--generate-map", "--code", "VR1-x", "--output", "/o"), "/data")
    }

    @Test
    fun anythingElseIsRefused() {
        assertThrows(IllegalArgumentException::class.java) { HeadlessArgs.validate(emptyArray(), "/data") }
        assertThrows(IllegalArgumentException::class.java) { HeadlessArgs.validate(arrayOf("-SPAWN"), "/data") }
        assertThrows(IllegalArgumentException::class.java) { HeadlessArgs.validate(arrayOf("--version"), "data") }
        assertThrows(IllegalArgumentException::class.java) { HeadlessArgs.validate(arrayOf("--probe", "a\u0000b"), "/data") }
    }
}
