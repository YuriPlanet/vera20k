package org.vera20k

import android.app.Activity
import android.app.ActivityManager.TaskDescription
import android.content.ComponentName
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.provider.DocumentsContract
import android.provider.Settings
import android.text.InputType
import android.graphics.Bitmap
import android.graphics.Rect
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.PointerIcon
import android.view.RoundedCorner
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import com.google.androidgamesdk.GameActivity
import android.app.ProgressDialog
import android.content.DialogInterface
import androidx.activity.OnBackPressedCallback
import androidx.core.content.FileProvider
import java.io.BufferedOutputStream
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.concurrent.CancellationException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * The app's activity: [GameActivity] plus the one Android feature the NDK
 * cannot reach on its own — the system folder picker.
 *
 * The engine runs on [GameActivity]'s surface and thread; this class adds no
 * UI beyond the platform's. GameActivity is the backend that carries text
 * input, so the engine's chat edits can take IME events here. It starts
 * `ACTION_OPEN_DOCUMENT_TREE`, or `ACTION_OPEN_DOCUMENT` for a ZIP, for the
 * asset-import dialog and hands the choice back to Rust through
 * [nativeOnFolderPicked], because a Storage Access Framework document has no
 * filesystem path: only Java's `ContentResolver` can read it.
 */
class VeraActivity : GameActivity() {
    /** How far the screen's top-left corner hides the game, in screen pixels.
     * The UI thread writes them and the game thread reads them. */
    @Volatile
    private var displayInsetLeft = 0
    @Volatile
    private var displayInsetTop = 0

    /** The cutout and corner radius at the window's top-left (`display_insets`). */
    fun displayInsetLeft(): Int = displayInsetLeft

    fun displayInsetTop(): Int = displayInsetTop

    /**
     * Starts the map-picture helper, [MapPictureService] in the `:mappic`
     * process, which draws the request the menus wrote. Called from Rust
     * through `util::mappic`'s hook. Android cannot re-execute the game binary
     * for a hidden map-picture run, so the helper loads a library of its own.
     * A service, not an activity: an activity would pause this one, and the
     * game would freeze for the picture's few seconds.
     */
    fun startMapPicture() {
        startService(Intent(this, MapPictureService::class.java))
    }

    /**
     * Mark the focused edit as a password box (or not), so the keyboard's
     * dictionary and suggestions never learn it. Called from Rust through
     * [org.vera20k]'s `ime_secret` hook as the login page's focus moves.
     *
     * A keyboard that is already up keeps the editor info it attached with, so
     * the input method has to be restarted to read the new one; without that the
     * password field would keep the previous field's mode and the other way
     * round.
     */
    fun setImeKind(secret: Boolean) {
        val inputType = if (secret) {
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        } else {
            InputType.TYPE_CLASS_TEXT
        }
        val imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or
            if (secret) EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else 0
        setImeEditorInfoFields(inputType, EditorInfo.IME_ACTION_DONE, imeOptions)
        val view = mSurfaceView ?: return
        getSystemService(InputMethodManager::class.java)?.restartInput(view)
    }

    private var autofillOverlay: AutofillOverlayView? = null

    // ---- Virtual Autofill bridge (WOL account fields) ----

    fun jniBeginAutofillFields() {
        runOnUiThread { autofillOverlay?.beginFields() }
    }

    fun jniAddAutofillField(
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
        runOnUiThread {
            autofillOverlay?.addField(id, hint, inputType, left, top, width, height, visible, text)
        }
    }

    fun jniEndAutofillFields(focused: Int) {
        runOnUiThread { autofillOverlay?.endFields(focused) }
    }

    fun jniHoldAutofill() {
        runOnUiThread { autofillOverlay?.holdSession() }
    }

    fun jniCommitAutofill() {
        runOnUiThread { autofillOverlay?.commitSession() }
    }

    fun jniCancelAutofill() {
        runOnUiThread { autofillOverlay?.cancelSession() }
    }

    private external fun nativeAutofillBatch(ids: IntArray, texts: Array<String>)

