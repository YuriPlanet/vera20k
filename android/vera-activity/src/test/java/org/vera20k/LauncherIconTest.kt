package org.vera20k

import android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
import android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DISABLED
import android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_ENABLED
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LauncherIconTest {
    @Test
    fun aFreshInstallListsTheManifestsIconWithoutASwitch() {
        // Neither alias set yet: the start-up check has to see the manifest's
        // icon as already in effect, or it switches and closes the game.
        assertTrue(launcherEntryShown(COMPONENT_ENABLED_STATE_DEFAULT, declared = true))
        assertFalse(launcherEntryShown(COMPONENT_ENABLED_STATE_DEFAULT, declared = false))
    }

    @Test
    fun thePlayersPickOverridesTheManifest() {
        assertTrue(launcherEntryShown(COMPONENT_ENABLED_STATE_ENABLED, declared = false))
        assertFalse(launcherEntryShown(COMPONENT_ENABLED_STATE_DISABLED, declared = true))
    }

    @Test
    fun anEmbeddedLauncherApkHasNoIconToSwitch() {
        assertTrue(iconSwitchAvailable(wantedDeclared = true, otherDeclared = true))
        assertFalse(iconSwitchAvailable(wantedDeclared = false, otherDeclared = false))
        assertFalse(iconSwitchAvailable(wantedDeclared = true, otherDeclared = false))
    }
}
