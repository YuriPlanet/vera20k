package org.vera20k

import android.content.Context
import android.graphics.Rect
import android.util.SparseArray
import android.view.View
import android.view.ViewStructure
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue
import android.widget.EditText

internal data class AutofillRect(
    val left: Int,
    val top: Int,
    val width: Int,
    val height: Int,
) {
    val right: Int get() = left + width
    val bottom: Int get() = top + height

    fun offset(dx: Int, dy: Int): AutofillRect =
        AutofillRect(left + dx, top + dy, width, height)
}

internal data class AutofillField(
    val id: Int,
    val hint: String,
    val inputType: Int,
    val bounds: AutofillRect,
    var text: String,
    var visible: Boolean,
)

internal data class AutofillSyncDiff(
    val valueChanges: List<Pair<Int, String>>,
    val restartSession: Boolean,
    val exitedId: Int?,
    val entered: Pair<Int, AutofillRect>?,
)

/**
 * Pure virtual-Autofill state machine backing [AutofillOverlayView].
 *
 * Staging updates into a fresh map until [endFields] keeps [visibleFields]
 * atomic for `onProvideAutofillVirtualStructure`, lets [endFields] diff old vs
 * new text for `notifyValueChanged`, and emits `notifyViewExited` /
 * `notifyViewEntered` only when focus or screen bounds actually change.
 */
internal class AutofillVirtualState {
    private val fields = LinkedHashMap<Int, AutofillField>()
    private var staged: LinkedHashMap<Int, AutofillField>? = null
    private var submitted = false
    var focusedId: Int = View.NO_ID
        private set
    private var focusedScreenBounds: AutofillRect? = null

    fun beginFields() {
        staged = LinkedHashMap()
    }

    fun addField(
        id: Int,
        hint: String,
        inputType: Int,
        left: Int,
        top: Int,
        width: Int,
        height: Int,
        visible: Boolean,
        text: String,
    ) {
        val target = staged ?: return
        target[id] = AutofillField(
            id = id,
            hint = hint,
            inputType = inputType,
            bounds = AutofillRect(left, top, width, height),
            text = text,
            visible = visible,
        )
    }

    fun endFields(focused: Int, hostScreenX: Int, hostScreenY: Int): AutofillSyncDiff? {
        val next = staged ?: return null
        staged = null

        val previousSchema = fields.values
            .filter { it.visible }
            .sortedBy { it.id }
            .map { it.id to it.hint }
        val nextSchema = next.values
            .filter { it.visible }
            .sortedBy { it.id }
            .map { it.id to it.hint }
        val restartSession = previousSchema.isNotEmpty() && previousSchema != nextSchema

        val valueChanges = ArrayList<Pair<Int, String>>()
        if (!restartSession) {
            for ((id, field) in next) {
                val previous = fields[id]
                if (previous != null && previous.text != field.text && field.visible) {
                    valueChanges.add(id to field.text)
                }
            }
        }

        val previousFocus = focusedId
        val nextFocusField = next[focused]?.takeIf { it.visible }
        val nextFocusId = nextFocusField?.id ?: View.NO_ID
        val nextScreenBounds = nextFocusField?.bounds?.offset(hostScreenX, hostScreenY)

        fields.clear()
        fields.putAll(next)

        var exitedId: Int? = null
        var entered: Pair<Int, AutofillRect>? = null
        if (restartSession) {
            focusedId = nextFocusId
            focusedScreenBounds = nextScreenBounds
            if (nextScreenBounds != null) {
                entered = nextFocusId to nextScreenBounds
            }
        } else if (nextFocusId != previousFocus) {
            if (previousFocus != View.NO_ID) {
                exitedId = previousFocus
            }
            focusedId = nextFocusId
            focusedScreenBounds = nextScreenBounds
            if (nextScreenBounds != null) {
                entered = nextFocusId to nextScreenBounds
            }
        } else if (nextScreenBounds != null && nextScreenBounds != focusedScreenBounds) {
            focusedScreenBounds = nextScreenBounds
            entered = nextFocusId to nextScreenBounds
        }

        return AutofillSyncDiff(valueChanges, restartSession, exitedId, entered)
    }

    fun canFill(id: Int): Boolean = !submitted && fields[id]?.visible == true

    fun updateFilledText(id: Int, text: String): Boolean {
        if (!canFill(id)) return false
        val field = fields.getValue(id)
        field.text = text
        return true
    }

    /** Visible virtual nodes in deterministic ascending-id order. */
    fun visibleFields(): List<AutofillField> =
        fields.values.filter { it.visible }.sortedBy { it.id }