    override fun onCreate(savedInstanceState: Bundle?) {
        // GameActivity defaults to TYPE_NULL (0), which puts its InputConnection
        // into raw-key mode (fullEditor = false, mForwardKeyEvents = true). Its
        // sendKeyEvent then dispatches KEYCODE_DEL to the view's OnKeyListener
        // and also calls processKeyEvent itself, deleting two characters per
        // backspace and leaving Chinese IMEs without a text editor.
        setImeEditorInfoFields(
            InputType.TYPE_CLASS_TEXT,
            EditorInfo.IME_ACTION_DONE,
            EditorInfo.IME_FLAG_NO_FULLSCREEN,
        )
        super.onCreate(savedInstanceState)
        // BACK always goes to the game: a match takes it as the Escape key (the
        // pause menu's key), a shell page as its own Back, and a score page as
        // its Continue. The activity never finishes the task on BACK; the
        // game's own Exit confirmation does. The dispatcher covers the key on
        // API 26-32 and the predictive-back gesture on API 33+
        // (`enableOnBackInvokedCallback` in the manifest).
        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    nativeBackPressed()
                }
            },
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val overlay = AutofillOverlayView(this) { ids, texts -> nativeAutofillBatch(ids, texts) }
            addContentView(
                overlay,
                ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                ),
            )
            autofillOverlay = overlay
        }
        window.decorView.setOnApplyWindowInsetsListener { _, insets ->
            updateDisplayInsets(insets)
            if (gestureExcluded) setBackGestureExcluded(true)
            insets
        }
        window.decorView.requestApplyInsets()
        // Only a match keeps the system's edge gestures off the game surface; a
        // menu keeps the system back gesture. `onResume` starts the poll that
        // follows the match state, and `dispatchKeyEvent` below drops the BACK
        // keys hardware pointers produce as well.
        setBackGestureExcluded(false)
        window.decorView.setOnHoverListener { _, event ->
            if (stylusInput.isHardwarePointer(event)) {
                stylusInput.forward(event)
                true
            } else {
                false
            }
        }
        // The engine draws its own pointer; the system one would trail it.
        window.decorView.pointerIcon = PointerIcon.create(
            Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888),
            0f,
            0f,
        )
        pruneModShortcuts()
        clearPickedModParts()
    }

    private fun updateDisplayInsets(insets: WindowInsets) {
        if (Build.VERSION.SDK_INT < 28) {
            return
        }
        val cutout = insets.displayCutout
        var left = cutout?.safeInsetLeft ?: 0
        // Vertical only the cutout: the rounded corner stays inside `x < radius`
        // and the horizontal offset already clears it, so the top stays flush
        // like the desktop.
        val top = cutout?.safeInsetTop ?: 0
        if (Build.VERSION.SDK_INT >= 31) {
            val corner = insets.getRoundedCorner(RoundedCorner.POSITION_TOP_LEFT)
            if (corner != null) {
                left = maxOf(left, corner.radius)
            }
        }
        displayInsetLeft = left
        displayInsetTop = top
    }

    private companion object {
        init {
            // GameActivity calls initializeNativeCode from onCreate, so the
            // game's library has to be loaded first. NativeActivity loaded it
            // from the manifest's `android.app.lib_name`; GameActivity has no
            // such metadata.
            System.loadLibrary("vera20k_android")
        }

        /** The manifest meta-data naming an embedding app's `GameHudFactory` (GameHud.kt). */
        const val HUD_FACTORY_KEY = "org.vera20k.HUD_FACTORY"

        /** Unique within this activity; "VR" in ASCII. */
        const val REQUEST_PICK_FOLDER = 0x5652

        /** The Mods page's system file manager pickers. */
        const val REQUEST_EXPORT_MOD = 0x5654
        const val REQUEST_MOD_ZIP = 0x5655
        const val REQUEST_MOD_FOLDER = 0x5656

        /** The import's ZIP picker, beside [REQUEST_PICK_FOLDER]. */
        const val REQUEST_PICK_ZIP = 0x5657

        /** A retail installation is about 1.5 GB; leave headroom for the copy. */
        const val REQUIRED_BYTES = 1700L shl 20

        /** How many bytes may pass between two progress callbacks. */
        const val PROGRESS_STEP_BYTES = 16L shl 20

        /** The intent extra a pinned shortcut carries (`docs/en/android.md`). */
        const val EXTRA_ENTRY = "org.vera20k.ENTRY"

        /** The folders under `tmp/` that hold what Add Mod's pickers copied in. */
        const val PICKED_PREFIX = "mod-import-"

        /** The two launcher entries; exactly one is enabled at a time. */
        const val LAUNCHER_RETAIL = "org.vera20k.LauncherRetail"
        const val LAUNCHER_VERA = "org.vera20k.LauncherVera"
    }

    /** The folder an export picker is waiting for; empty when none is. */
    private var pendingExport = ""
    /** Owned by the UI thread until the ZIP worker has finished, even after Cancel. */
    private var zipDialog: ProgressDialog? = null

    /** The export's two toasts, in the player's language (`VERA:ModExported`). */
    private var exportDone = ""
    private var exportFailed = ""

    /** The pickers' toast when a copy fails (`VERA:ModActionFailed`). */
    private var pickFailed = ""

    /** A mod part a picker copied in, waiting for the engine to take it. */
    @Volatile
    private var pickedModPart = ""

    /** The system file manager, showing ZIPs only (Add Mod and the import). */
    private fun zipPicker() = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
        addCategory(Intent.CATEGORY_OPENABLE)
        type = "application/zip"
        putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/zip", "application/x-zip-compressed"))
    }

    /** Lets the player pick a mod ZIP; the copy lands in `tmp/`. */
    fun pickModZip(failed: String): Boolean {
        pickFailed = failed
        return try {
            startActivityForResult(zipPicker(), REQUEST_MOD_ZIP)
            true
        } catch (error: Throwable) {
            android.util.Log.w("Vera20k", "no picker for a mod zip: $error")
            false
        }
    }

    /** Lets the player pick a mod folder; the copy lands in `tmp/`. */
    fun pickModFolder(failed: String): Boolean {
        pickFailed = failed
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
            )
        }
        return try {
            startActivityForResult(intent, REQUEST_MOD_FOLDER)
            true
        } catch (error: Throwable) {
            android.util.Log.w("Vera20k", "no picker for a mod folder: $error")
            false
        }
    }

    /** The part a picker copied in, once; `app::shell_mod_import` takes it. */
    fun takePickedModPart(): String {
        val part = pickedModPart
        pickedModPart = ""
        return part
    }

    /**
     * Deletes the copies the pickers made in `tmp/`. The engine calls it once
     * Add Mod is done with them (installed, failed or closed), and a new
     * activity clears what a killed process left.
     */
    fun clearPickedModParts() {
        pickedModPart = ""
        File(filesDir, "tmp").listFiles()?.forEach { part ->
            if (part.name.startsWith(PICKED_PREFIX)) {
                part.deleteRecursively()
            }
        }
    }

    /** Exports `folder` from the app's `Mods` into a picked folder. */
    fun exportMod(folder: String, done: String, failed: String): Boolean {
        pendingExport = folder
        exportDone = done
        exportFailed = failed
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
            )
        }
        return try {
            startActivityForResult(intent, REQUEST_EXPORT_MOD)
            true
        } catch (error: Throwable) {
            android.util.Log.w("Vera20k", "no folder picker for export: $error")
            false
        }
    }

    /** Packs `folder` into a cache ZIP, shows progress, then opens the share panel. */
    fun exportModZip(folder: String, done: String, failed: String, progressMessage: String): Boolean {
        runOnUiThread {
            if (isFinishing || isDestroyed) return@runOnUiThread
            if (zipDialog != null) {
                toast(failed)
                return@runOnUiThread
            }
            val cancelled = AtomicBoolean(false)
            val dialog = ProgressDialog(this).apply {
                setProgressStyle(ProgressDialog.STYLE_HORIZONTAL)
                max = 1000
                setMessage(progressMessage)
                setCancelable(true)
                setCanceledOnTouchOutside(false)
                setOnCancelListener { cancelled.set(true) }
                setButton(DialogInterface.BUTTON_NEGATIVE, getString(android.R.string.cancel)) { _, _ ->
                    cancel()
                }
            }
            zipDialog = dialog
            dialog.show()
            Thread { writeAndShareMod(folder, done, failed, cancelled, dialog) }.start()
        }
        return true
    }

    /**
     * Disables pinned shortcuts whose mod is gone, so an old icon cannot start
     * the original game as if it were the mod.
     */
    private fun pruneModShortcuts() {
        val manager = getSystemService(ShortcutManager::class.java) ?: return
        val known = buildSet {
            File(filesDir, "Mods").listFiles()?.forEach { dir ->
                if (!dir.isDirectory) return@forEach
                val id = File(dir, ".vera20k-mod-id")
                if (id.isFile) {
                    id.readText().trim().takeIf { it.isNotEmpty() }?.let { add("modid:$it") }
                }
            }
        }
        val stale = runCatching {
            manager
                .getShortcuts(ShortcutManager.FLAG_MATCH_PINNED)
                .map { it.id }
                .filter { it.startsWith("modid:") && it !in known }
        }.getOrElse { return }
        if (stale.isEmpty()) return
        runCatching { manager.disableShortcuts(stale, "mod removed") }
            .onSuccess { android.util.Log.i("Vera20k", "disabled stale shortcuts $stale") }
    }

    /**
     * Drops `folder`'s home-screen shortcut. Pinned shortcuts are the
     * launcher's, so the app asks for their removal (`removeLongLivedShortcuts`,
     * API 30) and disables them where the launcher keeps them.
     */
    fun forgetModShortcut(folder: String, id: String): Boolean {
        val manager = getSystemService(ShortcutManager::class.java) ?: return false
        val wanted = buildSet {
            if (id.isNotEmpty()) add("modid:$id")
            add("mod:$folder")
        }
        // Only ids the launcher still lists: removeLongLivedShortcuts and
        // disableShortcuts throw on an id it does not know.
        val existing = try {
            manager
                .getShortcuts(
                    ShortcutManager.FLAG_MATCH_PINNED or ShortcutManager.FLAG_MATCH_DYNAMIC,
                )
                .map { it.id }
                .filter { it in wanted }
        } catch (error: Throwable) {
            android.util.Log.w("Vera20k", "could not list shortcuts: $error")
            emptyList()
        }
        if (existing.isEmpty()) return true
        var asked = false
        if (Build.VERSION.SDK_INT >= 30) {
            asked = runCatching { manager.removeLongLivedShortcuts(existing) }.isSuccess || asked
        }
        asked = runCatching { manager.disableShortcuts(existing, "mod removed") }.isSuccess || asked
        if (!asked) {
            android.util.Log.w("Vera20k", "could not drop shortcuts $existing")
        }
        return asked
    }

    /** Adds a home-screen shortcut that starts this activity on `folder`. */
    fun pinMod(folder: String, id: String): Boolean {
        val manager = getSystemService(ShortcutManager::class.java) ?: return false
        if (!manager.isRequestPinShortcutSupported) return false
        // The id, not the folder name, is what survives a rename.
        val key = if (id.isEmpty()) "mod:$folder" else "modid:$id"
        val launch = Intent(this, VeraActivity::class.java).apply {
            action = Intent.ACTION_MAIN
            addCategory(Intent.CATEGORY_LAUNCHER)
            putExtra(EXTRA_ENTRY, key)
        }
        val builder = ShortcutInfo.Builder(this, key)
            .setShortLabel(folder.take(10))
            .setLongLabel(folder)
            .setIcon(Icon.createWithResource(this, R.mipmap.ic_launcher_vera))
            .setIntent(launch)
        // A long-lived pinned shortcut is the only kind the app may ask the
        // launcher to remove (`removeLongLivedShortcuts`, API 30).
        if (Build.VERSION.SDK_INT >= 30) {
            builder.setLongLived(true)
        }
        val shortcut = builder.build()
        return try {
            manager.requestPinShortcut(shortcut, null)
            true
        } catch (error: Throwable) {
            android.util.Log.w("Vera20k", "could not pin $folder: $error")
            false
        }
    }

    /**
     * The entry a launcher shortcut asked for (`mod:<folder>`), read once.
     *
     * A shortcut starts this activity with [EXTRA_ENTRY]; the engine turns the
     * value into a launch choice (`entry::run_with_loop_and_entry`) and keeps the
     * player's `config.toml` untouched. The extra is removed so a later launch
     * from the same task does not repeat it.
     */
    fun takeLaunchEntry(): String {
        val entry = intent?.getStringExtra(EXTRA_ENTRY).orEmpty()
        intent?.removeExtra(EXTRA_ENTRY)
        return entry
    }

    /**
     * The run directory a launcher asked this launch to play in, read once
     * ([RunDir], `docs/en/android.md` "Launching a match from a launcher").
     *
     * Empty when this is an ordinary launch. Otherwise `dir:<absolute path>`
     * for an [RunDir.ACTION_SPAWN] intent whose [RunDir.EXTRA_RUN_DIR] passed
     * [RunDir.validate], or [RunDir.REJECTED] when it did not: the engine must
     * not fall back to the menu for a launcher that asked for a match. Only an
     * explicit intent to this activity counts, and the extra is removed so a
     * later launch from the same task does not repeat it.
     */
    fun takeRunDir(): String {
        val current = intent ?: return ""
        if (current.action != RunDir.ACTION_SPAWN) return ""
        val raw = current.getStringExtra(RunDir.EXTRA_RUN_DIR)
        current.removeExtra(RunDir.EXTRA_RUN_DIR)
        val explicit = current.component != null
        val dir = if (explicit) RunDir.validate(raw, filesDir) else null
        if (dir == null) {
            android.util.Log.w("Vera20k", "refused the SPAWN launch: explicit=$explicit dir=$raw")
            // `android_main` handles `RunDir.REJECTED` immediately via `finishWithExitCode`,
            // which sets `RESULT_OK` + `EXTRA_EXIT_CODE=2` and removes a stale task from recents.
            return RunDir.REJECTED
        }
        return "dir:${dir.path}"
    }

    /**
     * Ends a launcher-started match: the result is [RESULT_OK] with
     * [RunDir.EXTRA_EXIT_CODE], then the activity finishes (and removes its own
     * task from recents when it is the task root). Called from the game thread
     * just before the process ends; it waits for the UI thread to post the
     * result, because the process is gone right after this returns.
     */
    fun finishWithExitCode(code: Int) {
        val posted = CountDownLatch(1)
        runOnUiThread {
            try {
                setResult(RESULT_OK, Intent().putExtra(RunDir.EXTRA_EXIT_CODE, code))
                // The task goes with the match: a plain finish() leaves its card in the recents, and tapping it
                // makes Android start the engine again from the old SPAWN intent, whose run folder is gone.
                if (isTaskRoot) finishAndRemoveTask() else finish()
            } finally {
                posted.countDown()
            }
        }
        posted.await(2, TimeUnit.SECONDS)
    }

    /**
     * Opens the system folder picker. Called from Rust on the UI thread
     * (`ui::asset_import::choose`); the result arrives in
     * [onActivityResult].
     */
    fun startFolderPicker() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            // Keep the grant across the copy: the engine reads the tree for as
            // long as the import runs, and the copy may outlive this task.
            addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
            )
        }
        startActivityForResult(intent, REQUEST_PICK_FOLDER)
    }

    /**
     * Opens the system file manager for a ZIP of the installation. Called from
     * Rust (`ui::asset_import::choose`); a file reaches every provider, cloud
     * storage too, where a folder tree cannot be picked. The result arrives in
     * [onActivityResult] like a folder's.
     */
    fun startZipPicker(): Boolean = try {
        startActivityForResult(zipPicker(), REQUEST_PICK_ZIP)
        true
    } catch (error: Throwable) {
        android.util.Log.w("Vera20k", "no picker for a game ZIP: $error")
        false
    }

    private var wolCredentials: WolCredentials? = null

    private fun ensureWolCredentials(): WolCredentials? {
        if (isFinishing || isDestroyed) return null
        return wolCredentials ?: WolCredentials(this) { requestId, name, password, error ->
            nativeWolCredential(requestId, name, password, error)
        }.also { wolCredentials = it }
    }

    /** Ask the system credential provider for a saved WOL password. */
    fun requestWolCredential(requestId: Long) {
        runOnUiThread { ensureWolCredentials()?.request(requestId) }
    }

    /** Cancel any in-flight WOL saved-password request. */
    fun cancelWolCredential() {
        runOnUiThread { wolCredentials?.cancelRequest() }
    }

    /** Offer a successful WOL sign-in to the system credential provider. */
    fun saveWolCredential(name: String, password: String) {
        runOnUiThread { ensureWolCredentials()?.save(name, password) }
    }

    private external fun nativeWolCredential(requestId: Long, name: String?, password: String?, error: String?)

    private val stylusInput = StylusInput(
        this,
        pointer = { event, pencil -> forwardPointer(event, pencil) },
        assist = { nativePencilAssist(it) },
        hold = { x, y, eventTime -> nativePencilHold(x, y, eventTime) },
    )

    /**
     * Hardware pointing devices bypass winit's Android backend, which reads
     * every MotionEvent as a touch and drops hover, wheel and button actions.
     * They go to Rust, which turns them back into cursor and mouse events.
     */
    private fun forwardPointer(event: MotionEvent, pencil: Boolean) {
        nativeMouseEvent(
            event.deviceId,
            event.actionMasked,
            event.actionButton,
            event.buttonState,
            event.x,
            event.y,
            event.getAxisValue(MotionEvent.AXIS_VSCROLL),
            event.getAxisValue(MotionEvent.AXIS_HSCROLL),
            event.getAxisValue(MotionEvent.AXIS_SCROLL),
            event.eventTime,
            event.getToolType(0),
            event.getAxisValue(MotionEvent.AXIS_PRESSURE),
            event.getAxisValue(MotionEvent.AXIS_TILT),
            event.getAxisValue(MotionEvent.AXIS_ORIENTATION),
            pencil,
        )
    }

    override fun onResume() {
        super.onResume()
        touchHudForeground = true
        touchHud?.setForeground(true)
        externalHud?.setForeground(true)
        stylusInput.register()
        gestureHandler.post(gesturePoll)
    }

    /**
     * Whether a match keeps the system's edge gestures off the game surface:
     * the whole window is the match, so a palm or a pen stroke along an edge
     * must not leave it. A menu clears the exclusion, so the system back gesture
     * still works there. The system clamps each edge to 200 dp;
     * [dispatchKeyEvent] covers the rest.
     */
    private fun setBackGestureExcluded(excluded: Boolean) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
        val view = window?.decorView ?: return
        val width = view.width
        val height = view.height
        if (width <= 0 || height <= 0) return
        gestureExcluded = excluded
        view.systemGestureExclusionRects =
            if (excluded) listOf(Rect(0, 0, width, height)) else emptyList()
    }

    private val gestureHandler = Handler(Looper.getMainLooper())
    private var gestureExcluded = false

    /** Follows the match: only a match keeps the edges excluded. */
    private val gesturePoll = object : Runnable {
        override fun run() {
            setBackGestureExcluded(nativeInMatch())
            gestureHandler.postDelayed(this, 500)
        }
    }

    /**
     * BACK as a key goes to the game, one press on release: some ROMs turn
     * predictive back off and deliver the gesture as this key, and
     * GameActivity's surface would consume it before the dispatcher in
     * [onCreate] ran. In a match, BACK that a mouse, pen or touchpad produced is
     * that device's own button, not navigation: the pointer bridge already
     * handled it, and Android also raises one for a mouse's right click, which
     * must not open the pause menu. A menu keeps such a key, so a mouse's back
     * button or right click still leaves the page.
     */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_BACK) {
            if (event.isFromHardwarePointer() && nativeInMatch()) return true
            if (event.action == KeyEvent.ACTION_UP) nativeBackPressed()
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    private fun KeyEvent.isFromHardwarePointer(): Boolean {
        val pointerMask = InputDevice.SOURCE_MOUSE or
            InputDevice.SOURCE_STYLUS or
            InputDevice.SOURCE_TOUCHPAD
        if (source and pointerMask != 0) return true
        val device = InputDevice.getDevice(deviceId) ?: return false
        return device.sources and pointerMask != 0
    }

    override fun onPause() {
        touchHudForeground = false
        touchHud?.setForeground(false)
        externalHud?.setForeground(false)
        stylusInput.pause()
        gestureHandler.removeCallbacks(gesturePoll)
        super.onPause()
    }

    override fun dispatchTouchEvent(event: MotionEvent?): Boolean {
        if (event != null && stylusInput.isHardwarePointer(event)) {
            if (touchHud?.ownsHardwarePress(event) == true || externalHud?.ownsHardwarePress(event) == true) return super.dispatchTouchEvent(event)
            stylusInput.forward(event)
            return true
        }
        return super.dispatchTouchEvent(event)
    }

    private var touchHudForeground = false
    private var touchHud: TouchHud? = null

    /** The embedding app's HUD (`GameHud`), when its manifest names a factory; then the built-in one is not installed. */
    private var externalHud: GameHud? = null

    /** The embedding app's HUD factory, from the `org.vera20k.HUD_FACTORY` meta-data of this activity; null when none. */
    private fun externalHudFactory(): GameHudFactory? {
        val name = try {
            packageManager.getActivityInfo(ComponentName(this, VeraActivity::class.java), PackageManager.GET_META_DATA)
                .metaData?.getString(HUD_FACTORY_KEY)
        } catch (_: Exception) {
            null
        } ?: return null
        return try {
            Class.forName(name).getDeclaredConstructor().newInstance() as GameHudFactory
        } catch (e: Exception) {
            android.util.Log.e("Vera20k", "HUD factory $name cannot be created; the built-in HUD is used", e)
            null
        }
    }

    /** Called by the game thread after it registers the HUD's JNI methods. */
    fun installTouchHud() = runOnUiThread {
        if (isDestroyed || touchHud != null || externalHud != null) return@runOnUiThread
        val factory = externalHudFactory()
        val external = factory?.let {
            try {
                it.create(this, object : GameHudBridge {
                    override fun state() = nativeHudState()
                    override fun command(json: String) = nativeHudCommand(json)
                    override fun picture(id: String) = nativeHudPicture(id)
                })
            } catch (e: Exception) {
                android.util.Log.e("Vera20k", "The app's HUD cannot be created; the built-in HUD is used", e)
                null
            }
        }
        if (external != null) {
            attachHud(external.view)
            externalHud = external
            nativeHudReady()
            external.setForeground(touchHudForeground)
            return@runOnUiThread
        }
        val hud = TouchHud(this, ::nativeHudState, ::nativeHudCommand, ::nativeHudPicture)
        attachHud(hud)
        touchHud = hud
        nativeHudReady()
        hud.setForeground(touchHudForeground)
    }

    private fun attachHud(view: android.view.View) {
        val content = findViewById<android.view.ViewGroup>(android.R.id.content)
        // Give the whole touch stream to its initial target. A second finger
        // over a HUD button must still reach the battlefield during a pinch.
        content.isMotionEventSplittingEnabled = false
        window.addContentView(view, android.widget.FrameLayout.LayoutParams(-1, -1))
    }

    private external fun nativeHudReady()
    private external fun nativeHudState(): String?
    private external fun nativeHudCommand(json: String)
    private external fun nativeHudPicture(id: String): IntArray?

    override fun dispatchGenericMotionEvent(event: MotionEvent?): Boolean {
        if (event != null && stylusInput.isHardwarePointer(event)) {
            stylusInput.forward(event)
            return true
        }
        return super.dispatchGenericMotionEvent(event)
    }

    private external fun nativePencilAssist(eventTime: Long)

    private external fun nativePencilHold(x: Float, y: Float, eventTime: Long)

    /**
     * BACK: the game always takes it, so the press is queued for the next frame
     * and the activity never finishes the task on its own.
     */
    private external fun nativeBackPressed(): Boolean

    /** Whether a match is up, for the edge-gesture exclusion. */
    private external fun nativeInMatch(): Boolean

    private external fun nativeMouseEvent(
        deviceId: Int,
        action: Int,
        actionButton: Int,
        buttons: Int,
        x: Float,
        y: Float,
        vscroll: Float,
        hscroll: Float,
        scroll: Float,
        eventTime: Long,
        tool: Int,
        pressure: Float,
        tilt: Float,
        orientation: Float,
        pencil: Boolean,
    )

    /**
     * Immersive full screen: the system's status,
     * navigation and task bars would otherwise sit over the game's bottom
     * edge (the command bar in a match, Exit Game at the main menu). A swipe
     * from the edge shows them for a moment. Re-applied on every focus gain,
     * because a dialog or the app switcher brings them back.
     */
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus) return
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
            window.insetsController?.let {
                it.hide(android.view.WindowInsets.Type.systemBars())
                it.systemBarsBehavior =
                    android.view.WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = (
                android.view.View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
                    android.view.View.SYSTEM_UI_FLAG_FULLSCREEN or
                    android.view.View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                    android.view.View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                    android.view.View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                    android.view.View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                )
        }
    }

    /**
     * Ends the process with the task.
     *
     * winit builds one event loop per process, so this activity cannot serve a
     * second task: a relaunch inside a surviving process calls `android_main`
     * again and exits on the spot, which the player sees as a splash flash and
     * a crash. A task can also lose its activity without the player swiping it —
     * applying the new launcher icon disables the alias that hosted it — so the
     * process follows its activity and the next tap is a cold start.
     *
     * Every configuration change is listed in `configChanges`, so reaching here
     * means the activity is really going away.
     */
    override fun onDestroy() {
        wolCredentials?.cancelRequest()
        zipDialog?.cancel()
        zipDialog = null
        super.onDestroy()
        if (isFinishing) {
            Process.killProcess(Process.myPid())
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        when (requestCode) {
            REQUEST_PICK_FOLDER, REQUEST_PICK_ZIP -> {
                // A tree or a ZIP document; startImport tells them apart.
                val picked = if (resultCode == Activity.RESULT_OK) data?.data else null
                // An empty string, not null: the native side reads it as
                // "cancelled" without needing a second callback shape.
                nativeOnFolderPicked(picked?.toString() ?: "")
            }
            REQUEST_EXPORT_MOD -> {
                val tree = if (resultCode == Activity.RESULT_OK) data?.data else null
                val folder = pendingExport
                pendingExport = ""
                if (tree != null && folder.isNotEmpty()) exportModTree(tree, folder)
            }
            REQUEST_MOD_ZIP -> {
                val uri = if (resultCode == Activity.RESULT_OK) data?.data else null
                if (uri != null) pickModZipInto(uri)
            }
            REQUEST_MOD_FOLDER -> {
                val tree = if (resultCode == Activity.RESULT_OK) data?.data else null
                if (tree != null) pickModFolderInto(tree)
            }
        }
    }

    private fun toast(text: String) {
        android.widget.Toast.makeText(this, text, android.widget.Toast.LENGTH_SHORT).show()
    }

    /**
     * A fresh folder under `tmp/` for one pick. The part inside keeps the
     * picked file's or folder's own name, which Add Mod lists and names the
     * mod after.
     */
    private fun pickFolder(): File =
        File(File(filesDir, "tmp"), "$PICKED_PREFIX${System.nanoTime()}").apply { mkdirs() }

    /** `name` when it is one plain file name, else `fallback`. */
    private fun plainName(name: String?, fallback: String): String =
        name?.takeIf { it.isNotBlank() && it != "." && it != ".." && '/' !in it } ?: fallback

    private fun pickModZipInto(uri: Uri) {
        Thread {
            val ok = try {
                val display = contentResolver.query(
                    uri,
                    arrayOf(android.provider.OpenableColumns.DISPLAY_NAME),
                    null,
                    null,
                    null,
                )?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
                val target = File(pickFolder(), plainName(display, "Mod.zip"))
                contentResolver.openInputStream(uri)?.use { input ->
                    target.outputStream().use { input.copyTo(it) }
                } ?: error("no stream")
                pickedModPart = target.absolutePath
                true
            } catch (error: Throwable) {
                android.util.Log.w("Vera20k", "mod zip pick failed: $error")
                false
            }
            if (!ok) runOnUiThread { toast(pickFailed) }
        }.start()
    }

    private fun pickModFolderInto(tree: Uri) {
        Thread {
            val ok = try {
                val id = DocumentsContract.getTreeDocumentId(tree)
                val name = plainName(id.substringAfterLast('/').substringAfterLast(':'), "Mod")
                val target = File(pickFolder(), name)
                copyTreeTo(tree, target)
                pickedModPart = target.absolutePath
                true
            } catch (error: Throwable) {
                android.util.Log.w("Vera20k", "mod folder pick failed: $error")
                false
            }
            if (!ok) runOnUiThread { toast(pickFailed) }
        }.start()
    }

    private fun copyTreeTo(tree: Uri, dest: File) {
        dest.mkdirs()
        val rootId = DocumentsContract.getTreeDocumentId(tree)
        copyTreeChildren(tree, rootId, dest)
    }

    private fun copyTreeChildren(tree: Uri, documentId: String, dir: File) {
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, documentId)
        contentResolver.query(
            children,
            arrayOf(
                DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                DocumentsContract.Document.COLUMN_MIME_TYPE,
            ),
            null,
            null,
            null,
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                val id = cursor.getString(0)
                // A document provider names its files; one that is not a
                // plain name must not reach outside the copy.
                val name = cursor.getString(1)
                    ?.takeIf { it.isNotBlank() && it != "." && it != ".." && '/' !in it }
                    ?: continue
                val mime = cursor.getString(2)
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                    val sub = File(dir, name)
                    sub.mkdirs()
                    copyTreeChildren(tree, id, sub)
                } else {
                    val source = DocumentsContract.buildDocumentUriUsingTree(tree, id)
                    contentResolver.openInputStream(source)?.use { input ->
                        File(dir, name).outputStream().use { input.copyTo(it) }
                    }
                }
            }
        }
    }

    /** Copies `filesDir/Mods/<folder>` into the picked tree, off the UI thread. */
    private fun exportModTree(tree: Uri, folder: String) {
        Thread {
            val ok = try {
                val source = File(File(filesDir, "Mods"), folder)
                require(source.isDirectory) { "no such mod: $folder" }
                val parentId = DocumentsContract.getTreeDocumentId(tree)
                val parent = DocumentsContract.buildDocumentUriUsingTree(tree, parentId)
                val created = DocumentsContract.createDocument(
                    contentResolver,
                    parent,
                    DocumentsContract.Document.MIME_TYPE_DIR,
                    folder,
                ) ?: error("the picker made no folder")
                copyDirTo(source, tree, DocumentsContract.getDocumentId(created))
                true
            } catch (error: Throwable) {
                android.util.Log.w("Vera20k", "mod export failed: $error")
                false
            }
            runOnUiThread { toast(if (ok) exportDone else exportFailed) }
        }.start()
    }

    private fun writeAndShareMod(
        folder: String, done: String, failed: String, cancelled: AtomicBoolean, dialog: ProgressDialog,
    ) {
        var outputDir: File? = null
        val archive = try {
            require(folder.isNotEmpty() && folder != "." && folder != ".." && File(folder).name == folder)
            val source = File(File(filesDir, "Mods"), folder)
            require(source.isDirectory) { "no such mod: $folder" }
            val root = Files.createDirectories(File(cacheDir, "zip-exports").toPath())
            // An earlier recipient can still hold its read grant. Each share gets its own URI.
            val dir = Files.createTempDirectory(root, "mod-").toFile()
            outputDir = dir
            File(dir, "$folder.zip").also { target ->
                writeModZip(source, target, cancelled) { progress ->
                    runOnUiThread { if (dialog.isShowing) dialog.progress = progress }
                }
            }
        } catch (_: CancellationException) {
            null
        } catch (error: Exception) {
            android.util.Log.w("Vera20k", "mod ZIP export failed", error)
            null
        }
        runOnUiThread {
            if (zipDialog === dialog) zipDialog = null
            val abandoned = cancelled.get() || !dialog.isShowing || isFinishing || isDestroyed
            dialog.dismiss()
            val shared = !abandoned && archive != null && shareZip(archive, folder)
            if (!shared) outputDir?.deleteRecursively()
            if (!abandoned) toast(if (shared) done else failed)
        }
    }

    /** Streams files and empty directories without following links outside the selected mod. */
    private fun writeModZip(source: File, target: File, cancelled: AtomicBoolean, report: (Int) -> Unit) {
        fun checkCancelled() {
            if (cancelled.get()) throw CancellationException()
        }
        fun entries() = source.walkTopDown().onFail { _, error -> throw error }.onEach { file ->
            checkCancelled()
            if (Files.isSymbolicLink(file.toPath())) throw IOException("symbolic link in mod: ${file.name}")
        }

        val total = entries().filter { it.isFile }.sumOf { it.length() }.coerceAtLeast(1)
        var copied = 0L
        var lastReported = -1
        val buffer = ByteArray(64 * 1024)
        ZipOutputStream(BufferedOutputStream(target.outputStream())).use { zip ->
            zip.setLevel(1)
            for (entry in entries()) {
                if (entry == source) continue
                val name = entry.relativeTo(source).invariantSeparatorsPath
                val directory = entry.isDirectory
                zip.putNextEntry(ZipEntry(if (directory) "$name/" else name))
                if (!directory) entry.inputStream().use { input ->
                    while (true) {
                        checkCancelled()
                        val read = input.read(buffer)
                        if (read < 0) break
                        zip.write(buffer, 0, read)
                        copied += read
                        val progress = (1000.0 * copied / total).toInt().coerceIn(0, 1000)
                        if (progress != lastReported) {
                            lastReported = progress
                            report(progress)
                        }
                    }
                }
                zip.closeEntry()
            }
            checkCancelled()
        }
    }

    /** Keep the completed file in Android's cache while the receiving app reads its URI. */
    private fun shareZip(file: File, folder: String): Boolean = try {
        val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", file)
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "application/zip"
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_TITLE, "$folder.zip")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        startActivity(Intent.createChooser(send, folder))
        true
    } catch (error: Exception) {
        android.util.Log.w("Vera20k", "cannot share ZIP for $folder", error)
        false
    }

    private fun copyDirTo(source: File, tree: Uri, parentId: String) {
        val parent = DocumentsContract.buildDocumentUriUsingTree(tree, parentId)
        for (child in source.listFiles().orEmpty()) {
            if (child.isDirectory) {
                val made = DocumentsContract.createDocument(
                    contentResolver,
                    parent,
                    DocumentsContract.Document.MIME_TYPE_DIR,
                    child.name,
                ) ?: continue
                copyDirTo(child, tree, DocumentsContract.getDocumentId(made))
            } else {
                val made = DocumentsContract.createDocument(
                    contentResolver,
                    parent,
                    "application/octet-stream",
                    child.name,
                ) ?: continue
                contentResolver.openOutputStream(made)?.use { output ->
                    child.inputStream().use { it.copyTo(output) }
                }
            }
        }
    }

    /** Implemented in `android/lib_main/src/lib.rs`; the import flow's entry. */
    private external fun nativeOnFolderPicked(picked: String)

    /** Implemented in `android/lib_main/src/lib.rs`; reports the copy's outcome. */
    private external fun nativeImportFinished(result: String)

    /** Implemented in `android/lib_main/src/lib.rs`; bytes copied so far. */
    private external fun nativeImportProgress(copiedBytes: Long)

    /** Uses the engine's config editor, retaining the player's other settings. */
    private external fun nativeConfigForImport(directory: String): String

    fun cancelImport(): Boolean = AssetImportJob.cancelActive()

    /**
     * Shows the icon the Options page's VERA Icon box selected.
     *
     * A launcher icon is a resource compiled into the package, so the only way
     * to change it at run time is to enable one `activity-alias` and disable the
     * other. The app switcher takes the same bitmap from the task description.
     * Called from Rust at start-up and whenever the box is toggled
     * (`vera20k::util::app_icon`).
     */
    fun applyAppIcon(veraIcon: Boolean) {
        // Rust calls this from the engine's own thread; enabling, disabling and
        // finishing an activity all belong to Android's main thread.
        runOnUiThread { applyAppIconOnUi(veraIcon) }
    }

    private fun applyAppIconOnUi(veraIcon: Boolean) {
        val wanted = if (veraIcon) LAUNCHER_VERA else LAUNCHER_RETAIL
        val other = if (veraIcon) LAUNCHER_RETAIL else LAUNCHER_VERA
        val wantedName = ComponentName(this, wanted)
        val otherName = ComponentName(this, other)
        // Embedded in a launcher APK the aliases are not declared (they belong
        // to the stand-alone engine's manifest): there is no icon to switch.
        if (!iconSwitchAvailable(isDeclared(wantedName), isDeclared(otherName))) return
        val enabled = PackageManager.COMPONENT_ENABLED_STATE_ENABLED
        val disabled = PackageManager.COMPONENT_ENABLED_STATE_DISABLED
        // Already in effect: touching the components would still tear down the
        // task, because disabling the alias that launched it removes the task.
        // A fresh install has set neither alias, and the manifest's choice
        // counts until the player picks the other icon.
        if (isListed(wantedName) && !isListed(otherName)) {
            updateTaskDescription(veraIcon)
            return
        }
        packageManager.setComponentEnabledSetting(wantedName, enabled, PackageManager.DONT_KILL_APP)
        packageManager.setComponentEnabledSetting(otherName, disabled, PackageManager.DONT_KILL_APP)
        // Disabling the alias that launched this task already removed it, and a
        // surviving process cannot serve another one (winit builds a single
        // event loop per process). Close deliberately instead of leaving a
        // headless process, and the next tap on the new icon is a cold start.
        //
        // Restarting the app for the player would need a background activity
        // start, which Android refuses once this process is no longer in front;
        // the alarm-and-relaunch approach only worked while the app still held
        // the foreground.
        finishAndRemoveTask()
        Process.killProcess(Process.myPid())
    }

    /** Whether this package's manifest declares [alias]. */
    private fun isDeclared(alias: ComponentName): Boolean = try {
        @Suppress("DEPRECATION") // the ComponentInfoFlags overload needs API 33
        packageManager.getActivityInfo(alias, PackageManager.MATCH_DISABLED_COMPONENTS)
        true
    } catch (_: PackageManager.NameNotFoundException) {
        false
    }

    /** Whether the launcher lists [alias] now. */
    private fun isListed(alias: ComponentName): Boolean {
        @Suppress("DEPRECATION") // the ComponentInfoFlags overload needs API 33
        val declared = packageManager
            .getActivityInfo(alias, PackageManager.MATCH_DISABLED_COMPONENTS)
            .enabled
        return launcherEntryShown(packageManager.getComponentEnabledSetting(alias), declared)
    }

    /** The app switcher's picture and label for the chosen icon. */
    private fun updateTaskDescription(veraIcon: Boolean) {
        // The adaptive icon is an XML drawable, which decodes to no bitmap, so
        // the picture is its foreground PNG: the red star, or the VERA emblem
        // without its radar background.
        val icon = BitmapFactory.decodeResource(
            resources,
            if (veraIcon) {
                R.mipmap.ic_launcher_vera_foreground
            } else {
                R.mipmap.ic_launcher_retail_foreground
            },
        ) ?: return
        setTaskDescription(
            TaskDescription(applicationInfo.loadLabel(packageManager).toString(), icon),
        )
    }

    private var copiedBytes = 0L
    private var reportedBytes = 0L

    private var lanNetworkCallback: ConnectivityManager.NetworkCallback? = null

    /** The Wi-Fi network the process is bound to, to spot a real change. */
    private var boundLanNetwork: Network? = null

    /**
     * Last three hex digits of the Android ID, upper-case; empty when the device
     * gives none.
     *
     * The LAN default handle is the same on every install and a visit drops
     * advertisements that carry the local name, so two fresh installs never see
     * each other. Android has no text input to change the name with yet, so the
     * engine appends this to the stock default (`vera20k::util::device_identity`).
     * The ID is stable across reinstalls and changes only on a factory reset.
     * Three digits keep the whole name inside the lobby's 134 px name box.
     */
    fun defaultHandleSuffix(): String {
        val id = Settings.Secure.getString(contentResolver, Settings.Secure.ANDROID_ID) ?: return ""
        val hex = id.filter { it.isLetterOrDigit() }.takeLast(3).uppercase()
        return if (hex.length == 3) hex else ""
    }

    /**
     * Runs the LAN visit on the Wi-Fi network.
     *
     * Android sends a datagram by the process's default network. With Wi-Fi and
     * cellular both up — and especially when the Wi-Fi network has no internet —
     * a limited broadcast otherwise leaves by the mobile interface and the lobby
     * finds nothing. Called from Rust when the LAN lobby opens
     * (`vera20k::util::lan_network`).
     */
    fun bindLanNetwork() {
        val manager = getSystemService(ConnectivityManager::class.java) ?: return
        bindWifiNetwork(manager)
        if (lanNetworkCallback != null) {
            return
        }
        // A Wi-Fi network may appear or go away while the lobby waits.
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = rebindLanNetwork()
            override fun onLost(network: Network) = rebindLanNetwork()
        }
        val request = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .build()
        try {
            manager.registerNetworkCallback(request, callback)
            lanNetworkCallback = callback
        } catch (error: SecurityException) {
            // Without ACCESS_NETWORK_STATE the visit still runs on the default
            // network; discovery is what suffers, not the app.
            lanNetworkCallback = null
        }
    }

    /** Leaves the LAN lobby: stop watching and let the system route again. */
    fun releaseLanNetwork() {
        val manager = getSystemService(ConnectivityManager::class.java) ?: return
        lanNetworkCallback?.let { manager.unregisterNetworkCallback(it) }
        lanNetworkCallback = null
        manager.bindProcessToNetwork(null)
    }

    private fun rebindLanNetwork() {
        val manager = getSystemService(ConnectivityManager::class.java) ?: return
        val wifi = wifiNetwork(manager)
        if (wifi != null) {
            bindWifiNetwork(manager)
        }
        // Registering reports the network that is already there; only a network
        // that really changed makes the visit forget what it learned.
        val unchanged = wifi != null && wifi == boundLanNetwork
        boundLanNetwork = wifi
        if (!unchanged) {
            nativeOnLanNetworkChanged()
        }
    }

    private fun bindWifiNetwork(manager: ConnectivityManager) {
        val wifi = wifiNetwork(manager) ?: return
        try {
            manager.bindProcessToNetwork(wifi)
            boundLanNetwork = wifi
        } catch (error: SecurityException) {
            // Same fallback as above: keep running on the default network.
        }
    }

    /** The Wi-Fi network to run the visit on, internet or not. */
    private fun wifiNetwork(manager: ConnectivityManager): Network? {
        val wifi = NetworkCapabilities.TRANSPORT_WIFI
        val active = manager.activeNetwork
        if (manager.getNetworkCapabilities(active)?.hasTransport(wifi) == true) {
            return active
        }
        return manager.allNetworks.firstOrNull { network ->
            manager.getNetworkCapabilities(network)?.hasTransport(wifi) == true
        }
    }

    private external fun nativeOnLanNetworkChanged()
    /**
     * Copies the chosen tree, or unpacks the chosen ZIP, into the app's own
     * folder and points config.toml at the copy.
     *
     * The copy lives here rather than in Rust because a Storage Access Framework
     * document is only readable through [android.content.ContentResolver]: its
     * `content://` URIs have no filesystem path for the engine to open. The copy
     * is one-way — the retail installation is never modified — and the engine
     * afterwards reads real files, which is what its memory-mapped asset loading
     * needs.
     *
     * Runs off the UI thread; progress arrives through [nativeImportProgress]
     * and the outcome through [nativeImportFinished] as "ok:<path>" or
     * "failed:<reason>".
     */
    fun startImport(picked: String) {
        val job = AssetImportJob.begin() ?: return
        val worker = Thread {
            val result = try {
                // An import the process died in left its staging folder, which
                // would count against the free space this one needs.
                job.removeAbandoned(filesDir)
                val free = filesDir.usableSpace
                if (free < REQUIRED_BYTES) {
                    throw IOException(
                        "not enough free space: " + (free shr 20) + " MB free, " +
                            (REQUIRED_BYTES shr 20) + " MB needed",
                    )
                }
                copiedBytes = 0
                reportedBytes = 0
                val source = Uri.parse(picked)
                val config = AssetImportJob.Config { game -> nativeConfigForImport(game.absolutePath) }
                val target = if (DocumentsContract.isTreeUri(source)) {
                    // Refuse a folder that is not a retail installation before
                    // copying: an empty folder would otherwise be accepted, the
                    // config would point at it, and the next launch would report
                    // missing game files with no hint about which step went wrong.
                    val missing = missingRetailArchives(source)
                    if (missing.isNotEmpty()) {
                        throw IOException("that folder has no " + missing.joinToString(" or "))
                    }
                    job.run(filesDir, { staging -> copyTree(source, staging, job); staging }, config)
                } else {
                    // The ZIP picker's document: its archives are checked once
                    // every entry is out, before anything is published.
                    job.run(filesDir, { staging -> unzipInto(source, staging, job) }, config)
                }
                "ok:${target.absolutePath}"
            } catch (_: AssetImportJob.Cancelled) {
                "cancelled"
            } catch (error: Throwable) {
                "failed:" + (error.message ?: error.toString())
            }
            try {
                nativeImportFinished(result)
            } finally {
                job.close()
            }
        }
        try {
            worker.start()
        } catch (error: Throwable) {
            job.close()
            throw error
        }
    }

    /** Recursively copies one SAF directory into [dir]. */
    private fun copyTree(treeUri: Uri, dir: File, job: AssetImportJob) {
        val rootId = DocumentsContract.getTreeDocumentId(treeUri)
        copyChildren(treeUri, rootId, dir, job)
    }

    /** Streams the picked ZIP into [dir]; returns its game folder. */
    private fun unzipInto(zip: Uri, dir: File, job: AssetImportJob): File {
        // A cloud provider may fetch the whole file before its first byte
        // arrives; the signal lets Cancel stop that wait too.
        val signal = CancellationSignal()
        job.whenCancelled { signal.cancel() }
        val file = try {
            contentResolver.openAssetFileDescriptor(zip, "r", signal)
        } catch (error: Exception) {
            // However the provider ends a cancelled fetch, the player stopped it.
            job.checkCancelled()
            throw error
        } ?: throw IOException("cannot read the ZIP")
        return file.createInputStream().use { input ->
            job.unzip(input, dir) { bytes -> noteCopied(bytes) }
        }
    }

    /**
     * Counts copied bytes and reports them in 16 MB steps: the native side
     * only draws text, and a callback per file or read would flood it.
     */
    private fun noteCopied(bytes: Long) {
        copiedBytes += bytes
        if (copiedBytes - reportedBytes >= PROGRESS_STEP_BYTES) {
            reportedBytes = copiedBytes
            nativeImportProgress(copiedBytes)
        }
    }

    /**
     * Which of the retail archives the chosen folder is missing, if any.
     *
     * The engine opens these two directly, so a folder without them cannot be a
     * Yuri's Revenge installation; catching that here keeps the config from
     * pointing at something the next launch will reject.
     */
    private fun missingRetailArchives(treeUri: Uri): List<String> {
        val rootId = DocumentsContract.getTreeDocumentId(treeUri)
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, rootId)
        val names = mutableListOf<String>()
        contentResolver.query(
            children,
            arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
            null,
            null,
            null,
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                cursor.getString(0)?.let(names::add)
            }
        }
        return AssetImportJob.missingArchives(names)
    }

    private fun copyChildren(treeUri: Uri, documentId: String, dir: File, job: AssetImportJob) {
        job.checkCancelled()
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, documentId)
        val columns = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        contentResolver.query(children, columns, null, null, null)?.use { cursor ->
            while (cursor.moveToNext()) {
                job.checkCancelled()
                val id = cursor.getString(0)
                val name = cursor.getString(1) ?: continue
                val mime = cursor.getString(2)
                val out = AssetImportJob.child(dir, name)
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                    if (!out.mkdir()) throw IOException("cannot create $name")
                    copyChildren(treeUri, id, out, job)
                } else {
                    val source = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
                    contentResolver.openInputStream(source)?.use { input ->
                        out.outputStream().use { output ->
                            val buffer = ByteArray(1 shl 16)
                            while (true) {
                                job.checkCancelled()
                                val count = input.read(buffer)
                                if (count < 0) break
                                output.write(buffer, 0, count)
                            }
                        }
                    } ?: throw IOException("cannot read $name")
                    noteCopied(out.length())
                }
            }
        } ?: throw IOException("cannot list $documentId")
    }
}

/** The icon can be switched only when both launcher aliases are declared. */
internal fun iconSwitchAvailable(wantedDeclared: Boolean, otherDeclared: Boolean): Boolean =
    wantedDeclared && otherDeclared

/**
 * Whether a launcher entry is listed, from its `PackageManager` [setting]: the
 * app's own choice once it made one, else the manifest's `android:enabled`.
 */
internal fun launcherEntryShown(setting: Int, declared: Boolean): Boolean = when (setting) {
    PackageManager.COMPONENT_ENABLED_STATE_ENABLED -> true
    PackageManager.COMPONENT_ENABLED_STATE_DEFAULT -> declared
    else -> false
}

/** The manifest registers an app-specific FileProvider for mod ZIP share grants. */
class ModZipFileProvider : FileProvider()
