package org.vera20k

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AutofillVirtualStateTest {
    @Test
    fun stagingIsAtomicUntilEndFieldsAndSortsVisibleNodesById() {
        val state = AutofillVirtualState()

        state.beginFields()
        state.addField(3, "password", 0x81, 10, 80, 200, 40, true, "")
        state.addField(1, "username", 0x01, 10, 20, 200, 40, true, "Tanya")
        state.addField(2, "emailAddress", 0x21, 10, 50, 200, 40, false, "hidden@example.com")
        // Live fields stay empty until endFields commits the staged batch.
        assertEquals(emptyList<Int>(), state.visibleFields().map { it.id })

        val diff = state.endFields(focused = 1, hostScreenX = 100, hostScreenY = 50)!!
        assertEquals(listOf(1, 3), state.visibleFields().map { it.id })
        assertEquals(emptyList<Pair<Int, String>>(), diff.valueChanges)
        assertNull(diff.exitedId)
        assertEquals(1 to AutofillRect(110, 70, 200, 40), diff.entered)
        assertTrue(state.updateFilledText(1, "new user"))
        assertFalse(state.updateFilledText(2, "hidden"))
        assertFalse(state.updateFilledText(5, "invalid"))
        state.hold()
        assertFalse(state.updateFilledText(1, "late"))
        assertTrue(state.hasPasswordField())
        state.clear()
        assertFalse(state.updateFilledText(1, "late"))
    }

    @Test
    fun typingEmitsValueChangedWithoutRefiringFocusNotifications() {
        val state = AutofillVirtualState()

        state.beginFields()
        state.addField(1, "username", 0x01, 10, 20, 200, 40, true, "Tan")
        state.endFields(focused = 1, hostScreenX = 0, hostScreenY = 0)

        state.beginFields()
        state.addField(1, "username", 0x01, 10, 20, 200, 40, true, "Tanya")
        val diff = state.endFields(focused = 1, hostScreenX = 0, hostScreenY = 0)!!

        assertEquals(listOf(1 to "Tanya"), diff.valueChanges)
        assertNull(diff.exitedId)
        assertNull(diff.entered)
    }

    @Test
    fun focusAndScreenBoundsChangesEmitProperTransitions() {
        val state = AutofillVirtualState()

        state.beginFields()
        state.addField(1, "username", 0x01, 10, 20, 200, 40, true, "Tanya")
        state.addField(3, "password", 0x81, 10, 80, 200, 40, true, "")
        state.endFields(focused = 1, hostScreenX = 40, hostScreenY = 12)

        // Move focus from 1 -> 3 in a split-screen host at (40, 12).
        state.beginFields()
        state.addField(1, "username", 0x01, 10, 20, 200, 40, true, "Tanya")
        state.addField(3, "password", 0x81, 10, 80, 200, 40, true, "")
        val move = state.endFields(focused = 3, hostScreenX = 40, hostScreenY = 12)!!
        assertEquals(1, move.exitedId)
        assertEquals(3 to AutofillRect(50, 92, 200, 40), move.entered)

        // Host window moves on screen while same field stays focused.
        state.beginFields()
        state.addField(1, "username", 0x01, 10, 20, 200, 40, true, "Tanya")
        state.addField(3, "password", 0x81, 10, 80, 200, 40, true, "")
        val movedWindow = state.endFields(focused = 3, hostScreenX = 80, hostScreenY = 12)!!
        assertNull(movedWindow.exitedId)
        assertEquals(3 to AutofillRect(90, 92, 200, 40), movedWindow.entered)

        // Clear resets state completely.
        state.clear()
        assertEquals(emptyList<AutofillField>(), state.visibleFields())
        assertEquals(-1, state.focusedId)
    }

    @Test
    fun schemaChangeRequestsSessionRestartSoSystemRefetchesStructure() {
        val state = AutofillVirtualState()

        // Sign-in form: username + password.
        state.beginFields()
        state.addField(1, "username", 0x01, 10, 20, 200, 40, true, "SavedUser")
        state.addField(3, "password", 0x81, 10, 80, 200, 40, true, "")
        val signIn = state.endFields(focused = 3, hostScreenX = 0, hostScreenY = 0)!!
        assertFalse(signIn.restartSession)

        // Switching to Register Email-only mode must restart the Autofill session.
        state.beginFields()
        state.addField(2, "emailAddress", 0x21, 10, 50, 200, 40, true, "")
        val regEmail = state.endFields(focused = 2, hostScreenX = 0, hostScreenY = 0)!!
        assertTrue(regEmail.restartSession)
        assertNull(regEmail.exitedId)
        assertEquals(2 to AutofillRect(10, 50, 200, 40), regEmail.entered)

        // Switching from Register Email to Register Password restarts into newUsername + newPassword.
        state.beginFields()
        state.addField(1, "newUsername", 0x01, 10, 20, 200, 40, true, "NewUser")
        state.addField(3, "newPassword", 0x81, 10, 80, 200, 40, true, "")
        state.addField(4, "newPassword", 0x81, 10, 120, 200, 40, true, "")
        val regPass = state.endFields(focused = 3, hostScreenX = 0, hostScreenY = 0)!!
        assertTrue(regPass.restartSession)
        assertTrue(state.hasPasswordField())
        assertEquals(listOf(1, 3, 4), state.visibleFields().map { it.id })
        assertEquals(3 to AutofillRect(10, 80, 200, 40), regPass.entered)

        // Returning to Username after password generation keeps the [1, 3, 4]
        // session alive with focused = -1 (no popup on id=1) and emits
        // notifyValueChanged as the username is edited.
        state.beginFields()
        state.addField(1, "newUsername", 0x01, 10, 20, 200, 40, true, "NewUser2")
        state.addField(3, "newPassword", 0x81, 10, 80, 200, 40, true, "Strong!Pass1")
        state.addField(4, "newPassword", 0x81, 10, 120, 200, 40, true, "Strong!Pass1")
        val editedName = state.endFields(focused = -1, hostScreenX = 0, hostScreenY = 0)!!
        assertFalse(editedName.restartSession)
        assertEquals(3, editedName.exitedId)
        assertNull(editedName.entered)
        assertTrue(editedName.valueChanges.contains(1 to "NewUser2"))
        assertTrue(state.hasPasswordField())

        // Email-only session does not carry a password field for commit().
        state.beginFields()
        state.addField(2, "emailAddress", 0x21, 10, 50, 200, 40, true, "a@b.com")
        state.endFields(focused = 2, hostScreenX = 0, hostScreenY = 0)
        assertFalse(state.hasPasswordField())
    }
}