    /** Whether the current live session carries a password field worth committing. */
    fun hasPasswordField(): Boolean =
        fields.values.any { it.visible && (it.hint == "password" || it.hint == "newPassword") }

    fun hold() {
        submitted = true
    }

    fun clear() {
        submitted = false
        staged = null
        fields.clear()
        focusedId = View.NO_ID
        focusedScreenBounds = null
    }
}

/**
 * A transparent, non-drawing host for the WOL form's virtual Autofill nodes.
 *
 * The game draws its own Edit boxes on a SurfaceView, so Android's Autofill
 * framework has no real views to inspect. This overlay exposes the account
 * fields as ViewStructure children with parent-relative [ViewStructure.setDimens]
 * bounds and screen-absolute [AutofillManager.notifyViewEntered] bounds; the
 * system password manager can then fill them and offer generated passwords.
 */
class AutofillOverlayView(
    context: Context,
    private val onFill: (IntArray, Array<String>) -> Unit,
) : View(context) {
    private val manager = context.getSystemService(AutofillManager::class.java)
    private val state = AutofillVirtualState()
    private val screenOrigin = IntArray(2)

    init {
        importantForAutofill = IMPORTANT_FOR_AUTOFILL_YES
        isFocusable = false
        isClickable = false
        setWillNotDraw(true)
    }

    fun beginFields() {
        state.beginFields()
    }

    fun addField(
        id: Int,
        hint: String,
        inputType: Int,
        left: Int,
        top: Int,
        width: Int,
        height: Int,
        visible: Boolean,
        text: String,
    ) {
        state.addField(id, hint, inputType, left, top, width, height, visible, text)
    }

    fun endFields(focused: Int) {
        getLocationOnScreen(screenOrigin)
        val diff = state.endFields(focused, screenOrigin[0], screenOrigin[1]) ?: return
        if (diff.restartSession) {
            manager?.cancel()
        }
        for ((id, text) in diff.valueChanges) {
            manager?.notifyValueChanged(this, id, AutofillValue.forText(text))
        }
        diff.exitedId?.let { id ->
            manager?.notifyViewExited(this, id)
        }
        diff.entered?.let { (id, bounds) ->
            manager?.notifyViewEntered(
                this,
                id,
                Rect(bounds.left, bounds.top, bounds.right, bounds.bottom),
            )
        }
    }

    fun holdSession() = state.hold()

    fun commitSession() {
        if (state.hasPasswordField()) {
            manager?.commit()
        } else {
            manager?.cancel()
        }
        state.clear()
    }

    fun cancelSession() {
        manager?.cancel()
        state.clear()
    }

    override fun onProvideAutofillVirtualStructure(structure: ViewStructure, flags: Int) {
        super.onProvideAutofillVirtualStructure(structure, flags)
        val visible = state.visibleFields()
        if (visible.isEmpty()) return
        val host = structure.autofillId ?: return
        structure.setChildCount(visible.size)
        visible.forEachIndexed { index, field ->
            val child = structure.newChild(index) ?: return@forEachIndexed
            child.setAutofillId(host, field.id)
            child.setClassName(EditText::class.java.name)
            if (field.hint.isNotEmpty()) {
                child.setAutofillHints(arrayOf(field.hint))
            }
            child.setInputType(field.inputType)
            child.setAutofillType(View.AUTOFILL_TYPE_TEXT)
            child.setAutofillValue(AutofillValue.forText(field.text))
            child.setDimens(
                field.bounds.left,
                field.bounds.top,
                0,
                0,
                field.bounds.width,
                field.bounds.height,
            )
            child.setEnabled(true)
            child.setFocusable(true)
            child.setFocused(field.id == state.focusedId)
            child.setVisibility(View.VISIBLE)
        }
    }

    override fun autofill(values: SparseArray<AutofillValue>) {
        super.autofill(values)
        if ((0 until values.size()).any { !state.canFill(values.keyAt(it)) }) return
        val ids = ArrayList<Int>(values.size())
        val texts = ArrayList<String>(values.size())
        for (i in 0 until values.size()) {
            val id = values.keyAt(i)
            val value = values.valueAt(i) ?: continue
            if (!value.isText) continue
            val text = value.textValue?.toString() ?: continue
            if (!state.updateFilledText(id, text)) continue
            manager?.notifyValueChanged(this, id, AutofillValue.forText(text))
            ids.add(id)
            texts.add(text)
        }
        if (ids.isNotEmpty()) {
            onFill(ids.toIntArray(), texts.toTypedArray())
        }
    }
}
