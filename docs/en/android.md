# Android build

**Status: initial Android support, device-verified.** A debug APK plays the intro
movie, reaches the shell, imports a retail installation, and takes text from the
platform's keyboard everywhere the game has an edit; the LAN lobby and the LAN room
send chat from a key of their own, and the in-match chat opens with a long press.
HD map previews are drawn in a helper process of their own, hosted by a
service, so the map list fills with pictures the way the desktop's does and the
game keeps running while one renders. All of it was exercised on an Android 16
arm64 tablet (OnePlus Pad 2 Pro) and a OnePlus 13. The open items at the bottom
still separate this from a release.

## Layout

The Android port spans two repositories. This one, the engine, holds the Rust
side: the two native libraries in `android/lib_main/` and `android/lib_mappic/`,
and the platform-neutral queues they feed (`src/util/android_*`), which live in
the shared crate so desktop builds compile them with no hooks installed. The
[Android shell](https://github.com/YuriPlanet/vera20k-shell) holds the Gradle project in its `android/`: the Kotlin
runtime the native code calls (`android/vera-activity/`), the stand-alone APK
(`android/app/`), the resources and branding, and the APK's build and release.
In the table and below, paths under `android/vera-activity/`, `android/app/` and
`android/tools/` are in the shell repository.

The two halves meet in a contract of names: the native library exports JNI
methods bound to `org.vera20k.VeraActivity`, `MapPictureService` and
`VeraHeadless`, and calls named Kotlin methods back. A change to that bridge
lands here first, then in the shell, and in every other app that embeds its own
copy of the Kotlin runtime (the VERA20K launcher's Android app does).

| Path | What it is |
|---|---|
| `android/lib_main/` | The `vera20k-android` cdylib (`libvera20k_android.so`): `android_main`, the working-directory fix, and the hand-off to `vera20k::entry::run_with_loop`. It installs the hooks the engine reaches through statics — the text-input bridge (`util::android_ime`), the display insets, the launcher icon, the device identity, the Wi-Fi binding and the map-picture start — and the body is `#![cfg(target_os = "android")]`, so desktop builds compile it empty. `build.rs` links `-Wl,--wrap=pthread_create`, which raises the game's threads to an 8 MiB stack. |
| `android/lib_mappic/` | The `vera20k-mappic` cdylib (`libvera20k_mappic.so`): `MapPictureService.nativeRun`, which calls `app::run_map_picture_helper` to draw the request the menus wrote. It links the client with `ui-fonts` off, so it does not embed the fallback fonts, and it declares the `android_main`/`__wrap_pthread_create` symbols the client's Android glue still references. |
| `android/vera-activity/` | The library module (`com.android.library`, namespace `org.vera20k`): `VeraActivity`, the touch HUD, the helpers, the resources and the packaged map, the activity manifest entry with `android:process="${veraGameProcess}"`, and the `jniLibs/` the Rust libraries land in. The JVM tests live in its `src/test`. |
| `android/app/` | The stand-alone engine APK: a thin application module (`applicationId` `org.vera20k`) over `:vera-activity` that holds the launcher-icon activity aliases, the version, signing and ABI list, and sets `veraGameProcess` to its own process, so the APK stays single-process. |
| `android/vera-activity/src/main/java/org/vera20k/VeraActivity.kt` | Starts the system folder picker, or the file picker for a ZIP, and reads the pick through Android's `ContentResolver` ([Importing the game files](#importing-the-game-files)); installs the hardware-pointer, stylus, Credential Manager and virtual-Autofill JNI methods. It also owns BACK: an `OnBackPressedCallback` for the predictive-back gesture, and `dispatchKeyEvent` for a `KEYCODE_BACK` key, which a device with 侧滑跟手动画 (predictive back) off delivers instead of the gesture. |
| `android/vera-activity/src/main/java/org/vera20k/StylusInput.kt` | Classifies mouse/touchpad/stylus events, forwards pressure/tilt/orientation, tracks the 400 ms pen hold and registers the ColorOS double-click broadcast. |
| `android/vera-activity/src/main/java/org/vera20k/WolCredentials.kt` | WOL sign-in's system Credential Manager client: saved-password picker and create-password save. |
| `android/vera-activity/src/main/java/org/vera20k/AutofillOverlayView.kt` | Transparent `View` over the GameActivity surface exposing the WOL account fields as virtual `ViewStructure` nodes with screen bounds, hints and focus for Google Password Manager. |
| `android/vera-activity/src/main/java/org/vera20k/AssetImportJob.kt` | Owns import admission, cancellation, safe destination paths, unpacking a ZIP, atomic publication of the completed copy and removing what a killed import left. Its filesystem tests run on the JVM. |
| `android/vera-activity/src/main/jniLibs/` | Where `cargo ndk -o` writes both libraries, `libvera20k_android.so` and `libvera20k_mappic.so`. Generated, git-ignored. |
| `src/app/input/android_back.rs` | BACK's press queue and the in-match flag. A press is stored, never dropped, and wakes the event loop through its proxy, so an idle shell page answers on its next frame; the flag only decides whether the activity leaves the system's edge gestures alone. |
| `src/app/handler.rs` (BACK router) | `App::android_back`: the boxes first (the VERA dialogs, the network room's Game Options, Start Game's verify), then the shell's own message box, the in-match Escape edge, then the screen's page (`App::android_back_page`). Each mapping runs the same owner its on-screen control runs, so BACK and the button cannot drift apart. |
| `src/entry.rs` | Start-up shared with the desktop binary: logging, panic hook, banner, event loop, exit status. `main.rs` is now just the CLI switches plus a call into it. |
| `src/util/display_insets.rs` | The screen's top-left cutout and rounded-corner inset. The activity measures both from the window insets in screen pixels; `frame_offset` converts them to render-frame units, and the message lane plus the performance panels move in by them. |
| `src/util/android_credentials.rs` | Platform-neutral queue between `WolCredentials.kt` and the WOL shell; desktop builds install no hooks. |
| `src/util/android_autofill.rs` | Publishes the WOL form's `EditableSnapshot` to the virtual-Autofill overlay and receives filled text back. |
| `src/util/android_editable.rs` | The shared edit snapshot: id, screen rect, text, caret, composition, focus, hint and input type; Autofill consumes it now and the IME anchor can reuse it. |

The library name must stay in sync: the crate is `vera20k-android`, so the
artifact is `libvera20k_android.so`. GameActivity carries no
`android.app.lib_name` metadata, so `VeraActivity`'s companion loads that library
itself, and `MapPictureService` loads `libvera20k_mappic.so` the same way.

## Official release APKs

The Android ARM64 APK for 64-bit ARM phones and tablets is released from the
[Android shell's releases](https://github.com/YuriPlanet/vera20k-shell/releases), not with this repository's desktop
installers. Open it to install VERA20K, then choose **Import Game Files** and
select your retail game folder. To update an official installation, open the
newer APK on the same device. Android checks the signing certificate and keeps
the app's files and settings.

The shell's `android-release.yml` packages the tag of a published engine
release on `main` (a stable `vX.Y.Z` or a dev build's tag) at its exact commit,
with the shipping native libraries and Gradle's release build; the maintainer
approves signing in that repository's `android-signing` environment on `main`.
Dev builds and stable releases use the same signing key and package ID
(`org.vera20k`). Each tag is packaged on its own: a dev build's APK is a
pre-release there, and a stable tag's is a draft until it has been tested as
below and published.

Before promoting a candidate, use an ARM64 device to check a fresh install,
a game-file import and a match. Then install the candidate over an older
official build containing imported files and a saved game. For v0.4.8, use
two successively built, release-signed dev APKs. With the older one installed,
run `adb install -r <candidate.apk>`, check the version in App info, and
launch VERA20K. Confirm the game finds the imported files and loads the save.
Use a spare device if your existing debug installation contains data you
want to keep.

## Building

This repository builds the two native libraries; the [Android shell](https://github.com/YuriPlanet/vera20k-shell)
packages them into an APK. Its `android/README.md` has the whole recipe, and its
**Android ARM64 APK** workflow builds a test APK against any engine branch, tag
or commit. Its `android/scripts/build-native.sh` runs the two commands below in
the engine checkout named by `VERA_ENGINE_DIR`.

Prerequisites: `ndk;28.2.13676358`, `cargo-ndk`, and the `aarch64-linux-android`
Rust target. Run from this repository's root, with `ANDROID_NDK_HOME` pointing
at that NDK and `<jniLibs>` the folder the libraries should land in (the shell's
`android/vera-activity/src/main/jniLibs`):

```bash
# 1. The game's library for one ABI. Shipping strips symbols (an unstripped
#    Rust .so is commonly 100 MB+) and leaves the dev overlays out.
#    --platform 26 is required, not cosmetic: cpal's AAudio backend links
#    -laaudio, which only exists in the NDK sysroot from API 26, and
#    cargo-ndk otherwise links at its default level (21) and fails with
#    "ld.lld: error: unable to find library -laaudio".
CARGO_PROFILE_SHIPPING_STRIP=symbols cargo ndk -t arm64-v8a --platform 26 -o <jniLibs> \
  build --locked --profile shipping -p vera20k-android --no-default-features

# 2. The map-picture helper library, in a Cargo run of its own: in one with
#    the game's library it would get that library's 27 MB of fallback fonts.
cargo ndk -t arm64-v8a --platform 26 -o <jniLibs> \
  build --locked --profile shipping -p vera20k-mappic
```

For faster local iteration, use `--profile fast` (and keep the default
features). A `cargo check` that prints `Finished` in under a second means Cargo
did not see the edit — touch the file and check again before trusting a device
build. `x86_64` is only for the emulator; install `x86_64-linux-android` with
`rustup` and add `-t x86_64` when you need it.

### Build caches across checkouts

One checkout's Rust cache is large (a debug profile alone can pass 100 GB) and a
second worktree gets its own: `tools/cargo_run` keeps every checkout's cache
under the primary checkout's `target/owned-worktrees/<checkout-hash>`, so the
directory is shared but the artifacts are not. What is shared already:
`CARGO_HOME` (registry, git checkouts, crates) and `GRADLE_USER_HOME`.

To share compiled crates between worktrees, put `sccache` in front of `rustc`:

```powershell
cargo install sccache --locked        # once
$env:RUSTC_WRAPPER      = 'sccache'
$env:CARGO_INCREMENTAL  = '0'         # incremental output is never cached
$env:SCCACHE_DIR        = 'D:\Programming\cargo-cache\sccache'  # all worktrees
$env:SCCACHE_CACHE_SIZE = '20G'
sccache --show-stats                  # hits, misses, cache location
```

`sccache` caches library and dependency compilations, including the
`aarch64-linux-android` and `wasm32` targets, so a second worktree's first build
reuses them. It never caches the final binary or cdylib (the server logs
`CannotCache(crate-type, bin)` — a dependency-free crate therefore shows no hits
at all) and it does not cache linking.

Reclaiming space: delete `target/owned-worktrees/<hash>` for a retired checkout,
`target/aarch64-linux-android` (the `cargo ndk` default target, regenerated on
the next native build) and `target/debug`; the `fast` profile used for device
builds stays small.

## Importing the game files

Without an installation, the startup card offers **Import Game Files**
(`ui::asset_import`). Its dialog takes the Yuri's Revenge folder the player
copied from a PC in one of two ways:

- **Choose Folder** opens `ACTION_OPEN_DOCUMENT_TREE`
  (`VeraActivity.startFolderPicker`). A tree without `ra2md.mix` and `ra2.mix`
  at its top is refused before anything is copied.
- **Choose ZIP** opens `ACTION_OPEN_DOCUMENT` for one ZIP of that folder
  (`startZipPicker`). A file can come from any provider, Google Drive too,
  where no folder tree can be picked, so the player does not unpack the ZIP
  with a file manager first. `AssetImportJob.unzip` streams its entries into
  the import's folder. An absolute entry or one with a `..` step refuses the
  whole ZIP, and a name without the ZIP's UTF-8 flag is read as Latin-1, so a
  folder named in a Windows code page cannot stop the import. The game is the
  one folder nearest the ZIP's top that holds the archives: its root, or
  usually the zipped folder itself. The config names that folder, and anything
  beside it (macOS's `__MACOSX`) stays unused in the copy. Two such folders at
  the same depth refuse the ZIP. A stream reaches the ZIP's own list of
  entries only at its end, so the archives are checked once every entry is
  out, still before anything is published. A damaged or cut-off ZIP is
  refused with what the reader found. So is an uncompressed entry whose size
  follows its data, which some streaming zippers write and Java's
  `ZipInputStream` cannot read; the player zips the folder again.
  A cloud provider such as Google Drive may fetch the whole ZIP before its
  first byte arrives: the card shows 0 MB until then, and Cancel passes a
  `CancellationSignal` to the provider so it can stop the fetch.

Both routes need the same free space and copy into a new
`files/ra2-staging-*` folder while the old installation stays selected
(`AssetImportJob.run`). The card counts the copied megabytes, reported in
16 MB steps; Cancel waits until the partial copy is removed. Only a complete
copy is renamed to `files/ra2-import-*` and then named in `VERA.INI`.
On success the card asks the player to restart. **Quit** exits
the app so the next launch reads the new installation. A failed copy
keeps the picker available for another attempt.
A process killed mid-import never removes its staging folder, so each import
first deletes any `ra2-staging-*` folder (`removeAbandoned`), before it
checks the free space; an installation never has that name. A folder a kill
left under an older version is named like an installation and stays, as do
earlier installations. The picked folder or ZIP is never changed. The
activity tells the two answers apart by their URI
(`DocumentsContract.isTreeUri`), so both come back through the same
`nativeOnFolderPicked` call.

## HD map previews

Until a sharper picture of the selected map arrives, the preview box shows the
map's own thumbnail, or black where the picture will go for a map without one,
as on the desktop. On Android the hidden `--map-picture` run cannot be started
the desktop way: `current_exe()` is `/system/bin/app_process64`, and a bare
app_process aborts with `Error changing dalvik-cache ownership`. The run
therefore lives in a process of its own.

1. The menus write `files/tmp/mappic-request`: the arguments a desktop run
   gets, one to a line, so the map, its SHA-256, the PNG path, the game's mod
   and RA2 Mode (`map_picture::start_helper`, `MapPictureRequest::run_args`).
   They start a helper only once the last one's process has ended, which
   frees the lock it holds on `files/tmp/mappic.lock`
   (`map_picture::helper_ended`): a start that reached a process still ending
   would run there and be lost with it.
2. `util::mappic::start` reaches `VeraActivity.startMapPicture`, which starts
   `MapPictureService` in the `:mappic` process. A service, not an activity:
   starting an activity pauses the game's own and winit drops its surface and
   audio, so a picture froze the menus for the seconds it took.
3. The service loads `libvera20k_mappic.so`; its JNI entry takes the service's
   files directory, adopts it as the data folder, logs to
   `files/logs/map-picture.log`, and calls `app::run_map_picture_helper` on an
   8 MiB thread. That takes the request's edition and mod as a desktop run
   takes its arguments, ends itself after the same time limit
   (`map_picture::watch_lifetime`), and runs the same session — real
   renderer, the map's own preview place, start markers — into an offscreen GPU
   frame (`GpuContext::new_offscreen`, `PlatformWindow::headless`) instead of a
   window, and the process is killed when it finishes so the next picture starts
   from a clean map.
4. The menus poll for the PNG (`app::map_picture::pictures::poll_helper`), and
   the picture replaces the thumbnail or the black when it lands. The helper
   deletes the request once it holds its lock (`map_picture::take_request_file`),
   so one that ends without a picture is noticed on the next poll
   (`map_picture::helper_done_with_request`), and one that hangs is timed out
   like a desktop run; either way the map is remembered as failed. A helper
   still drawing when a match starts or HD Map Previews is unticked finishes in
   its own process: the menus stop waiting for it, and the next helper starts
   once it has ended. While the request is in flight the preview box says
   `VERA:MapPictureRendering` ("Rendering the HD map picture..."), in the
   shell's yellow on a half-transparent plate.

The helper is a second copy of the client, so it leaves out the Noto/Unifont
fallback fonts (27.3 MB) with the `ui-fonts` feature; its start markers' digits
come from retail GAME.FNT. Only Android builds read the feature: every other
build has the fonts whatever its features, and the game's library turns it on
(`android/lib_main/Cargo.toml`). It does not enter the network build check. The
helper keeps the Wasm engine: the run loads a map's and a mod's Wasm modules
as a match does, and cannot load such a map without them.

Measured on arm64 with `--profile fast`, with the helper then also leaving out
the Wasm engine (12.2 MB): `libvera20k_android.so` 118.11 MB,
`libvera20k_mappic.so` 77.00 MB, APK 149.32 MB. On the Pad 2 Pro the map list
filled `MapPreviews` with pictures (`Wrote the 1152x352 picture of
XTerritor.MAP in 6.3s`), the helper exited with `The map-picture helper
finished`, and no `.vera20k:mappic` crash was recorded; the game kept its audio,
its input and its own mod UI while the picture rendered. Each picture pays for a
fresh process and a full rules load, about 3–6 s per map, so the menus keep one
request in flight at a time. The desktop keeps its own path: it starts a child
process and shows no waiting line.

## The Mods page on Android

The app owns its storage, so no file manager can open `files/Mods`. The page
keeps its list and Use This Mod, Check Files and New Mod; the right column's
other rows are Android's own:

| Row | Action |
|---|---|
| Add Mod | Choose ZIPs and Choose Folder open the system file manager (`VeraActivity.pickModZip`, `pickModFolder`). The activity copies the pick into `files/tmp/mod-import-*/`, keeping its name, and Add Mod's usual preview and install take it from there (`app::shell_mod_import`). The copies are deleted once the import ends or Add Mod closes, and at the next start. |
| Export Mod | Asks for a ZIP or a folder copy. A ZIP is packed into its own cache folder so an earlier share stays readable. Cancel or Back stops packing. The result opens in the system share panel (`VeraActivity.exportModZip`, FileProvider); a folder copy goes to `ACTION_OPEN_DOCUMENT_TREE` (`exportMod`). |
| Rename Mod | Asks for a new name; renames the folder, keeps a shown `mod.ini` `Name=` and the next start's choice in step. |
| Delete Mod | Asks first, then removes the folder and its home-screen shortcuts. |
| Add Desktop Entry | Pins a home-screen shortcut for the selected mod (`VeraActivity.pinMod`). |

New Mod and Rename Mod ask for the name in a dialog of the page's own
(`ui::mods_shell::NAME_EDIT`), which the soft keyboard types into
(`app::input::ime`). The activity's toasts say how an export or a failed
copy went, in the player's language; the engine reaches the activity through
`util::mod_actions`, whose hooks only the Android crate installs.

## Launching a mod from a shortcut

A launcher shortcut starts the game on one mod without changing the player's
own choice. Its intent carries the `org.vera20k.ENTRY` extra, which the
activity hands over once (`VeraActivity.takeLaunchEntry`): `mod:<folder>`
gives the choice `--mod <folder>` gives a desktop launch
(`app::mods::launch_entry_switch`), so that folder loads for this launch only
and `VERA.INI` keeps the player's `[Paths] Mod`.

Add Desktop Entry pins `modid:<id>` instead. The id is the hex string in the
folder's `.vera20k-mod-id`, written when a mod is made, imported or pinned;
the Android crate turns it into the folder that holds it now, so a renamed mod
keeps its shortcut. The launcher owns the shortcut's label, which stays the
name it was pinned with. At start the activity disables pinned shortcuts
whose id no folder holds.

```powershell
adb shell am start -n org.vera20k/org.vera20k.VeraActivity `
  --es org.vera20k.ENTRY "mod:Winter War"
```

An empty extra, an unknown prefix or a missing folder picks nothing, which is
what a launch from the plain icon does.

## Launcher icon

The desktop picks its window icon at run time (`src/app/window_icon.rs`): the
retail red star read out of the player's `GAME.EXE`, or VERA's artwork when the
Options page's VERA Icon box is ticked. A launcher icon has to be a resource
compiled into the package, so Android carries both instead:

- `res/mipmap-*/ic_launcher_vera*.png`: the VERA emblem from the macOS title
  bar's logo (`src/app/title_bar_logo@2x.png`, its left 40 x 44 pixels) on a
  quiet radar. It is the default, because `[VERA] VeraIcon` is on by default on
  Android only, and it is also the app's icon in Settings and on a pinned mod
  shortcut.
- `res/mipmap-*/ic_launcher_retail*.png` from `.github/release/icon.png`, the red
  star the release packages already ship, which unticking the VERA Icon box
  selects.

The generated `ic_launcher_vera*.png` files and `res/drawable-nodpi/splash_hero.jpg`
are standalone VERA20K branding assets (All Rights Reserved, not licensed under the
GPLv3; see [`LEGAL.md`](../../LEGAL.md#vera20k-branding)).

The red star is game art, not ours: Command & Conquer, Red Alert and Yuri's
Revenge are trademarks of Electronic Arts Inc., and the program icon is Red
Alert 2's red star, owned by Electronic Arts. VERA20k is not affiliated with or
endorsed by Electronic Arts. `.github/release/README.txt.in` and the Windows
version resource say the same for the release packages.

Each density also has a `*_foreground.png` on the adaptive icon's 108 dp
canvas, and `res/mipmap-anydpi-v26/ic_launcher_<name>.xml` pairs it with a
background, so every launcher mask crops the icon correctly. The red star sits
whole inside the middle 72 dp on its median colour, which
`res/values/ic_launcher_backgrounds.xml` holds. VERA's icon has two drawn
layers: the emblem over a dark halo, and the radar
(`ic_launcher_vera_background.png`), which covers the whole 108 dp so a
launcher's motion effects find radar at the edges too.

The foregrounds are the Android 12+ splash icons: each entry's theme
(`Theme.Vera20k.RetailSplash` / `Theme.Vera20k.VeraSplash`, declared per alias)
names its own, so the launch window matches the icon the player tapped, and
VERA's shows the emblem without its radar. `Theme.Vera20k`, the theme a pinned
mod shortcut opens with, names VERA's. Before Android 12 the launch window is
the shared `splash_background` artwork, which both entries use.

Regenerate after either source image or the script's radar drawing changes:

```powershell
python android/tools/make_launcher_icons.py
```

The Options page's VERA Icon box (`[VERA] VeraIcon`) selects between them at run
time. A launcher icon is a compiled resource, so the manifest declares two
`activity-alias` entries — `org.vera20k.LauncherVera` (enabled) and
`org.vera20k.LauncherRetail` — and `VeraActivity.applyAppIcon` enables one and
disables the other through `PackageManager` with `DONT_KILL_APP`. Rust calls it
at start-up and on every toggle through `vera20k::util::app_icon`, which the
Android crate hooks in `android_main`. An alias the app has never set counts as
the manifest declares it, so a fresh install starts on VERA's icon without a
switch.

Two behaviours to expect. First, changing the box **closes the game**: disabling the
alias that launched the task removes that task, and one process cannot serve a
second one (winit builds a single event loop per process), so the activity ends
deliberately rather than leaving a headless process behind. Reopen the game from
its new icon. Relaunching it automatically was tried and abandoned: it needs a
background activity start, which Android refuses once the process is no longer in
front. Second, the home screen picks the new icon up when the launcher next
reloads its list, and a shortcut pinned before the switch keeps the old
component's icon (the launcher owns pinned shortcuts, not the app). The app
switcher's entry updates at once from the task description.

## LAN play on Android

LAN play between devices needs all of the following, and a missing one looks
exactly like a discovery bug:

- both peers on one subnet and one access point, with the access point's client
  isolation off;
- both on the same band when the router gives 2.4 and 5 GHz different subnets;
- a desktop peer's firewall allowing UDP 1234 inbound.

The LAN lobby binds the app to Wi-Fi while it is open
(`ConnectivityManager.bindProcessToNetwork`, `util::lan_network`), so its
broadcasts leave by Wi-Fi even when cellular is up or the Wi-Fi has no
internet. A Wi-Fi change while the lobby list shows reopens the lobby's sockets
on the new network; a change during a room or a match waits for the lobby.

Two more conditions come from the game:

- **One build, one feature set** ([build check](Networking.md#build-check)). The
  APK is built with `--no-default-features`, so a desktop peer must be too. The
  host's game shows in the list, but the host refuses the join: the guest sees
  Request denied and "VERA20k build or enabled gameplay features differ."
- **Player names are the LAN identity**, and a clash looks like "the other
  player does not exist". A player discards advertisements whose name matches
  its own, so two peers left at the default `[New Player]` never see each
  other's games. The stock name repeats on every install, so the activity
  appends the last three hex digits of the Android ID: a fresh install enters
  the lobby as `[New Player]-1A2` (`util::device_identity`), and the player can
  rename it in the lobby. The ID survives reinstall and an app-data clear and
  changes only on a factory reset. Every other platform keeps the stock name.

A guest also needs the host's map in its own map library.

## Deliberate choices

- **`GameActivity`, not `NativeActivity`.** NativeActivity was the smaller first
  milestone, but it has no IME, so text entry (player name, chat, passwords) was
  unusable. GameActivity carries the text input the engine's chat edits need;
  `VeraActivity` extends it and loads `libvera20k_android.so` itself, since
  GameActivity has no `android.app.lib_name` metadata. Its build-time glue must
  match the `androidx.games:games-activity` AAR version (2.0.2 here).
- **Vulkan only.** The manifest requires `android.hardware.vulkan.level 0`;
  GLES-only devices cannot install. Whether to port the existing `webgl`
  fallback to a runtime capability check is P4's call.
- **`configChanges` covers everything winit handles** so rotation and
  split-screen arrive as a resize, not an activity rebuild. A second activity in
  the same process cannot work — winit builds one event loop per process — so
  `android_main` ends the process rather than leaving the new activity on its
  splash.
- **A service, not an activity, for map pictures.** The hidden run needs a live
  GPU and the engine's asset pipeline, so it cannot be a bare executable. An
  activity would pause the game while it ran; a service does not, and the run
  renders offscreen (`PlatformWindow::headless`, `GpuContext::new_offscreen`)
  instead of needing a window. The process loads its own library, the client
  without the shell features it never uses, and the menus talk to it through a
  file rather than an Intent extra.
- **System pickers.** The importer reads only the tree or ZIP the player picks
  and writes only to app-private storage. It needs no all-files permission.
- **Import before switching installations.** Each copy goes into a new
  app-private directory. Only a successful copy updates the game path through
  the Rust configuration owner, preserving other settings and the previous
  installation. Cancelling waits for the worker to stop and clean up before
  another attempt can start. The cleanup a killed process misses happens at
  the next import, not at start-up: a sweep at start-up would have to hold
  the import's admission, and an import begun meanwhile would not start.

Run the import regression tests in the Android shell with
`./android/gradlew -p android :vera-activity:testDebugUnitTest`
(`android\\gradlew.bat -p android :vera-activity:testDebugUnitTest` on Windows).

## Launching a match from a launcher

A launcher that lives in the same APK (an application embedding the
`:vera-activity` module, see below) starts one match like this. The launcher
prepares a run directory the way the desktop launcher's `vera_spawn` does: an
app-private folder holding `spawn.ini`, the scenario or map file it names, and
optionally a `VERA.INI` (`[Paths] GameDir = ...`, optional mod) naming the
game folder. Then it starts:

```
Intent(action = "org.vera20k.action.SPAWN")
  component = org.vera20k/org.vera20k.VeraActivity   // explicit; package = the applicationId
  extra "org.vera20k.RUN_DIR" : String               // absolute path of the run directory
  flags = FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_CLEAR_TOP
```

- **Same launch as the desktop.** `VeraActivity.takeRunDir` hands the directory
  to `android_main` once, like `org.vera20k.ENTRY`. Rust makes it the working
  directory and parses `-SPAWN` with `parse_launch_args`, the desktop's own
  parser, so `spawn.ini`, `VERA.INI` and the scenario are read from it and
  `spawn_result.json` and the crash report (`except.txt`) are written into it
  ([External launches](spawn.md)). A run with its own `VERA.INI` uses that
  profile. Otherwise the app keeps its normal settings.
- **Game folder.** `GameConfig` reads `VERA.INI` from the working directory
  first, then from the app's own data directory, so a run directory with a
  `VERA.INI` plays the folder it names (the file must carry `GameDir`, as on
  the desktop) and one without plays the folder the app imported.
- **Accepted directories.** The activity honours the extra only for an
  explicit intent whose action is `org.vera20k.action.SPAWN` and whose
  `RUN_DIR` (`RunDir.validate`) is an absolute path to an existing directory
  strictly inside the app's private `filesDir`, after resolving `..` and
  symbolic links. Anything else is refused: the engine ends the process with
  status 2 and the result below, and does not fall back to the menu. The
  activity keeps its manifest `android:exported` value; nothing new is exported.
- **Result.** When the match ends for any reason (finished, failed, backed out)
  the activity finishes with `RESULT_OK` and the Int extra
  `org.vera20k.EXIT_CODE` (the engine's exit status, 0 for a clean end, 2 for a
  refused or unstartable launch), and the process ends. `spawn_result.json`
  carries the details. A crash ends the process without a result; look for
  `except.txt` in the run directory.
- **Process model.** The activity declares
  `android:process="${veraGameProcess}"`. The stand-alone engine APK (`:app`)
  sets the placeholder to its own process, `org.vera20k`, and stays a single
  process. A launcher embedding the library sets it to `:game`, so the match
  runs in a process of its own and the launcher's UI process survives it. The
  process still runs one game and then ends (winit cannot build a second event
  loop), so every launch is a cold start of `:game`.
- **Without the extra** nothing changes: the menu, import and mods work as before.

An embedding app keeps its own copy of the `vera-activity` module (the
[Android shell](https://github.com/YuriPlanet/vera20k-shell) has the reference copy; the VERA20K launcher keeps
another) and must keep it in step with the JNI bridge of the engine commit it
builds against. Its Gradle settings include the module
(`include(":vera-activity")` and its `projectDir`) and set
`gradle.extra["veraEngineDir"]` to the engine checkout as a `File`, from which
the module packages `data/Maps` and `data/Terrain`. The app adds
`implementation(project(":vera-activity"))`, sets
`manifestPlaceholders["veraGameProcess"] = ":game"`, and puts the Rust
libraries in the module's `jniLibs/` with the cargo-ndk commands above.

## Headless commands from a launcher

A launcher cannot run `vera20k --probe` on Android, so a process of the same
APK (the launcher shell, which never starts `VeraActivity`) asks through JNI:

```kotlin
object org.vera20k.VeraHeadless {
    @JvmStatic fun run(args: Array<String>, workDir: String): String
}
```

- **`args`** are the desktop command line without the program name:
  `["--probe", "--ra2-dir", d, "--map", m]`, `["--probe", "--version"]`,
  `["--version"]`, `["--generate-map", "--code", c, "--output", f]`
  ([External launches](spawn.md)). Anything else throws
  `IllegalArgumentException`.
- **`workDir`** is an absolute directory, the desktop command's working
  directory: the engine reads `VERA.INI` there. The
  first `workDir` of a process also becomes its settings folder for good, so
  pass the same directory (the app's files directory) on every call.
- **Result.** The single JSON line the desktop command prints on stdout. A
  failing command throws `RuntimeException` whose message is the text the
  desktop command prints on stderr (the cause chain joined on one line).
- **Same code as the desktop.** The Rust side
  (`Java_org_vera20k_VeraHeadless_nativeRun`, behind `run`) calls
  `app::frontend::launch::headless_command`, which the desktop `--version`,
  `--probe` and `--generate-map` switches also use. It needs no `android_main`,
  window or event loop, and never exits the process; a panic becomes an exception.
- **Threading.** Blocking and possibly slow (it opens the game's archives): call
  it off the UI thread. Calls are serialized because they set the process's
  working directory.

## Memory at match start

With the miniHD pack (WebP pictures, about 27 700 frames in a large match) the game
process peaked at 3.28 GB resident for a few seconds while the picture atlas was
built, then settled near 990 MB. The low-memory killer counts the peak, so a 4 GB
phone killed the process at match start.

Where the peak came from (`prepare_sprite_atlas`, `SpriteAtlas::append_pictures`):

- Every picture file of the match was decoded at once (`PictureSources::prefetch`)
  and kept, each frame as its whole canvas at game pixels (5 bytes a pixel), while
  every frame's cropped sprite was drawn from it side by side.
- The sprites were then packed into pages that could be as large as the GPU's
  `max_texture_dimension_2d` (16384 on most phones: 1 GiB of colour, 256 MiB of
  indices and 512 MiB of house layer for one page), and **all** pages were composed
  before the first was uploaded, so the sprites and the pages coexisted.
- `PicturePage::mip_chain` copied the page's level 0 twice before it built the
  chain, and `create_texture_with_data` makes wgpu stage another copy of every
  level. Staging buffers are freed only after a submission that carried them has
  finished, and nothing submitted between pages, so every page's staging copy
  stayed alive until the first frame.
- Bionic's allocator (scudo) keeps freed pages resident, so each stage's freed
  memory stayed in the process count while the next stage allocated on top.

What changed (the lazy page composition and the leaner mip chain apply to every
native build, with byte-identical results; the rest is Android only):

| change | estimated saving |
|---|---|
| Desktop: pages are composed one at a time and their sprites freed with them (`pack_picture_pages` returns an iterator) | about one copy of all picture texels (the composed pages held next to the sprites) |
| `mip_chain` reads each level from the chain it builds instead of copying level 0 twice | two page-sized transient copies per page |
| Android: picture frames go onto the browser build's picture budget (`render/sprite_atlas_budget.rs`, 512 MiB of 2048-texel pages) instead of packed pages; the pages drawn longest ago are emptied and their frames read again from their files when drawn; the uploads' staging copies are retired every 32 MiB (`retire_page_upload`) | the picture pages no longer grow with every type and house colour a match shows |
| Android: picture files decode and draw in groups of at most 192 MiB of decoded frames, each group's decoded pictures released before the next (`PICTURE_DECODE_CHUNK_BYTES`) | the decoded canvases of all but one group |
| Android: `mallopt(M_PURGE)` after the draw stage, after each page and at the end | resident size follows what is live |

The estimates are from reading the code, not measurements. The target is a peak
under 1.6 GB. The log line `Memory after the sprite atlas build: peak (VmHWM) ..
MiB, resident (VmRSS) .. MiB` in `files/logs/ra2.log` reports the process peak and
resident size at the end of the build; compare it with the same match before the
change. A smaller page makes more draw batches when many pages are in view: check
the frame time of a busy match, and that the 255 sprite atlas pages (one byte of
page index, shared with the SHP pages) are not exhausted.

## What is still open

1. **Release validation.** The earlier device results below used a debug APK.
   Test each signed release candidate on a device as described under
   [Official release APKs](#official-release-apks).
2. **Live import progress.** The dialog shows the copy's step and the folder it
   landed in, and the copy refuses a folder without `ra2md.mix`/`ra2.mix` before
   touching anything (a ZIP once it is unpacked, before publishing), but the
   byte counter is wired and unexercised: the copy reports every 16 MB and the
   card renders `Copying: N MB` only if a frame draws between two reports, which
   a fast local copy can skip entirely.
3. **ZIP import on a device.** Choose ZIP's entry paths, archive check and game
   folder have JVM tests, but the route has not run on a device yet, from local
   storage or from Google Drive. Whether Drive stops a fetch when Cancel
   signals it is untested.
4. **Portrait, not landscape.** The manifest asks for `sensorLandscape`, but
   Android 16 ignores manifest orientation on large screens: the surface came up
   2400x3392 in portrait (log below). Rotation and a portrait-capable layout are
   P4/P6 work, not a manifest fix.
5. **No on-device error surface.** `system_dialog` has no Android branch, so a
   fatal start-up error here is only visible in `files/logs/ra2.log`. A
   `Toast`/`AlertDialog` via JNI is still open.
6. **One process, one game.** Exiting from the menu ends the process on purpose:
   winit cannot build a second event loop, so a cached process would serve the
   launcher's next tap nothing but a splash. A launcher in the same APK
   therefore runs each match in its own `:game` process and starts it cold
   ([Launching a match from a launcher](#launching-a-match-from-a-launcher));
   running several games in one process would still have to rework the entry
   around that constraint. The `:mappic` helper is a separate process on
   purpose and exits after one picture.

## Contributor-reported results before review fixes

These are the original contributor's results, retained as historical context.
They have not been independently reproduced for the current code.

- `cargo check -p vera20k -p vera20k-core -p vera20k-android` (host): passes.
- `cargo ndk -t arm64-v8a --platform 26 ... build` links `libvera20k_android.so`:
  ELF64 AArch64, `android_main` exported, all LOAD segments 0x4000-aligned, so
  NDK r28 already satisfies Android 15's 16 KB pages.
- `gradlew :app:assembleDebug` produces an installable APK:
  `org.vera20k`, versionCode 207, versionName 0.2.7 (read from `Cargo.toml`),
  minSdk 26, targetSdk 36, native-code `arm64-v8a`. `zipalign -c -P 16` reports
  the packaged `.so` at 16384-byte alignment and `apksigner verify` passes.
- **On hardware** (OnePlus/OPPO OPD2413, Android 16, API 36, Adreno 830):
  `adb install` + launch reaches `Initialization complete` with
  `Vulkan` adapter `Adreno (TM) 830`, surface `3392x2400 Rgba8UnormSrgb`,
  AAudio at 512 frames/44100 Hz, and the log at
  `/data/user/0/org.vera20k/files/logs/ra2.log` — so the data-directory,
  settings, logging, Vulkan and audio paths all work on Android.
- **The intro movie plays and touch skips it.** Tapping during the movie logs
  `Touch skipped the movie` and lands on the shell (`Loaded ra2ts_l.bik for main
  menu`, music `Drok`), which paints.
- **The window carries `KEEP_SCREEN_ON`** for the process lifetime, so the movie
  holds the display without synthetic input.
- **Leaving and returning works both ways**: screen-off then wake, and HOME then
  re-entry, both log `Application resumed — surface rebuilt` and draw the menu
  again; exiting from the menu then tapping the icon is a cold start.
- **A successful import was exercised.** With no installation the card offers
  Import Game Files; Choose Folder opens the system picker, the chosen tree is
  copied into `files/ra2`, `files/VERA.INI` is written, the card names that
  copy (`Game files: /data/user/0/org.vera20k/files/ra2`), and the next launch
  plays. A folder without `ra2md.mix`/`ra2.mix` was refused before copying. Failed
  and cancelled copies need device testing with the updated import flow.
- Build the native side with `--profile fast` (or `shipping`) for anything you
  run on the device: the `dev` profile is slow enough that the intro movie
  starves the main thread and Android kills the app for an ANR.
- Toolchain used: cmdline-tools 23.0, platforms/android-36, build-tools 36.1.0,
  NDK 28.2.13676358, AGP 8.11.1, Gradle 8.13, JDK 19.

## Stylus

`VeraActivity` sends stylus and eraser events through `StylusInput.kt` to the
same JNI bridge as a hardware mouse; winit's Android backend would read them as
plain touches and drop pressure, hover and buttons. In a match, a contact at or
above `0.25` normalized `AXIS_PRESSURE` becomes a selection drag once it moves
4 px, a lighter tap clicks on release, and a heavy press held still for the
touch mapper's 400 ms long press right-clicks to clear the selection. The
threshold is read as the force builds, not only on the first sample: a Wacom
Intuos Pro's tip reports 0.02–0.2 on `ACTION_DOWN` and passes 0.25 on the
following moves, and its drag still starts. A pen side button pans the camera
like two fingers.

Standard `BUTTON_STYLUS_PRIMARY`/`SECONDARY` bits work as AOSP reports them.
ColorOS Pencils (OPPO/OnePlus/Realme) report the side key as a wheel pulse from
their own mouse device, and their double-click is the vendor
`com.oplus.ipemanager.action.PENCIL_DOUBLE_CLICK` broadcast rather than a
MotionEvent button; those pulses latch the next contact as a pan. The module is
`src/app/input/android_stylus.rs`; `android_mouse.rs` keeps the mouse and
touchpad translation.

## Back key

BACK always goes to the game; the activity never finishes the task on it. A
match takes it as the Escape key: it opens the pause menu and is the credits
roll's Escape where that screen is up. A shell page takes it as the page's own
Back — the sidebar's last row — the main menu opens Exit's confirmation, a
message box answers it as Cancel, a score page leaves as its Continue button
does (the campaign, skirmish and result-card pages alike) while the co-op
result takes its sidebar's Quit, Launcher Options' sub-pages return to the main
options page first, a network room's Game Options takes its Cancel and its More
Options page returns to the main options page, the WOL lobby's Back steps the
chat view back to the games and the games out to the welcome page, Start Game's
verify dialog cancels the start, and a movie or the credits roll take their
Escape. A press is the frame's own, so nothing carries into another page.

`VeraActivity` asks `nativeBackPressed()` from an `OnBackPressedCallback`:
`app::input::android_back` queues one press for the next frame, and the frame
pump routes it (`App::android_back` in `src/app/handler.rs`): the boxes first
(`App::android_back_cancel_dialog`), the shell's own message box, the Escape
edge in a match (`App::android_back_in_game`), then the page's Back
(`App::android_back_page`). The manifest sets `enableOnBackInvokedCallback`, so
the same callback serves the predictive-back gesture on Android 13+. With that
setting off (侧滑跟手动画) the system sends a `KEYCODE_BACK` key instead, which
`dispatchKeyEvent` answers itself: GameActivity's surface would otherwise
consume it before `onBackPressed` ran and BACK would do nothing at all. In a
match the activity keeps the system's edge gestures off the game surface
(`nativeInMatch`), so a palm or a pen stroke along an edge cannot leave the
match; menus keep the gesture.

In a match, BACK that a mouse, pen or touchpad produces is that device's own
button, not navigation: Android raises one for a mouse's right click, and the
pointer bridge has already handled the button, so `dispatchKeyEvent` drops it
rather than open the pause menu. In a menu it is the page's Back like any
other BACK, so a mouse's back button still leaves the page.

## WOL credentials

The online sign-in form uses Android's Credential Manager through
`WolCredentials.kt` (`androidx.credentials`). It needs only the Activity, not a
real `EditText`, so it works over the GameActivity surface: opening the form
asks the system provider for a saved password (with `CancellationSignal`
cancellation when leaving the form or opening a popup) and fills the
username/password Edit nodes. Offering a password to the provider runs only
after the lobby accepts the sign-in (`http::Response::Authenticated`), covering
sign-in, registration and password reset while skipping a redundant re-prompt
for a credential the provider itself just supplied. The store remains the
system's, and the existing `Account.json` sign-in token stays the fallback when
no provider (for example a build without GMS) can answer. Missing or failing
providers are caught and logged without crashing, leaving manual entry intact.

`src/util/android_credentials.rs` is the platform-neutral queue: the Android
crate installs its JNI hooks (`request`, `cancel`, `save`), the shell drains
results in `shell_wol::poll`, and desktop builds have no hooks.

`src/util/android_editable.rs` owns the shared `EditableSnapshot`: field id,
screen rectangle, text, caret, composition, focus, autofill hint and input
type. Autofill consumes it now; a future IME cursor anchor can consume the same
snapshot without walking the GUI form again. `login::sync_autofill` builds it
from `WolAccountForm` and the GUI edit state (omitting the remembered-token
placeholder `********` so it is never reported as a real password); the Android
Autofill overlay turns each field into a `ViewStructure` child.

The same form also exposes virtual Autofill nodes through
`AutofillOverlayView.kt`, a transparent View over the GameActivity surface.
`login::sync_autofill` publishes each account field's id, hint (username,
password, `newPassword` only on Register/Reset, email), input type, rect and
text. On Create Account (`FormKind::Register`), the email row is isolated from
the password rows: focusing Email exposes only `emailAddress` (so Google
Autofill offers the user's saved email addresses instead of a previously saved
`org.vera20k` username), focusing Password/Confirm exposes `newUsername` +
`newPassword` without Email, and focusing Username hides Autofill.
Android gets fresh virtual IDs when the form or its visible fields change.
Edits keep their IDs within a form, so a delayed fill can only reach the form that requested it.
`AutofillVirtualState` stages each update atomically until `endFields`,
restarts the Autofill session (`cancel()` before `notifyViewEntered`) whenever
the visible `(id, hint)` schema changes, emits `notifyValueChanged` on text
edits and `notifyViewExited`/`notifyViewEntered` only on focus or screen-bound
changes, and `autofill()` delivers filled datasets as one atomic JNI batch
(`nativeAutofillBatch`). This is what lets Google
Password Manager offer a generated password on Create Account without polluting
the email row, while preserving Register's fields across the email-code Verify
step and committing the session on `connect_succeeded` (cancelling only on exit
or failed sign-in). Each child gets parent-relative bounds via
`ViewStructure.setDimens` (the API is `setDimens`, not `setDims`) in ascending
virtual-id order, while `AutofillManager.notifyViewEntered` adds the overlay's
`getLocationOnScreen` offset so multi-window and split-screen popups align.

## Touch chat

With [Touch Controls](#touch-controls) on, tap **Chat**, type a line and tap
**Send**. With them off, a long press on the message lane opens its edit and a
tap on the lane sends. That edit's text comes from the
platform input method through `util::android_ime`: winit 0.30's Android backend
delivers no `WindowEvent::Ime`, so the bridge reads the platform's text state each
frame, seeds it from the focused edit and hands its changes to that screen's own
input path. An open composition is drawn by the GUI library: `GuiStyle::ime`
(default `true`) paints it for the page's focused `Edit`, which covers the
chooser's search line and the setup room's chat. Only the in-game message lane,
the one edit outside the GUI trees, still paints its own. The library's
`ImeEvent` (`Preedit`/`Commit`/`Enabled`, `focus_rect`) is specified but not yet
used by the engine, and replaces this once its owner wires it.

The edits belong to the GUI library (`crates/gui/`, `docs/en/gui-library-api.md`): each shell
page keeps its `Edit` nodes in a `vera20k_gui` tree — the shell's one
`DialogController`, the WOL lobby's own tree, the Setups page and the saved-seed
browser, and the saved-game browsers' — so the
bridge asks the tree the current page owns for its focused edit, and takes from it
the text and caret to seed the platform buffer with, the node's rectangle for the
candidate window, and `Prop::Password` for the input method's password flag. The
finished text and each Backspace go back through that screen's own key entry
(`handle_wol_key`, `shell_lan::key_press`, `multiplayer_setup::key_press`,
`choose_map_search_text`, the saved-game browser's), the path a typed character
takes on the desktop. No screen keeps IME state of its own; the in-game message
lane is the one edit outside the GUI trees, and keeps the bridge it always had.

The keyboard comes up for the edit the player tapped. A press that lands on a GUI
`Edit` arms it (`util::android_ime::arm`, recorded by the shell's dialog
controller), because the pages give their edits the focus when they open: without
the tap, entering the LAN lobby, the setup room or Choose Map would put the
keyboard over the page. The WOL lobby and the save-name prompts ask for it without
a tap.

The bridge holds the input method's composing range back from those commits and
draws it in the IME colour, so a pinyin run only reaches the game once it is
committed. The password boxes report themselves
(`TYPE_TEXT_VARIATION_PASSWORD`), so the keyboard's dictionary never learns them,
and the name boxes are byte-only (`0x4D1(1)`): `ui::lan_shell::name_input` drops
every character above `0x7F` — the same rule VERA's account forms apply, and what
the native edit's own filter does with units from `0x100` up — and
`app::shell_lan` re-applies it to the node every frame within its 16-byte limit,
so a Chinese name cannot reach the single-byte roster row whichever path the text
arrived by.

When an edit refuses input, the game sends its accepted text and caret back to
the keyboard after composition ends. Chat can keep supplementary characters,
including emoji. Android counts the caret in UTF-16 units.

The engine needs an 8 MiB stack on the glue's game thread; `android/lib_main/build.rs`
links `-Wl,--wrap=pthread_create` and the wrapper raises a smaller requested
stack to 8 MiB (`util::thread_stack::android_stack`). It never lowers one: a
thread that asked for more keeps it, and a caller that brought its own stack
(`pthread_attr_setstack`) is left alone. `android-activity` stays the crates.io
0.6.0 release.

### Send keys on the LAN screens

The LAN lobby and room show a send button on desktop and Android.
Both put VERA's key where the online room's emote button sits,
using that button's own square art: `atlas.wol_emote_images()`'s released frame
(`wodact.pcx`, the `Picture::Emote` path), 26 x 23 authored pixels, six authored
pixels right of the box and one pixel above it. A tap sends through the screen's
own `Enter` path (`key_press`), so the chat, its length cap and its prefix behave
as typed text does. The online room keeps its native emote button. The LAN key
is host-drawn rather than a GUI node, so it
needs `!leaving` or it hangs over the next page's slide, and it answers the
emote button's hint (`STT:EmoteButton`) in the status line while the pointer is
on it.

The room's chat box takes the online room's measured geometry: its width is the
chat log's less the key and a six-pixel gap, and its row stays where the template
puts it. The LAN lobby's row moves to the same spacing, five authored pixels under
its log, and the key follows the row.

### Display cutout and rounded corners

The battlefield fills the window on Android, so the screen's punch-hole and
corner arc cover the top-left of what the game draws there. `VeraActivity`
records the cutout's safe inset and the top-left rounded corner's radius in its
`updateDisplayInsets`; the Android crate reads them over JNI
(`android/lib_main/src/lib.rs::display_insets`), `util::display_insets::get` returns them in
screen pixels, and `frame_offset` converts them to render-frame units through the
window and render sizes. The message lane moves in by them, the
in-match performance panel starts on the lane's line (its x is
battlefield-local, so it scales by the zoom), and the menu and loading screens'
panel uses the shell scale plus the same insets so one panel reads the same size
in both places. Everywhere else the hooks stay uninstalled and the insets are
zero.

With the default classic controls, a long press elsewhere on the battlefield is the touch mapper's right click
(`app::input::touch`, 400 ms), so it cancels whatever a right click cancels —
including a pending placement. Over the message lane the long press opens the
chat instead, and in an offline skirmish it opens it as the `ChatTarget::Skirmish`
that the plain Enter key picks, which cancels a pending `/…` spawn group
(`docs/en/skirmish-cheats.md`). A tap on the lane sends, as Enter does.

Residuals:

- The touch entry is Android-only. The browser build already takes text from the
  platform through its hidden textarea (`web::ime`), but on a touch browser the
  in-game chat has no way to open: it still needs the Enter key. Making the entry
  platform-neutral (Android and wasm) is recorded in the local plan as a separate
  change.
- Discoverability: the long press is invisible, so the first network match a
  profile plays posts one line into the lane (`VERA:TouchToChat`, five seconds
  in, white, no prefix, gone after ten seconds) and spends `[Android]
  ChatHint=no` the way `[Intro] Play` is spent (`app::persistence::chat_hint`,
  per profile). One attempt per match, then an hour's backoff
  (`match_state.input.chat_hint_due`); offline matches and matches played with
  Touch Controls (which have a Chat button) never trigger it, and
  later matches stay silent until a fresh install. The key is translated in
  every shipped language file.
- The soft keyboard is not kept out of the way. On a phone it covers the online
  login's edited field, and the password box's dots are what the player cannot
  see; the text still reaches the game because the bridge reads the platform's
  buffer, not the screen. `android-activity` reports the IME height through
  `MainEvent::InsetsChanged`, which winit drops, so lifting a page above the
  keyboard is a separate change (IME insets).
- When a tablet is connected to an external keyboard, ColorOS's secure input
  that a tap expands, while the same build on a phone shows the ordinary
  full-width secure keyboard. That is the input method's large-screen behaviour
  for a password field, not the app's editor info, so it stays as it is; if
  another input method shows a full-width secure keyboard on the tablet, this
  residual can be dropped.

## Classic touch gestures

In **Options → Extensions**, turn off **Touch Controls**, then enable **Classic touch gestures**
(`[VERA] ClassicTouch=yes` in `VERA.INI`, off by default). This applies only
to Android matches with the classic sidebar. Tap to click and drag to box-select.
To chat, clear your selection or exit building placement, then hold the message lane.
In a match, open **Game Controls → Controls** to switch gestures or adjust and reset
the offsets.

- Tap with two fingers to right-click. To pause or cancel production, land
  either finger on the icon. Keep it there and tap elsewhere to repeat.
  Taps spanning two different icons are ignored.
- Slide two fingers together and hold to keep scrolling. Move farther from
  the start to speed up, return to the start or lift a finger to stop. Drag
  three fingers to move the map directly.
- With **Pinch Zoom** on, pinch or spread to zoom. Once recognized,
  scrolling and zooming stay separate until release.
- With a controllable unit selected, hold still on the battlefield for
  400 ms, drag the reticle to aim and lift to force fire once. A second
  finger cancels aiming. You can start or move the reticle anywhere on
  the map under the message lane and place buildings there too.
- Drag a ready building from its icon, or tap the icon and touch the map.
  Move to preview and lift to place. Tap with a second finger to cancel
  placement and keep the building ready.
- **Aim & build offset X** and **Aim & build offset Y** move both the reticle
  and the building preview. The defaults put them 24 dp left and 32 dp above
  your finger (`PlacementOffsetX=-24`, `PlacementOffsetY=-32`). Each ranges
  from −64 to 64 dp. Set both to zero to target directly under your finger.
- While aiming or placing a building, hold your finger near a battlefield
  edge for 200 ms to scroll slowly. The zone extends 48 dp into the map
  from the top, left and right (next to the sidebar), and 20 dp up from
  the bottom command bar. The closer your finger gets to the edge, the
  faster the map scrolls. Offsets have no effect on scrolling. Move away,
  lift your finger or touch with a second finger to stop.

## Touch Controls

The Options page's **Touch Controls** box (`[VERA] TouchControls=` in
`VERA.INI`, on by default; Controls page, or the VERA20k list under
Extensions) plays battles with touch buttons in place of the sidebar and the
command bar. The game reads the box as each battle begins
(`loading::transitions::install_world_presentation` calls
`touch_hud::set_enabled`), so a change made during a battle applies from the
next one. Off, battles keep the original sidebar and command bar and the
touch mapper above. The overlay is `TouchHud.kt` over the activity; what it
shows and what its buttons do is the browser's touch HUD (`app::mobile_hud`,
[wasm.md](wasm.md#touch-hud-experiment)).

With it on, the battlefield fills the window and the radar floats in the
corner. Tap **Build** to open or close the production drawer. Tap a card to
queue it, or hold it to pause or cancel as you would with a right click. When a
building or superweapon is ready, tap the desired spot and then **Confirm**.
While a building is placed or a superweapon aimed, the Confirm/Cancel row
follows the target instead of staying at the bottom: it sits above the
target's SHP (for a superweapon, its targeting cursor's icon), its height taken
from that SHP's top, and it moves aside from the minimap, the corner buttons
and the target itself. The engine publishes the rectangle as `aimAt` in the
overlay's state, every 40 ms while aiming, and the overlay polls every 33 ms so
a fast drag keeps up; without a target rectangle the row stays at the bottom
center.

With **Shift-Click Batch Queue** enabled, eligible unit tabs in **Build**
offer **×1**, the configured batch size (default **×5**) and **∞**.
Choose a quantity and tap a unit. In **∞** mode tap the same unit again
to stop future production without cancelling the queue. Switching tabs
returns to **×1**. Use **×1** to resume a held build. Long press still
holds or cancels an order. Turning batch queueing off stops repeats.

Drag one finger across the battlefield to box-select, double-tap one of your
units to select the visible units of its type, or hold a unit to inspect it.
Drag two fingers to move the map and pinch to zoom by default. The stick in the lower left also moves the camera
without changing the selection. Open **Teams**: hold a team number to assign
the current selection, then tap to recall it.

**Orders** offers attack move, force fire and the other keyboard orders;
hold attack move or force fire to leave it armed. Tap the **Base** or **Alert**
icons to centre the map. The touch controls step aside for the in-game menu, and
mouse and stylus still keep their existing battlefield input.

On wide screens (`smallestScreenWidthDp >= 600`, re-evaluated across foldables
and split-screen resizes), the category dock gains a drag grip (`⋮⋮`) on its
left (`DockLayout.kt`): holding it for 250 ms drags the dock anchored at the
grip's centre, and releasing in the upper or lower half snaps it below the top
row or back to the bottom right (persisted in `SharedPreferences`), moving the
production drawer below a top-docked row. Phones keep the bottom dock and hide
the grip; observer, replay and live-watching modes hide it as well, and aiming,
menus or cancelled gestures abort a drag. On API 31+, `TouchHud.kt` also queries
`WindowInsets.getRoundedCorner` alongside `displayCutout`: wide screens clear
all four corners, while phones keep vertical insets to the cutout alone so
corner radii do not eat drawer rows. After layout, the overlay reports its
open `drawer`, `dock` and full `safe` rectangles as window fractions
(`{"c":"drawer"}`, `{"c":"dock"}`, `{"c":"safe"}`, accepted through menu and
replay filters and cleared when Touch Controls are off) so
`app::presentation::super_timers` keeps superweapon timer lines left of an open
drawer, above a bottom dock, or in the safe area's bottom right below a
top-docked row; overlays that do not report rects (such as the browser touch
HUD) fall back to a 52 dp bottom inset, and compact timer folding limits stay
the same across platforms.

The top bar, category dock and **Base**/**Alert** controls use 44 dp Material
Symbols vector drawables, while the Build drawer's production tabs use 44 dp
RA2-style filled vector drawables (`ic_hud_*.xml`), all tinted with the active
faction palette while keeping localized accessibility labels
(`contentDescription` and `tooltipText`). Credits and power sit in separate icon blocks (`ic_hud_money`
for Allied, `ic_hud_ruble` for Soviet and Yuri, with locale-formatted credits;
`ic_hud_power` with `out / drain`, switching to the warning colour when low),
and **Repair** and **Sell** sit on the dock beside the category toggles. During
replay playback and live watching (`"replay"` / `"watching"`), **Chat**, the dock and
drawer are hidden, the top-right **Menu** icon
switches to **Close** (`ic_hud_close`), and only `Menu`, `CloseInfo`, `Pan`, `Base`, `Event`
and layout rect reports pass the command filter; tapping **Close** queues a
`LeaveRequest` (`Replay` or `Watching`) in `app::mobile_hud` for `frame.rs` to
return to Replays (`ReturnToReplays`) or exit live watching
(`keep_running_for_exit`).

When a structure, defence or online superweapon is ready to place or fire,
`app::mobile_hud` publishes `"factoryReady"` and `"superReady"`, and
`TouchHud.kt` blinks the corresponding control between `PanelColor` and
`ActiveColor` on a fixed 1.33 s cycle (665 ms lit, 665 ms idle, driven by
`SystemClock.uptimeMillis()` independent of simulation speed). With its drawer closed, the Build (`ic_hud_factory`) or Powers
(`ic_hud_powers`) dock key blinks; with Build open, a ready Structures or
Defences row blinks its own background box, or the inactive tab holding it
blinks; with Powers open, each ready superweapon row blinks.

| Area | Drawable | Function |
|---|---|---|
| Top bar | `ic_hud_money.xml` | Allied credits readout (locale-formatted integer). |
| Top bar | `ic_hud_ruble.xml` | Soviet and Yuri credits readout (locale-formatted integer). |
| Top bar | `ic_hud_power.xml` | Power readout (`out / drain`, warning colour when low; hidden without power data). |
| Top bar | `ic_hud_chat.xml` | Opens the in-match chat dialog (hidden during replay playback and live watching). |
| Top bar | `ic_hud_menu.xml` | Opens the in-game pause menu during normal play (`{"c":"menu"}`). |
| Top bar | `ic_hud_close.xml` | Replaces `ic_hud_menu.xml` during replay playback and live watching to exit to Replays or leave watching. |
| Map tools | `ic_hud_base.xml` | Centres the camera on your base (`{"c":"base"}`). |
| Map tools | `ic_hud_alert.xml` | Centres the camera on the most recent radar alert (`{"c":"event"}`); shown only while the alert exists. |
| Category dock | `ic_hud_repair.xml` | Toggles building repair mode (`{"c":"repair"}`, highlighted while active). |
| Category dock | `ic_hud_sell.xml` | Toggles building sell mode (`{"c":"sell"}`, highlighted while active). |
| Category dock | `ic_hud_factory.xml` | Toggles the **Build** production drawer; blinks while closed if a structure or defence is ready. |
| Category dock | `ic_hud_orders.xml` | Toggles the **Orders** drawer (attack move, force fire, unit orders, repair/sell and building actions). |
| Category dock | `ic_hud_teams.xml` | Toggles the **Teams** drawer (hold to assign teams 1–5, tap to recall). |
| Category dock | `ic_hud_units.xml` | Toggles the **Units** drawer (selected-unit breakdown, select combatants by class, deselect). |
| Category dock | `ic_hud_powers.xml` | Toggles the **Powers** (superweapons) drawer when available; blinks while closed if a superweapon is ready. |
| Build tabs | `ic_hud_structures.xml` | Selects the Structures production tab (`tab: 0`); blinks when inactive with a ready structure. |
| Build tabs | `ic_hud_defences.xml` | Selects the Defences production tab (`tab: 1`); blinks when inactive with a ready defence. |
| Build tabs | `ic_hud_infantry.xml` | Selects the Infantry production tab (`tab: 2`). |
| Build tabs | `ic_hud_vehicles.xml` | Selects the Vehicles production tab (`tab: 3`; includes Aircraft & Naval in 4-tab mode, Vehicles only in 6-tab mode). |
| Build tabs | `ic_hud_aircraft.xml` | Selects the Aircraft production tab (`tab: 4`, shown when 6-tab mode is active). |
| Build tabs | `ic_hud_naval.xml` | Selects the Naval production tab (`tab: 5`, shown when 6-tab mode is active). |

`DrawerWidth.kt` (`drawerWidthPx`) sizes the drawer from the widest row title
or detail seen so far in the match, bounded by a minimum of 184 dp in 4-tab
mode (four 44 dp icon tabs plus padding) or 272 dp in experimental 6-tab mode
(`[VERA] ExperimentalMaster=` + `[VERA] SidebarSixTabs=`, which switches the
Build drawer live between 4 and 6 tabs) and a 240 dp soft cap scaled by
`fontScale` and clamped to the safe width. Under the same Experimental page,
**Compact non-build drawers (6-tab)** (`[VERA] TouchHudCompactDrawers=`, on by
default) keeps the Orders, Teams, Units and Powers drawers on the 4-tab width
rules (`184 dp` min / `240 dp` soft cap with separate monotonic measurement) so
non-production panels do not reserve extra width for 6 tabs; unticking it keeps
every drawer at the 6-tab width. The width grows monotonically so paging or
unlocking items never makes the drawer jump narrower, and resets on match start,
configuration change, tab-count/compact change or language change; long row
titles wrap up to two lines with balanced breaks and normal hyphenation instead
of widening past the soft cap. All 49 touch HUD strings (`touch_hud.xml`)
ship in 13 locales (`en`, `zh-CN`, `zh-TW`,
`de`, `es`, `pt-BR`, `ru`, `ko`, `sv`, `tr`, `ar`, `th`, `vi`). Because the
engine's language can differ from the system locale and change at runtime,
`app::mobile_hud` publishes `"lang"` (`i18n::selected_language()`), and
`TouchHud.kt` builds a localized `Context` (`createConfigurationContext`) to
refresh `layoutDirection` (RTL for Arabic), every label, icon description,
camera stick label, chat dialog string, credit format and drawer width without
a restart. On Android, picking a language in Launcher Options also persists the
options profile immediately (`persist_options_profile`) while shell titles,
cached Options labels, language choices and in-game Game Speed/Sound captions
refresh live (with Back/Escape closing an open Launcher Options dropdown
first).

**Camera Stick** (`TouchCameraStick=yes`) shows the touch HUD joystick.
Turn it off for more space. **Pinch Zoom** (`PinchZoom=yes`) works with
either sidebar, independently of Mouse Wheel Zoom. Turning it off keeps
two-finger panning. Both settings are under Controls and Extensions.
With [Classic touch gestures](#classic-touch-gestures), two fingers control
continuous scrolling and three fingers pan directly.

A finger drag on either minimap pans without giving an order on release.
A tap keeps the normal radar action. A pinch keeps the map under the fingers
until the map edge or zoom limit stops it. A pan holds zoom steady until the
spread changes by more than 6%. Gestures starting on a black bar or outside
the battlefield leave the camera alone.

Residuals:

- The command bar's beacon, planning mode and cheer buttons have no touch
  button: with Touch Controls on they need a keyboard.
- While a finger holds the camera stick, a second finger on the battlefield
  does nothing: the window gives a touch to the view its first finger landed
  on, so that a pinch keeps both fingers.

## A touch HUD from the embedding app

`VeraActivity` draws the built-in touch HUD (`TouchHud.kt`) over a match. An app that embeds the `vera-activity`
library (the launcher shell) can draw its own instead: it names a `GameHudFactory` (`GameHud.kt`) in a
`<meta-data android:name="org.vera20k.HUD_FACTORY" android:value="...">` on the `VeraActivity` entry of its manifest.
The activity creates the factory by reflection (public no-argument constructor), hands it a `GameHudBridge` for the
touch HUD protocol ([wasm.md](wasm.md#touch-hud-experiment): state, command, picture), adds the returned view over the
match and tells it when the activity is in front. Without the meta-data, or when the class cannot be created, the
built-in HUD is installed as before; nothing of it changed.

## Windows local-build gotchas

- Run Cargo from a Developer PowerShell. Without `INCLUDE`/`LIB`, `ring`'s C
  build dies with `D8050: cannot execute 'c1.dll'`.
- Point `TMP`/`TEMP` at a directory inside the checkout. The Android Clang
  driver otherwise fails `unable to make temporary file: Permission denied`
  while `ring` builds its assembly in parallel.
- Point `GRADLE_USER_HOME` inside the checkout when `%USERPROFILE%\.gradle` is
  not writable: Gradle otherwise fails with
  `Could not initialize native services … Failed to load native library
  'native-platform.dll'`.

## TODO

Save/Map files import/export, the rest of the touch UI (the shell pages are still
pointer-sized for a mouse), audio focus, LAN locks, and the soft-keyboard
insets that would lift a page above the keyboard.
