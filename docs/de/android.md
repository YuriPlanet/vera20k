---
layout: default
title: "Android-Build"
lang: de
---

# Android-Build

**Status: erste Android-Unterstützung, auf Geräten verifiziert.** Ein Debug-APK spielt den Vorspann, erreicht die Shell, importiert eine Retail-Installation und nimmt an jeder Stelle, an der das Spiel ein Eingabefeld hat, Text von der Tastatur der Plattform an; LAN-Lobby und LAN-Raum senden über eine eigene Taste, und der Chat im Match öffnet sich per langem Druck. HD-Kartenvorschauen zeichnet ein eigener Hilfsprozess, den ein Dienst hostet, sodass sich die Kartenliste wie auf dem Desktop mit Bildern füllt und das Spiel weiterläuft, während eines rendert. All das lief auf einem Android-16-arm64-Tablet (OnePlus Pad 2 Pro) und einem OnePlus 13. Die offenen Punkte am Ende trennen das noch von einer Veröffentlichung.

## Aufbau

Die Android-Portierung verteilt sich auf zwei Repositorys. Dieses, die Engine, enthält nur die Rust-Seite: die beiden nativen Bibliotheken in `android/lib_main/` und `android/lib_mappic/` sowie die plattformneutralen Warteschlangen, die sie befüllen (`src/util/android_*`); diese liegen im gemeinsamen Crate, damit Desktop-Builds sie ohne installierte Hooks kompilieren. Die [Android-Shell](https://github.com/YuriPlanet/vera20k-shell) enthält in ihrem `android/` das Gradle-Projekt: die Kotlin-Laufzeit, die der native Code aufruft (`android/vera-activity/`), das eigenständige APK (`android/app/`), Ressourcen und Branding sowie Build und Release des APK. In der Tabelle und im Folgenden liegen Pfade unter `android/vera-activity/`, `android/app/` und `android/tools/` im Shell-Repository.

Beide Hälften verbindet ein Vertrag aus Namen: Die native Bibliothek exportiert JNI-Methoden, die an `org.vera20k.VeraActivity`, `MapPictureService` und `VeraHeadless` gebunden sind, und ruft benannte Kotlin-Methoden zurück. Eine Änderung an dieser Brücke landet zuerst hier, dann in der Shell und in jeder anderen App mit eigener Kopie der Kotlin-Laufzeit (die Android-App des VERA20K-Launchers hat eine).

| Pfad | Was es ist |
|---|---|
| `android/lib_main/` | Die `vera20k-android`-cdylib (`libvera20k_android.so`): `android_main`, die Korrektur des Arbeitsverzeichnisses und die Übergabe an `vera20k::entry::run_with_loop`. Sie installiert die Hooks, die die Engine über Statics erreicht — die Texteingabe-Brücke (`util::android_ime`), die Display-Insets, das Launcher-Symbol, die Geräteidentität, die WLAN-Bindung und den Start des Kartenbilds —, und ihr Rumpf ist `#![cfg(target_os = "android")]`, Desktop-Builds kompilieren sie also leer. `build.rs` linkt `-Wl,--wrap=pthread_create`, was die Threads des Spiels auf einen 8-MiB-Stack hebt. |
| `android/lib_mappic/` | Die `vera20k-mappic`-cdylib (`libvera20k_mappic.so`): `MapPictureService.nativeRun`, das `app::run_map_picture_helper` aufruft, um die von den Menüs geschriebene Anfrage zu zeichnen. Es linkt den Client ohne `ui-fonts`, bettet die Ersatzschriften also nicht ein, und deklariert die Symbole `android_main`/`__wrap_pthread_create`, die der Android-Kleber des Clients weiterhin referenziert. |
| `android/vera-activity/` | Das Bibliotheksmodul (`com.android.library`, Namespace `org.vera20k`): `VeraActivity`, das Touch-HUD, die Hilfsklassen, Ressourcen und mitgelieferte Karte, der Activity-Manifest-Eintrag mit `android:process="${veraGameProcess}"` sowie `jniLibs/`, wohin die Rust-Bibliotheken landen. Die JVM-Tests liegen in dessen `src/test`. |
| `android/app/` | Das eigenständige Engine-APK: ein dünnes Anwendungsmodul (`applicationId` `org.vera20k`) über `:vera-activity` für Launcher-Symbol-Aliase, Version, Signatur und ABI-Liste; setzt `veraGameProcess` auf den eigenen Prozess, sodass das APK ein einzelner Prozess bleibt. |
| `android/vera-activity/src/main/java/org/vera20k/VeraActivity.kt` | Öffnet die Systemordnerauswahl oder für eine ZIP die Dateiauswahl und liest die Auswahl über Androids `ContentResolver` ([Game-Dateien importieren](#importing-the-game-files)). Es verantwortet außerdem BACK: ein `OnBackPressedCallback` für die prädiktive Zurück-Geste und `dispatchKeyEvent` für eine `KEYCODE_BACK`-Taste, die ein Gerät mit abgeschalteter 侧滑跟手动画 (prädiktives Zurück) statt der Geste liefert. |
| `android/vera-activity/src/main/java/org/vera20k/AssetImportJob.kt` | Verantwortet Importzulassung, Abbruch, sichere Zielpfade, das Entpacken einer ZIP, die atomare Veröffentlichung der fertigen Kopie und das Entfernen dessen, was ein abgebrochener Import hinterließ. Seine Dateisystemtests laufen auf der JVM. |
| `android/vera-activity/src/main/jniLibs/` | Wohin `cargo ndk -o` beide Bibliotheken schreibt: `libvera20k_android.so` und `libvera20k_mappic.so`. Generiert, von Git ignoriert. |
| `src/app/input/android_back.rs` | BACKs Tastenwarteschlange und das Match-Flag. Ein Druck wird gespeichert, nie verworfen, und weckt die Ereignisschleife über ihren Proxy, sodass eine untätige Shell-Seite in ihrem nächsten Frame antwortet; das Flag entscheidet nur, ob die Activity die Randgesten des Systems in Ruhe lässt. |
| `src/app/handler.rs` (BACK-Router) | `App::android_back`: zuerst die Boxen (die VERA-Dialoge, die Spieloptionen des Netzwerkraums, die Prüfung von Start Game), dann die eigene Messagebox der Shell, die Escape-Kante im Match, dann die Seite des Bildschirms (`App::android_back_page`). Jede Zuordnung läuft über denselben Owner wie ihr Bedienelement auf dem Bildschirm, BACK und Schaltfläche können also nicht auseinanderlaufen. |
| `src/entry.rs` | Start, den die Desktop-Binary teilt: Logging, Panic-Hook, Banner, Ereignisschleife, Exit-Status. `main.rs` ist jetzt nur noch die CLI-Schalter plus ein Aufruf dorthin. |
| `src/util/display_insets.rs` | Aussparung oben links und Inset der abgerundeten Ecken des Bildschirms. Die Activity misst beides aus den Fenster-Insets in Bildschirmpixeln; `frame_offset` rechnet sie in Render-Frame-Einheiten um, und die Nachrichtenzeile sowie die Performance-Panels rücken entsprechend ein. |

Der Bibliotheksname muss synchron bleiben: Das Crate heißt `vera20k-android`, das Artefakt also `libvera20k_android.so`. GameActivity trägt keine `android.app.lib_name`-Metadaten, deshalb lädt das Companion-Objekt von `VeraActivity` diese Bibliothek selbst, und `MapPictureService` lädt `libvera20k_mappic.so` auf dieselbe Weise.

## Bauen

Dieses Repository baut die beiden nativen Bibliotheken; die [Android-Shell](https://github.com/YuriPlanet/vera20k-shell) packt sie in ein APK. Ihre `android/README.md` enthält das vollständige Rezept, ihr Workflow **Android ARM64 APK** baut ein Test-APK gegen jeden Engine-Branch, -Tag oder -Commit, und ihr `android/scripts/build-native.sh` führt die beiden folgenden Befehle im Engine-Checkout aus, den `VERA_ENGINE_DIR` nennt.

Voraussetzungen: `ndk;28.2.13676358`, `cargo-ndk` und das Rust-Target `aarch64-linux-android`. Im Stamm dieses Repositorys ausführen, mit `ANDROID_NDK_HOME` auf diesem NDK und `<jniLibs>` als Zielordner der Bibliotheken (in der Shell `android/vera-activity/src/main/jniLibs`):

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

Für schnelle lokale Iteration `--profile fast` verwenden (und die Standard-Features behalten). Ein `cargo check`, das in unter einer Sekunde `Finished` meldet, hat die Änderung nicht gesehen — die Datei anfassen und erneut prüfen, bevor man einem Geräte-Build traut. `x86_64` ist nur für den Emulator; `x86_64-linux-android` mit `rustup` installieren und bei Bedarf `-t x86_64` ergänzen.

### Build-Caches über Checkouts hinweg

Der Rust-Cache eines Checkouts ist groß (allein ein Debug-Profil kann 100 GB überschreiten), und ein zweiter Worktree bekommt seinen eigenen: `tools/cargo_run` hält die Caches aller Checkouts unter `target/owned-worktrees/<checkout-hash>` des primären Checkouts, das Verzeichnis ist also geteilt, die Artefakte nicht. Bereits geteilt sind `CARGO_HOME` (Registry, Git-Checkouts, Crates) und `GRADLE_USER_HOME`.

Um kompilierte Crates zwischen Worktrees zu teilen, `sccache` vor `rustc` setzen:

```powershell
cargo install sccache --locked        # once
$env:RUSTC_WRAPPER      = 'sccache'
$env:CARGO_INCREMENTAL  = '0'         # incremental output is never cached
$env:SCCACHE_DIR        = 'D:\Programming\cargo-cache\sccache'  # all worktrees
$env:SCCACHE_CACHE_SIZE = '20G'
sccache --show-stats                  # hits, misses, cache location
```

`sccache` cached die Kompilierung von Bibliotheken und Abhängigkeiten, einschließlich der Ziele `aarch64-linux-android` und `wasm32`, sodass der erste Build eines zweiten Worktrees sie wiederverwendet. Die finale Binary oder cdylib cached es nie (der Server protokolliert `CannotCache(crate-type, bin)` — ein abhängigkeitsfreies Crate zeigt daher gar keine Treffer), und es cached auch das Linken nicht.

Speicher zurückgewinnen: `target/owned-worktrees/<hash>` eines ausgemusterten Checkouts löschen, ebenso `target/aarch64-linux-android` (das Standardziel von `cargo ndk`, beim nächsten nativen Build neu erzeugt) und `target/debug`; das für Geräte-Builds genutzte Profil `fast` bleibt klein.

<a id="importing-the-game-files"></a>

## Game-Dateien importieren

Ohne Installation bietet die Startkarte **Import Game Files** (`ui::asset_import`). Ihr Dialog nimmt den von einem PC kopierten Ordner von Yuri's Revenge auf zwei Wegen an:

- **Choose Folder** öffnet `ACTION_OPEN_DOCUMENT_TREE` (`VeraActivity.startFolderPicker`). Ein Baum ohne `ra2md.mix` und `ra2.mix` an seiner Spitze wird abgelehnt, bevor irgendetwas kopiert wird.
- **Choose ZIP** öffnet `ACTION_OPEN_DOCUMENT` für eine ZIP dieses Ordners (`startZipPicker`). Eine Datei kann von beliebigem Anbieter kommen, auch von Google Drive, wo sich kein Ordnerbaum auswählen lässt, sodass der Spieler die ZIP nicht erst mit einem Dateimanager entpacken muss. `AssetImportJob.unzip` streamt ihre Einträge in den Ordner des Imports. Ein absoluter Eintrag oder einer mit einem `..`-Schritt lehnt die ganze ZIP ab, und ein Name ohne das UTF-8-Flag der ZIP wird als Latin-1 gelesen, ein in einer Windows-Codepage benannter Ordner kann den Import also nicht aufhalten. Das Spiel ist der eine Ordner am nächsten zur ZIP-Spitze, der die Archive enthält: ihre Wurzel oder, meist, der gezippte Ordner selbst. Die Konfiguration nennt diesen Ordner, und alles daneben (macOS' `__MACOSX`) bleibt in der Kopie ungenutzt. Zwei solche Ordner auf derselben Tiefe lehnen die ZIP ab. Ein Stream erreicht die eigene Eintragsliste der ZIP erst an ihrem Ende, die Archive werden also geprüft, sobald jeder Eintrag draußen ist, weiterhin bevor irgendetwas veröffentlicht wird. Eine beschädigte oder abgeschnittene ZIP wird mit dem abgelehnt, was der Leser gefunden hat. Ebenso ein unkomprimierter Eintrag, dessen Größe seinen Daten folgt, wie ihn manche Streaming-Zipper schreiben und Java's `ZipInputStream` nicht lesen kann; der Spieler zippt den Ordner dann erneut. Ein Cloud-Anbieter wie Google Drive lädt die ganze ZIP womöglich, bevor ihr erstes Byte ankommt: Die Karte zeigt bis dahin 0 MB, und Cancel reicht ein `CancellationSignal` an den Anbieter, damit er das Laden stoppen kann.

Beide Wege brauchen denselben freien Platz und kopieren in einen neuen Ordner `files/ra2-staging-*`, während die alte Installation ausgewählt bleibt (`AssetImportJob.run`). Die Karte zählt die kopierten Megabytes in 16-MB-Schritten; Cancel wartet, bis die Teilkopie entfernt ist. Nur eine vollständige Kopie wird zu `files/ra2-import-*` umbenannt und dann in `VERA.INI` genannt. Ein mitten im Import getöteter Prozess entfernt seinen Staging-Ordner nie, deshalb löscht jeder Import zuerst jeden `ra2-staging-*`-Ordner (`removeAbandoned`), bevor er den freien Platz prüft; eine Installation trägt diesen Namen nie. Ein Ordner, den ein Abbruch unter einer älteren Version hinterließ, ist wie eine Installation benannt und bleibt, ebenso frühere Installationen. Der gewählte Ordner oder die ZIP wird nie verändert. Die Activity unterscheidet die beiden Antworten an ihrer URI (`DocumentsContract.isTreeUri`), beide kommen also über denselben `nativeOnFolderPicked`-Aufruf zurück.

<a id="hd-map-previews"></a>

## HD-Kartenvorschauen

Bis ein schärferes Bild der gewählten Karte ankommt, zeigt das Vorschaufeld das eigene Vorschaubild der Karte, bei einer Karte ohne eigenes Vorschaubild Schwarz, wo das Bild hinkommt, wie auf dem Desktop. Unter Android lässt sich der versteckte `--map-picture`-Lauf nicht auf Desktop-Art starten: `current_exe()` ist `/system/bin/app_process64`, und ein nacktes app_process bricht mit `Error changing dalvik-cache ownership` ab. Der Lauf lebt dort deshalb in einem eigenen Prozess.

1. Die Menüs schreiben `files/tmp/mappic-request`: die Argumente, die ein Desktop-Lauf bekommt, eines pro Zeile, also Karte, ihre SHA-256, der PNG-Pfad, Mod und RA2-Modus des Spiels (`map_picture::start_helper`, `MapPictureRequest::run_args`). Sie starten einen Helfer erst, wenn der Prozess des letzten geendet ist, was die Sperre auf `files/tmp/mappic.lock` freigibt (`map_picture::helper_ended`): Ein Start, der einen noch endenden Prozess erreichte, würde dort laufen und mit ihm verloren gehen.
2. `util::mappic::start` erreicht `VeraActivity.startMapPicture`, das `MapPictureService` im Prozess `:mappic` startet. Ein Dienst, keine Activity: Das Starten einer Activity pausiert die eigene des Spiels, und winit verwirft ihre Oberfläche und ihr Audio, ein Bild fror die Menüs also für die Sekunden ein, die es brauchte.
3. Der Dienst lädt `libvera20k_mappic.so`; sein JNI-Einstieg nimmt das files-Verzeichnis des Dienstes, übernimmt es als Datenordner, protokolliert nach `files/logs/map-picture-<UTC>-<pid>.log` und ruft `app::run_map_picture_helper` auf einem 8-MiB-Thread. Der nimmt Edition und Mod der Anfrage an, wie ein Desktop-Lauf seine Argumente annimmt, beendet sich nach demselben Zeitlimit (`map_picture::watch_lifetime`) und rendert dieselbe Sitzung — echter Renderer, eigener Vorschauplatz der Karte, Startmarker — in einen Offscreen-GPU-Frame (`GpuContext::new_offscreen`, `PlatformWindow::headless`) statt in ein Fenster, und der Prozess wird nach dem Ende getötet, damit das nächste Bild mit einer sauberen Karte beginnt.
4. Die Menüs pollen auf das PNG (`app::map_picture::pictures::poll_helper`), und das Bild ersetzt das Vorschaubild oder das Schwarz, sobald es eintrifft. Der Helfer löscht die Anfrage, sobald er ihre Sperre hält (`map_picture::take_request_file`), ein ohne Bild endender wird also beim nächsten Poll bemerkt (`map_picture::helper_done_with_request`), und ein hängender läuft wie ein Desktop-Lauf in ein Timeout; so oder so wird die Karte als fehlgeschlagen gemerkt. Ein Helfer, der beim Start eines Matches oder beim Abwählen von HD Map Previews noch zeichnet, endet in seinem eigenen Prozess: Die Menüs warten nicht mehr auf ihn, und der nächste Helfer startet, sobald er geendet hat. Solange die Anfrage läuft, zeigt die Vorschaukarte `VERA:MapPictureRendering` („Rendering the HD map picture..."), in Gelb der Shell auf einer halbtransparenten Platte.

Der Helfer ist eine zweite Kopie des Clients und lässt deshalb mit dem Feature `ui-fonts` die Noto/Unifont-Ersatzschriften (27,3 MB) weg; die Ziffern seiner Startmarker kommen aus der Retail-GAME.FNT. Nur Android-Builds lesen das Feature: Jeder andere Build hat die Schriften unabhängig von seinen Features, und die Bibliothek des Spiels schaltet es ein (`android/lib_main/Cargo.toml`). Es geht nicht in die Netzwerk-Build-Prüfung ein. Der Helfer behält die Wasm-Engine: Der Lauf lädt die Wasm-Module einer Karte und eines Mods wie ein Match und kann eine solche Karte ohne sie nicht laden.

Auf arm64 mit `--profile fast` gemessen, wobei der Helfer dann auch die Wasm-Engine (12,2 MB) wegließ: `libvera20k_android.so` 118,11 MB, `libvera20k_mappic.so` 77,00 MB, APK 149,32 MB. Auf dem Pad 2 Pro füllte die Kartenliste `MapPreviews` mit Bildern (`Wrote the 1152x352 picture of XTerritor.MAP in 6.3s`), der Helfer endete mit `The map-picture helper finished`, und es wurde kein `.vera20k:mappic`-Absturz verzeichnet; das Spiel behielt Audio, Eingabe und eigene Mod-Oberfläche, während das Bild rendert. Jedes Bild zahlt für einen frischen Prozess und ein vollständiges Laden der Regeln, etwa 3–6 s pro Karte, deshalb halten die Menüs immer nur eine Anfrage in der Luft. Der Desktop behält seinen eigenen Weg: Er startet einen Kindprozess und zeigt keine Wartezeile.

## Die Mods-Seite unter Android

Die App besitzt ihren Speicher, kein Dateimanager kann also `files/Mods` öffnen. Die Seite behält ihre Liste, Play Only This (oder Apply Order), Enable Mod und Move Up, hat aber keinen Platz für Move Down; die übrigen Zeilen der rechten Spalte gehören Android:

| Zeile | Aktion |
|---|---|
| Add Mod | Choose ZIPs und Choose Folder öffnen den System-Dateimanager (`VeraActivity.pickModZip`, `pickModFolder`). Die Activity kopiert die Auswahl nach `files/tmp/mod-import-*/` unter Beibehaltung des Namens, und die übliche Vorschau und Installation von Add Mod nehmen sie von dort (`app::shell_mod_import`). Die Kopien werden gelöscht, sobald der Import endet oder Add Mod schließt, sowie beim nächsten Start. Make Your Own beginnt stattdessen einen neuen Mod. |
| Export Mod | Fragt nach einer ZIP oder einer Ordner-Kopie. Eine ZIP wird in ihren eigenen Cache-Ordner gepackt, damit eine frühere Freigabe lesbar bleibt. Cancel oder Back stoppt das Packen. Das Ergebnis öffnet im System-Freigabepanel (`VeraActivity.exportModZip`, FileProvider); eine Ordnerkopie geht an `ACTION_OPEN_DOCUMENT_TREE` (`exportMod`). |
| Rename Mod | Fragt nach einem neuen Namen; benennt den Ordner um und hält ein angezeigtes `mod.ini`-`Name=` sowie die Wahl des nächsten Starts im Gleichschritt. |
| Delete Mod | Fragt zuerst, entfernt dann den Ordner und seine Startbildschirm-Verknüpfungen. Anders als am Desktop auch bei einem Mod, der gerade verwendet wird. |
| Add Desktop Entry | Heftet eine Startbildschirm-Verknüpfung für den gewählten Mod an (`VeraActivity.pinMod`). |

Make Your Own und Rename Mod fragen den Namen in einem eigenen Dialog der Seite (`ui::mods_shell::NAME_EDIT`), in den die Bildschirmtastatur tippt (`app::input::ime`). Die Toasts der Activity sagen in der Sprache des Spielers, wie ein Export oder eine fehlgeschlagene Kopie ausging; die Engine erreicht die Activity über `util::mod_actions`, deren Hooks nur das Android-Crate installiert.

## Einen Mod von einer Verknüpfung starten

Eine Launcher-Verknüpfung startet das Spiel auf einem Mod, ohne die eigene Wahl des Spielers zu ändern. Ihr Intent trägt das Extra `org.vera20k.ENTRY`, das die Activity einmal übergibt (`VeraActivity.takeLaunchEntry`): `mod:<folder>` setzt die Wahl, `--mod <folder>` ergibt einen Desktop-Start (`app::mods::launch_entry_switch`), sodass dieser Ordner nur für diesen Start lädt und `VERA.INI` das `[Paths] Mod` des Spielers behält.

Add Desktop Entry heftet stattdessen `modid:<id>` an. Die id ist der Hex-String in `.vera20k-mod-id` des Ordners, geschrieben, wenn ein Mod erstellt, importiert oder angeheftet wird; das Android-Crate übersetzt sie in den Ordner, der sie jetzt enthält, ein umbenannter Mod behält also seine Verknüpfung. Der Launcher besitzt die Beschriftung der Verknüpfung, die der Name bleibt, mit dem sie angeheftet wurde. Beim Start deaktiviert die Activity angeheftete Verknüpfungen, deren id kein Ordner mehr hält.

```powershell
adb shell am start -n org.vera20k/org.vera20k.VeraActivity `
  --es org.vera20k.ENTRY "mod:Winter War"
```

Ein leeres Extra, ein unbekanntes Präfix oder ein fehlender Ordner wählt nichts, was dem Start vom einfachen Symbol entspricht.

## Launcher-Symbol

Der Desktop wählt sein Fenstersymbol zur Laufzeit (`src/app/window_icon.rs`): den Retail-Rotstern aus der `GAME.EXE` des Spielers oder VERA's Artwork, wenn das Kästchen VERA Icon der Optionsseite angehakt ist. Ein Launcher-Symbol muss eine ins Paket kompilierte Ressource sein, deshalb trägt Android beides:

- `res/mipmap-*/ic_launcher_vera*.png`: das VERA-Emblem aus dem Logo der macOS-Titelleiste (`src/app/title_bar_logo@2x.png`, dessen linke 40 x 44 Pixel) auf einem ruhigen Radar. Es ist die Vorgabe, weil `[VERA] VeraIcon` nur unter Android standardmäßig an ist, und es ist auch das Symbol der App in den Einstellungen und auf einer angehefteten Mod-Verknüpfung.
- `res/mipmap-*/ic_launcher_retail*.png` aus `.github/release/icon.png`, der Rotstern, den die Release-Pakete bereits mitliefern, den das Abwählen des Kästchens VERA Icon auswählt.

Die erzeugten `ic_launcher_vera*.png`-Dateien und `res/drawable-nodpi/splash_hero.jpg` sind eigenständige VERA20K-Markengrafiken („Alle Rechte vorbehalten“ / All Rights Reserved, nicht unter der GPLv3; siehe [`LEGAL.md`](../../LEGAL.md#vera20k-branding)).

Der Rotstern ist Spielkunst, nicht unsere: Command & Conquer, Red Alert und Yuri's Revenge sind Marken von Electronic Arts Inc., und das Programmsymbol ist der Rotstern von Red Alert 2, Eigentum von Electronic Arts. VERA20k ist mit Electronic Arts weder verbunden noch von ihr unterstützt. `.github/release/README.txt.in` und die Windows-Versionsressource sagen dasselbe für die Release-Pakete.

Jede Dichte hat zudem ein `*_foreground.png` auf der 108-dp-Leinwand des adaptiven Symbols, und `res/mipmap-anydpi-v26/ic_launcher_<name>.xml` paart es mit einem Hintergrund, sodass jede Launcher-Maske das Symbol korrekt zuschneidet. Der Rotstern liegt ganz innerhalb der mittleren 72 dp auf seiner Medianfarbe, die `res/values/ic_launcher_backgrounds.xml` hält. VERA's Symbol hat zwei gezeichnete Ebenen: das Emblem über einem dunklen Halo und das Radar (`ic_launcher_vera_background.png`), das die ganzen 108 dp deckt, damit Bewegungseffekte eines Launchers auch an den Rändern Radar finden.

Die Vordergründe sind die Splash-Symbole ab Android 12: Das Theme jedes Eintrags (`Theme.Vera20k.RetailSplash` / `Theme.Vera20k.VeraSplash`, pro Alias deklariert) nennt sein eigenes, das Startfenster passt also zum angetippten Symbol, und VERA's zeigt das Emblem ohne sein Radar. `Theme.Vera20k`, das Theme, mit dem eine angeheftete Mod-Verknüpfung öffnet, nennt VERA's. Vor Android 12 ist das Startfenster das gemeinsame `splash_background`-Artwork, das beide Einträge nutzen.

Nach einer Änderung am Quellbild oder an der Radarzeichnung des Skripts neu erzeugen:

```powershell
python android/tools/make_launcher_icons.py
```

Das Kästchen VERA Icon der Optionsseite (`[VERA] VeraIcon`) wählt zur Laufzeit zwischen beiden. Ein Launcher-Symbol ist eine kompilierte Ressource, deshalb deklariert das Manifest zwei `activity-alias`-Einträge — `org.vera20k.LauncherVera` (aktiviert) und `org.vera20k.LauncherRetail` —, und `VeraActivity.applyAppIcon` aktiviert den einen und deaktiviert den anderen über `PackageManager` mit `DONT_KILL_APP`. Rust ruft es beim Start und bei jedem Umschalten über `vera20k::util::app_icon` auf, das das Android-Crate in `android_main` einhängt. Ein Alias, den die App nie gesetzt hat, zählt wie im Manifest deklariert, eine frische Installation startet also ohne Umschalten auf VERA's Symbol.

Zwei Verhaltensweisen sind zu erwarten. Erstens **schließt** das Ändern des Kästchens **das Spiel**: Das Deaktivieren des Alias, der die Aufgabe startete, entfernt diese Aufgabe, und ein Prozess kann keine zweite bedienen (winit baut eine einzige Ereignisschleife pro Prozess), die Activity endet also absichtlich, statt einen kopflosen Prozess zu hinterlassen. Das Spiel vom neuen Symbol aus erneut öffnen. Ein automatischer Neustart wurde versucht und verworfen: Er braucht einen Hintergrund-Activity-Start, den Android verweigert, sobald der Prozess nicht mehr im Vordergrund ist. Zweitens übernimmt der Startbildschirm das neue Symbol, wenn der Launcher seine Liste das nächste Mal lädt, und eine vor dem Umschalten angeheftete Verknüpfung behält das Symbol der alten Komponente (angeheftete Verknüpfungen gehören dem Launcher, nicht der App). Der Eintrag im App-Umschalter aktualisiert sich sofort aus der Aufgabenbeschreibung.

<a id="lan-play-on-android"></a>

## LAN-Spiel unter Android

LAN-Spiel zwischen Geräten braucht alles Folgende, und ein fehlendes Teil sieht genau wie ein Discovery-Fehler aus:

- beide Seiten in einem Subnetz und an einem Access Point, mit abgeschalteter Client-Isolation des Access Points;
- beide im selben Band, wenn der Router 2,4 und 5 GHz unterschiedlichen Subnetzen zuordnet;
- die Firewall einer Desktop-Seite lässt UDP 1234 eingehend zu.

Die LAN-Lobby bindet die App an WLAN, solange sie offen ist (`ConnectivityManager.bindProcessToNetwork`, `util::lan_network`), ihre Broadcasts gehen also über WLAN hinaus, auch wenn Mobilfunk aktiv ist oder das WLAN kein Internet hat. Ein WLAN-Wechsel, während die Lobby-Liste zeigt, öffnet die Sockets der Lobby im neuen Netz neu; ein Wechsel während eines Raums oder Matches wartet auf die Lobby.

Zwei weitere Bedingungen kommen vom Spiel:

- **Ein Build, ein Feature-Satz** ([Build-Prüfung](Networking.md#build-check)). Das APK wird mit `--no-default-features` gebaut, eine Desktop-Seite muss es also auch sein. Das Spiel des Hosts erscheint in der Liste, aber der Host lehnt den Beitritt ab: Die Gegenseite sieht Request denied und „VERA20k build or enabled gameplay features differ.".
- **Spielernamen sind die LAN-Identität**, und eine Kollision sieht wie „der andere Spieler existiert nicht" aus. Ein Spieler verwirft Ankündigungen, deren Name seinem eigenen entspricht, zwei Seiten beim Standard `[New Player]` sehen die Spiele der anderen also nie. Der Standardname wiederholt sich in jeder Installation, deshalb hängt die Activity die letzten drei Hex-Ziffern der Android ID an: Eine frische Installation betritt die Lobby als `[New Player]-1A2` (`util::device_identity`), und der Spieler kann sie in der Lobby umbenennen. Die ID überlebt Neuinstallation und das Löschen der App-Daten und ändert sich nur bei einem Werksreset. Jede andere Plattform behält den Standardnamen.

Eine Gegenseite braucht außerdem die Karte des Hosts in der eigenen Kartenbibliothek.

## Bewusste Entscheidungen

- **`GameActivity`, nicht `NativeActivity`.** NativeActivity war der kleinere erste Meilenstein, hat aber kein IME, Texteingabe (Spielername, Chat, Passwörter) war damit unbrauchbar. GameActivity trägt die Texteingabe, die die Chat-Felder der Engine brauchen; `VeraActivity` erweitert sie und lädt `libvera20k_android.so` selbst, da GameActivity keine `android.app.lib_name`-Metadaten hat. Ihr Build-Zeit-Kleber muss zur Version des `androidx.games:games-activity`-AAR passen (hier 2.0.2).
- **Nur Vulkan.** Das Manifest verlangt `android.hardware.vulkan.level 0`; reine GLES-Geräte können nicht installieren. Ob der vorhandene `webgl`-Fallback zu einer Laufzeit-Fähigkeitsprüfung portiert wird, ist P4s Entscheidung.
- **`configChanges` deckt alles ab, was winit behandelt**, Rotation und Splitscreen kommen also als Größenänderung an, nicht als Neuaufbau der Activity. Eine zweite Activity im selben Prozess kann nicht funktionieren — winit baut eine Ereignisschleife pro Prozess —, deshalb beendet `android_main` den Prozess, statt die neue Activity auf ihrem Splash zu lassen.
- **Ein Dienst, keine Activity, für Kartenbilder.** Der versteckte Lauf braucht eine lebende GPU und die Asset-Pipeline der Engine, kann also keine nackte ausführbare Datei sein. Eine Activity würde das Spiel währenddessen pausieren; ein Dienst nicht, und der Lauf rendert offscreen (`PlatformWindow::headless`, `GpuContext::new_offscreen`), statt ein Fenster zu brauchen. Der Prozess lädt seine eigene Bibliothek, den Client ohne die Shell-Features, die er nie nutzt, und die Menüs sprechen mit ihm über eine Datei statt ein Intent-Extra.
- **System-Auswahlen.** Der Importer liest nur den Baum oder die ZIP, die der Spieler wählt, und schreibt nur in app-privaten Speicher. Er braucht keine All-Files-Berechtigung.
- **Import vor dem Wechsel der Installationen.** Jede Kopie geht in ein neues app-privates Verzeichnis. Nur eine erfolgreiche Kopie aktualisiert den Spielpfad über den Rust-Konfigurations-Owner und bewahrt andere Einstellungen sowie die vorige Installation. Ein Abbruch wartet, bis der Worker stoppt und aufräumt, bevor ein weiterer Versuch starten kann. Das Aufräumen, das ein getöteter Prozess versäumt, geschieht beim nächsten Import, nicht beim Start: Ein Sweep beim Start müsste die Importzulassung halten, und ein währenddessen begonnener Import würde nicht starten.

Die Import-Regressionstests in der Android-Shell mit `./android/gradlew -p android :vera-activity:testDebugUnitTest` ausführen (unter Windows `android\gradlew.bat -p android :vera-activity:testDebugUnitTest`).

## Was noch offen ist

1. **Release-Validierung.** Das Rezept nutzt `--profile shipping` und strippt Symbole, doch die früheren Geräteergebnisse des Beitragenden stammten von einem Debug-APK. Den aktuellen Code neu bauen, ELF/APK-Ausrichtung und Signatur prüfen und die Gerätetests wiederholen, bevor es als Release gilt.
2. **Live-Importfortschritt.** Der Dialog zeigt den Schritt der Kopie und den Ordner, in dem sie landete, und die Kopie lehnt einen Ordner ohne `ra2md.mix`/`ra2.mix` ab, bevor sie irgendetwas anfasst (eine ZIP nach dem Entpacken, vor dem Veröffentlichen). Doch der Byte-Zähler ist verdrahtet und ungeübt: Die Kopie meldet alle 16 MB, und die Karte rendert `Copying: N MB` nur, wenn zwischen zwei Meldungen ein Frame zeichnet, was eine schnelle lokale Kopie ganz überspringen kann.
3. **ZIP-Import auf einem Gerät.** Die Eintragspfade von Choose ZIP, die Archivprüfung und der Spielordner haben JVM-Tests, aber der Weg lief noch nicht auf einem Gerät, weder aus lokalem Speicher noch von Google Drive. Ob Drive ein Laden stoppt, wenn Cancel signalisiert, ist ungetestet.
4. **Hochformat, nicht Querformat.** Das Manifest verlangt `sensorLandscape`, aber Android 16 ignoriert die Manifest-Ausrichtung auf großen Bildschirmen: Die Oberfläche kam im Hochformat mit 2400x3392 hoch (Log unten). Rotation und ein hochformatfähiges Layout sind P4/P6-Arbeit, kein Manifest-Fix.
5. **Keine Fehlerfläche auf dem Gerät.** `system_dialog` hat keinen Android-Zweig, ein fataler Startfehler ist hier also nur in `files/logs/ra2.log` sichtbar. Ein `Toast`/`AlertDialog` über JNI ist noch offen.
6. **Ein Prozess, ein Spiel.** Das Beenden aus dem Menü beendet den Prozess absichtlich: winit kann keine zweite Ereignisschleife bauen, ein gecachter Prozess würde dem nächsten Tippen des Launchers also nichts als einen Splash bieten. Ein künftiges Multi-Activity-Design müsste den Einstieg um diese Einschränkung herum neu arbeiten. Der `:mappic`-Helfer ist die eine Ausnahme: Er ist absichtlich ein eigener Prozess und endet nach einem Bild.

## Vom Beitragenden gemeldete Ergebnisse vor den Review-Korrekturen

Dies sind die Ergebnisse des ursprünglichen Beitragenden, als historischer Kontext erhalten. Sie wurden für den aktuellen Code nicht unabhängig reproduziert.

- `cargo check -p vera20k -p vera20k-core -p vera20k-android` (Host): besteht.
- `cargo ndk -t arm64-v8a --platform 26 ... build` linkt `libvera20k_android.so`: ELF64 AArch64, `android_main` exportiert, alle LOAD-Segmente auf 0x4000 ausgerichtet, NDK r28 erfüllt also bereits die 16-KB-Seiten von Android 15.
- `gradlew :app:assembleDebug` erzeugt ein installierbares APK: `org.vera20k`, versionCode 207, versionName 0.2.7 (aus `Cargo.toml` gelesen), minSdk 26, targetSdk 36, native-code `arm64-v8a`. `zipalign -c -P 16` meldet die gepackte `.so` auf 16384-Byte-Ausrichtung, und `apksigner verify` besteht.
- **Auf Hardware** (OnePlus/OPPO OPD2413, Android 16, API 36, Adreno 830): `adb install` plus Start erreicht `Initialization complete` mit `Vulkan`-Adapter `Adreno (TM) 830`, Oberfläche `3392x2400 Rgba8UnormSrgb`, AAudio mit 512 Frames/44100 Hz, und das Log unter `/data/user/0/org.vera20k/files/logs/ra2.log` — Datenverzeichnis, Einstellungen, Logging, Vulkan und Audio funktionieren unter Android also.
- **Der Vorspann spielt, und Berührung überspringt ihn.** Ein Tippen während des Films protokolliert `Touch skipped the movie` und landet auf der Shell (`Loaded ra2ts_l.bik for main menu`, Musik `Drok`), die zeichnet.
- **Das Fenster trägt `KEEP_SCREEN_ON`** für die Lebensdauer des Prozesses, der Film hält den Bildschirm also ohne synthetische Eingabe.
- **Verlassen und Zurückkehren funktioniert in beide Richtungen**: Bildschirm aus, dann wecken, sowie HOME, dann Wiedereintritt, protokollieren beide `Application resumed — surface rebuilt` und zeichnen das Menü erneut; Beenden aus dem Menü und dann Tippen aufs Symbol ist ein Kaltstart.
- **Ein erfolgreicher Import wurde geübt.** Ohne Installation bietet die Karte Import Game Files; Choose Folder öffnet die Systemauswahl, der gewählte Baum wird nach `files/ra2` kopiert, `files/VERA.INI` wird geschrieben, die Karte nennt diese Kopie (`Game files: /data/user/0/org.vera20k/files/ra2`), und der nächste Start spielt. Ein Ordner ohne `ra2md.mix`/`ra2.mix` wurde vor dem Kopieren abgelehnt. Fehlgeschlagene und abgebrochene Kopien brauchen Gerätetests mit dem aktualisierten Importablauf.
- Die native Seite mit `--profile fast` (oder `shipping`) bauen für alles, was auf dem Gerät läuft: Das Profil `dev` ist so langsam, dass der Vorspann den Hauptthread aushungert und Android die App wegen ANR tötet.
- Verwendete Toolchain: cmdline-tools 23.0, platforms/android-36, build-tools 36.1.0, NDK 28.2.13676358, AGP 8.11.1, Gradle 8.13, JDK 19.

## Eingabestift

`VeraActivity` schickt Eingabestift- und Radierereignisse über `StylusInput.kt` an dieselbe JNI-Brücke wie eine Hardware-Maus; winits Android-Backend würde sie als einfache Berührungen lesen und Druck, Hover und Tasten verwerfen. Im Match wird eine Berührung mit normalisiertem `AXIS_PRESSURE` ab `0.25`, sobald sie sich 4 px bewegt, zu einem Auswahlrahmen-Zug, ein leichter Tipp klickt beim Loslassen, und ein schwerer, still gehaltener Druck übergibt an den 400-ms-Langdruck des Touch-Mappers, der per Rechtsklick die Auswahl aufhebt. Der Schwellwert wird gelesen, während die Kraft aufgebaut wird, nicht nur beim ersten Sample: Die Spitze eines Wacom Intuos Pro meldet bei `ACTION_DOWN` 0,02–0,2 und überschreitet 0,25 auf den folgenden Bewegungen, und ihr Zug beginnt trotzdem. Eine Seitentaste des Stifts schwenkt die Kamera wie zwei Finger.

Die Standardbits `BUTTON_STYLUS_PRIMARY`/`SECONDARY` funktionieren, wie AOSP sie meldet. ColorOS-Stifte (OPPO/OnePlus/Realme) melden die Seitentaste als Radimpuls von ihrem eigenen Mausgerät, und ihr Doppelklick ist der Hersteller-Broadcast `com.oplus.ipemanager.action.PENCIL_DOUBLE_CLICK` statt einer MotionEvent-Taste; solche Impulse verriegeln die nächste Berührung als Schwenk. Das Modul ist `src/app/input/android_stylus.rs`; `android_mouse.rs` behält die Maus- und Touchpad-Übersetzung.

## Zurück-Taste

BACK geht immer ans Spiel; die Activity beendet damit nie die Aufgabe. Ein Match nimmt sie als Escape-Taste: Sie öffnet das Pausenmenü und ist das Escape des Abspanns, wo dieser Bildschirm steht. Eine Shell-Seite nimmt sie als eigenes Zurück der Seite — die letzte Zeile der Seitenleiste. Das Hauptmenü öffnet die Bestätigung von Exit, eine Messagebox antwortet mit Cancel, eine Punkte-Seite verlässt wie ihre Continue-Schaltfläche (Kampagnen-, Gefechts- und Ergebniskarten-Seiten gleichermaßen). Das Koop-Ergebnis nimmt das Quit seiner Seitenleiste, die Unterseiten der Launcher-Optionen kehren zuerst zur Hauptoptionsseite zurück, die Spieloptionen eines Netzwerkraums nehmen ihr Cancel, und ihre Seite More Options kehrt zur Hauptoptionsseite zurück. Das Back der WOL-Lobby stuft die Chat-Ansicht zu den Spielen und die Spiele zur Willkommensseite zurück; der Prüfdialog von Start Game bricht den Start ab, und ein Film oder der Abspann nehmen ihr Escape. Ein Druck gehört dem eigenen Frame, nichts trägt in eine andere Seite.

`VeraActivity` fragt `nativeBackPressed()` aus einem `OnBackPressedCallback` ab: `app::input::android_back` reiht einen Druck für den nächsten Frame ein, und die Frame-Pumpe leitet ihn weiter (`App::android_back` in `src/app/handler.rs`): zuerst die Boxen (`App::android_back_cancel_dialog`), die eigene Messagebox der Shell, die Escape-Kante im Match (`App::android_back_in_game`), dann das Zurück der Seite (`App::android_back_page`). Das Manifest setzt `enableOnBackInvokedCallback`, derselbe Callback bedient also die prädiktive Zurück-Geste ab Android 13. Mit abgeschalteter Einstellung (侧滑跟手动画) schickt das System stattdessen eine `KEYCODE_BACK`-Taste, die `dispatchKeyEvent` selbst beantwortet: Sonst würde die Oberfläche von GameActivity sie verbrauchen, bevor `onBackPressed` liefe, und BACK täte gar nichts. Im Match hält die Activity die Randgesten des Systems von der Spieloberfläche fern (`nativeInMatch`), eine Handfläche oder ein Stiftstrich entlang eines Rands kann das Match also nicht verlassen; Menüs behalten die Geste.

Im Match ist ein BACK, den Maus, Stift oder Touchpad erzeugen, die eigene Taste dieses Geräts, keine Navigation: Android erhebt eine für den Rechtsklick einer Maus, und die Pointer-Brücke hat die Taste bereits behandelt, `dispatchKeyEvent` verwirft sie also, statt das Pausenmenü zu öffnen. In einem Menü ist sie wie jedes andere BACK das Zurück der Seite, die Zurück-Taste einer Maus verlässt die Seite also weiterhin.

## Chat per Berührung

Mit eingeschalteten [Touch Controls](#touch-controls) **Chat** antippen, eine Zeile tippen und **Send** antippen. Ohne sie öffnet ein langer Druck auf der Nachrichtenzeile deren Eingabefeld, und ein Tippen auf die Zeile sendet. Der Text dieses Eingabefelds kommt über `util::android_ime` von der Eingabemethode der Plattform: Das Android-Backend von winit 0.30 liefert kein `WindowEvent::Ime`, die Brücke liest also jeden Frame den Textzustand der Plattform, füllt ihn aus dem fokussierten Eingabefeld und gibt seine Änderungen an den eigenen Eingabepfad jenes Bildschirms. Eine offene Komposition zeichnet die GUI-Bibliothek: `GuiStyle::ime` (Vorgabe `true`) zeichnet sie für das fokussierte `Edit` der Seite, was die Suchzeile des Choosers und den Chat des Setup-Raums abdeckt. Nur die Nachrichtenzeile im Spiel, das eine Eingabefeld außerhalb der GUI-Bäume, zeichnet noch selbst. Das `ImeEvent` der Bibliothek (`Preedit`/`Commit`/`Enabled`, `focus_rect`) ist spezifiziert, aber noch nicht von der Engine genutzt, und ersetzt dies, sobald sein Owner es verdrahtet.

Die Eingabefelder gehören der GUI-Bibliothek (`crates/gui/`, `docs/en/gui-library-api.md`): Jede Shell-Seite hält ihre `Edit`-Knoten in einem `vera20k_gui`-Baum — der eine `DialogController` der Shell, der eigene Baum der WOL-Lobby, die Setups-Seite und der Browser gespeicherter Seeds sowie die Browser gespeicherter Spiele —. Die Brücke fragt also den Baum, den die aktuelle Seite besitzt, nach ihrem fokussierten Eingabefeld und nimmt daraus den Text und das Caret, um den Puffer der Plattform zu füllen, das Rechteck des Knotens für das Kandidatenfenster und `Prop::Password` für das Passwort-Flag der Eingabemethode. Der fertige Text und jedes Backspace gehen über die eigene Tasteneingabe jenes Bildschirms zurück (`WolCall::Key`, `LanInput::Press`, `SetupInput::Press`, `choose_map_search_text`, die der Browser gespeicherter Spiele), den Weg, den ein getipptes Zeichen auf dem Desktop nimmt. Kein Bildschirm hält eigenen IME-Zustand; die Nachrichtenzeile im Spiel ist das eine Eingabefeld außerhalb der GUI-Bäume und behält die Brücke, die sie immer hatte.

Die Tastatur kommt für das Eingabefeld hoch, das der Spieler angetippt hat. Ein Druck, der auf einem GUI-`Edit` landet, bewaffnet es (`util::android_ime::arm`, aufgezeichnet vom Dialogcontroller der Shell), weil die Seiten ihren Eingabefeldern beim Öffnen den Fokus geben: Ohne den Tippen würde das Betreten der LAN-Lobby, des Setup-Raums oder von Choose Map die Tastatur über die Seite legen. WOL-Lobby und die Abfragen für Speichernamen fordern sie ohne Tippen an.

Die Brücke hält den Kompositionsbereich der Eingabemethode von diesen Commits zurück und zeichnet ihn in der IME-Farbe, ein Pinyin-Lauf erreicht das Spiel also erst, wenn er committet ist. Die Passwortfelder melden sich selbst (`TYPE_TEXT_VARIATION_PASSWORD`), das Wörterbuch der Tastatur lernt sie also nie, und die Namensfelder sind rein byteweise (`0x4D1(1)`): `ui::lan_shell::name_input` verwirft jedes Zeichen über `0x7F` — dieselbe Regel, die VERA's Kontenformulare anwenden, und was der eigene Filter des nativen Eingabefelds mit Einheiten ab `0x100` tut —. `app::shell_lan` wendet sie jeden Frame innerhalb seines 16-Byte-Limits erneut auf den Knoten an, ein chinesischer Name kann die Einzelbyte-Zeile der Namensliste also auf keinem Weg erreichen, auf dem der Text ankam.

Wenn ein Eingabefeld Eingaben ablehnt, schickt das Spiel seinen akzeptierten Text und das Caret nach dem Ende der Komposition an die Tastatur zurück. Chat kann Ergänzungszeichen behalten, einschließlich Emoji. Android zählt das Caret in UTF-16-Einheiten.

Die Engine braucht einen 8-MiB-Stack auf dem Spiel-Thread des Klebers; `android/lib_main/build.rs` linkt `-Wl,--wrap=pthread_create`, und der Wrapper hebt einen kleineren angeforderten Stack auf 8 MiB (`util::thread_stack::android_stack`). Er senkt nie einen: Ein Thread, der mehr verlangte, behält es, und ein Aufrufer, der seinen eigenen Stack mitbrachte (`pthread_attr_setstack`), bleibt unberührt. `android-activity` bleibt die crates.io-Version 0.6.0.

### Sendetasten auf den LAN-Bildschirmen

LAN-Lobby und -Raum zeigen auf Desktop und Android eine Sendetaste. Beide setzen VERA's Taste dorthin, wo die Emote-Taste des Online-Raums sitzt, und nutzen deren eigene quadratische Kunst: den freigegebenen Frame von `atlas.wol_emote_images()` (`wodact.pcx`, der Pfad `Picture::Emote`), 26 x 23 Autorenpixel, sechs Autorenpixel rechts der Box und eines darüber. Ein Tippen sendet über den eigenen `Enter`-Pfad des Bildschirms (`LanInput::Press`, `SetupInput::Press`), Chat, Längenbegrenzung und Präfix verhalten sich also wie getippter Text. Der Online-Raum behält seine native Emote-Taste. Die LAN-Taste ist host-gezeichnet statt ein GUI-Knoten, sie braucht deshalb `!leaving`, sonst hängt sie über dem Slide der nächsten Seite, und sie beantwortet den Hinweis der Emote-Taste (`STT:EmoteButton`) in der Statuszeile, solange der Zeiger auf ihr liegt.

Die Chatbox des Raums übernimmt die gemessene Geometrie des Online-Raums: Ihre Breite ist die des Chatlogs minus Taste und sechs Pixel Abstand, und ihre Zeile bleibt, wo die Vorlage sie setzt. Die Zeile der LAN-Lobby rückt auf denselben Abstand, fünf Autorenpixel unter ihrem Log, und die Taste folgt der Zeile.

### Display-Aussparung und abgerundete Ecken

Das Schlachtfeld füllt unter Android das Fenster, die Aussparung und der Eckbogen des Bildschirms decken also oben links, was das Spiel dort zeichnet. `VeraActivity` zeichnet das sichere Inset der Aussparung und den Radius der abgerundeten Ecke oben links in `updateDisplayInsets` auf; das Android-Crate liest sie über JNI (`android/lib_main/src/lib.rs::display_insets`), `util::display_insets::get` gibt sie in Bildschirmpixeln zurück, und `frame_offset` rechnet sie über Fenster- und Rendergröße in Render-Frame-Einheiten um. Die Nachrichtenzeile rückt entsprechend ein, das Performance-Panel im Match beginnt auf der Zeile der Nachrichtenzeile (sein x ist schlachtfeldlokal, skaliert also mit dem Zoom), und das Panel der Menü- und Ladebildschirme nutzt den Shell-Maßstab plus dieselben Insets, damit ein Panel an beiden Stellen gleich groß liest. Überall sonst bleiben die Hooks nicht installiert und die Insets null.

Mit ausgeschalteten Touch Controls ist ein langer Druck anderswo auf dem Schlachtfeld der Rechtsklick des Touch-Mappers (`app::input::touch`, 400 ms), er bricht also ab, was ein Rechtsklick abbricht — einschließlich einer ausstehenden Platzierung. Über der Nachrichtenzeile öffnet der lange Druck stattdessen den Chat, und in einem Offline-Gefecht öffnet er ihn als `ChatTarget::Skirmish`, das die einfache Enter-Taste wählt, was eine ausstehende `/…`-Spawn-Gruppe abbricht (`docs/en/skirmish-cheats.md`). Ein Tippen auf die Zeile sendet, wie Enter es tut.

Restpunkte:

- Der Berührungseinstieg ist nur Android. Der Browser-Build nimmt Text bereits über seine versteckte Textarea (`web::ime`) von der Plattform, aber in einem Touch-Browser lässt sich der Chat im Spiel nicht öffnen: Er braucht weiterhin die Enter-Taste. Den Einstieg plattformneutral zu machen (Android und wasm) ist im lokalen Plan als separate Änderung festgehalten.
- Auffindbarkeit: Der lange Druck ist unsichtbar, deshalb schreibt das erste Netzwerk-Match eines Profils eine Zeile in die Nachrichtenzeile (`VERA:TouchToChat`, nach fünf Sekunden, weiß, ohne Präfix, nach zehn Sekunden weg) und verbraucht `[Android] ChatHint=no` so, wie `[Intro] Play` verbraucht wird (`app::persistence::chat_hint`, pro Profil). Ein Versuch pro Match, dann eine Stunde Pause (`match_state.input.chat_hint_due`); Offline-Matches und Matches mit Touch Controls (die eine Chat-Schaltfläche haben) lösen ihn nie aus, und spätere Matches bleiben still bis zu einer frischen Installation. Der Schlüssel ist in jeder mitgelieferten Sprachdatei übersetzt.
- Die Bildschirmtastatur wird nicht aus dem Weg gehalten. Auf einem Telefon deckt sie das bearbeitete Feld des Online-Logins, und die Punkte der Passwortbox sind das, was der Spieler nicht sieht; der Text erreicht das Spiel trotzdem, weil die Brücke den Puffer der Plattform liest, nicht den Bildschirm. `android-activity` meldet die IME-Höhe über `MainEvent::InsetsChanged`, das winit verwirft, eine Seite über die Tastatur zu heben ist also eine separate Änderung (IME-Insets).
- Hängt ein Tablet an einer externen Tastatur, expandiert ColorOS' sichere Eingabe bei einem Tippen, während derselbe Build auf einem Telefon die gewöhnliche vollbreite sichere Tastatur zeigt. Das ist das Großbildschirmverhalten der Eingabemethode für ein Passwortfeld, nicht die Editor-Info der App, es bleibt also so; zeigt eine andere Eingabemethode auf dem Tablet eine vollbreite sichere Tastatur, kann dieser Restpunkt entfallen.

<a id="touch-controls"></a>

## Touch Controls

Das Kästchen **Touch Controls** der Optionsseite (`[VERA] TouchControls=` in `VERA.INI`, standardmäßig an; Seite Controls oder die VERA20k-Liste unter Extensions) spielt Schlachten mit Berührungstasten statt Seitenleiste und Kommandoleiste. Das Spiel liest das Kästchen zu Beginn jeder Schlacht (`loading::transitions::install_world_presentation` ruft `touch_hud::set_enabled`), eine während einer Schlacht gemachte Änderung gilt also ab der nächsten. Aus bleiben Schlachten bei der originalen Seitenleiste und Kommandoleiste und beim Touch-Mapper oben. Das Overlay ist `TouchHud.kt` über der Activity; was es zeigt und was seine Tasten tun, ist das Touch-HUD des Browsers (`app::mobile_hud`, [wasm.md](../en/wasm.md#touch-hud-experiment)).

Mit ihm füllt das Schlachtfeld das Fenster, und das Radar schwebt in der Ecke. **Build** antippen, um die Produktionslade zu öffnen oder zu schließen. Eine Karte antippen, um sie einzuplanen, oder halten, um zu pausieren oder abzubrechen wie mit einem Rechtsklick. Ist ein Gebäude oder eine Superwaffe bereit, die gewünschte Stelle antippen und dann **Confirm**. Während ein Gebäude platziert oder eine Superwaffe anvisiert wird, folgt die Zeile Confirm/Cancel dem Ziel, statt unten zu bleiben: Sie sitzt über dem SHP des Ziels (bei einer Superwaffe über dem Symbol ihres Zielcursors), ihre Höhe stammt von der Oberkante dieses SHP, und sie weicht der Minikarte, den Ecktasten und dem Ziel selbst aus. Die Engine veröffentlicht das Rechteck als `aimAt` im Zustand des Overlays, alle 40 ms während des Zielens, und das Overlay fragt alle 33 ms ab, damit ein schnelles Ziehen mitkommt; ohne Zielrechteck bleibt die Zeile unten in der Mitte.

Mit einem Finger über das Schlachtfeld ziehen, um einen Rahmen auszuwählen, auf eine eigene Einheit doppeltippen, um die sichtbaren Einheiten ihres Typs auszuwählen, oder eine Einheit halten, um sie zu inspizieren. Mit zwei Fingern ziehen bewegt die Karte, Zusammenziehen zoomt; das Zusammenziehen zoomt unabhängig davon, ob Mouse Wheel Zoom an ist. Der Stick unten links bewegt die Kamera ebenfalls, ohne die Auswahl zu ändern. Ist **Kamerastick** aus, verschiebt ein Finger die Karte, und Halten auf freiem Boden beginnt den Auswahlrahmen. Mit zwei Fingern tippen löst einen Rechtsklick aus: Er hebt die Auswahl auf oder erteilt bei eingeschalteten **Rechtsklick-Befehlen** den Befehl. Das Platzieren eines Gebäudes oder Zielen einer Superwaffe bricht er nicht ab. **Teams** öffnen: eine Teamnummer halten, um die aktuelle Auswahl zuzuweisen, dann tippen, um sie zurückzurufen.

**Orders** bietet Angriffsbewegung, erzwungenes Feuer und die übrigen Tastaturbefehle; Angriffsbewegung oder erzwungenes Feuer halten, um es bereit zu lassen. Die Symbole **Base** oder **Alert** antippen, um die Karte zu zentrieren. Die Touch-Steuerung tritt für das Menü im Spiel zur Seite, Maus und Eingabestift behalten weiterhin ihre bestehende Schlachtfeld-Eingabe.

Auf breiten Bildschirmen (`smallestScreenWidthDp >= 600`, bei Foldables und Split-Screen dynamisch neu ausgewertet) erhält die Kategorieleiste links einen Ziehgriff (`⋮⋮`, `DockLayout.kt`): 250 ms halten zieht die Leiste am Mittelpunkt des Griffs, und Loslassen in der oberen oder unteren Hälfte rastet sie unter der oberen Zeile oder wieder unten rechts ein (gespeichert in `SharedPreferences`); die Produktionslade rückt unter eine oben angedockte Leiste. Telefone behalten die untere Leiste und blenden den Griff aus; Beobachter-, Replay- und Live-Zuschauermodus blenden ihn ebenfalls aus, und Zielen, Menüs oder abgebrochene Gesten beenden einen Zug. Ab API 31 fragt `TouchHud.kt` neben `displayCutout` auch `WindowInsets.getRoundedCorner` ab: Breite Bildschirme halten alle vier Ecken frei, während Telefone die vertikalen Insets auf die Aussparung beschränken, damit Eckradien keine Zeilen der Lade fressen. Nach dem Layout meldet das Overlay seine offene `drawer`-, `dock`- und vollständige `safe`-Fläche als Fensteranteile (`{"c":"drawer"}`, `{"c":"dock"}`, `{"c":"safe"}`, auch durch Menü- und Replay-Filter hindurch akzeptiert und beim Ausschalten der Touch Controls geleert), sodass `app::presentation::super_timers` Superwaffen-Timer links von einer offenen Lade, über einer unteren Leiste oder unten rechts im sicheren Bereich unterhalb einer oben angedockten Leiste hält; Overlays ohne Rechteckmeldungen (wie das Browser-Touch-HUD) fallen auf 52 dp unteren Abstand zurück, und die Faltgrenzen kompakter Timer bleiben plattformübergreifend unverändert.

Obere Zeile, Kategorieleiste sowie die Tasten **Base** und **Alert** verwenden 44-dp-Vektorsymbole aus Material Symbols, während die Produktions-Tabs der Build-Lade gefüllte 44-dp-Vektorsymbole im RA2-Stil nutzen (`ic_hud_*.xml`); alle werden in der aktiven Fraktionspalette eingefärbt und behalten lokalisierte Beschreibungen (`contentDescription` und `tooltipText`). Guthaben und Energie sitzen in getrennten Symbolblöcken (`ic_hud_money` für Alliierte, `ic_hud_ruble` für Sowjets und Yuri, mit gebietsschemaabhängig formatiertem Guthaben; `ic_hud_power` mit `out / drain`, bei Energiemangel in Warnfarbe), und **Repair** sowie **Sell** liegen auf der Kategorieleiste neben den Kategorie-Schaltern. Im Replay- und Live-Zuschauermodus (`"replay"` / `"watching"`) werden **Chat**, Kategorieleiste und Lade ausgeblendet, die **Menu**-Taste oben rechts wechselt auf das Schließen-Symbol (`ic_hud_close`), und nur `Menu`, `CloseInfo`, `Pan`, `Base`, `Event` sowie Layout-Rechteckmeldungen passieren den Befehlsfilter; ein Tippen auf **Close** stellt eine `LeaveRequest` (`Replay` oder `Watching`) in `app::mobile_hud` ein, die `frame.rs` abholt, um zu den Replays zurückzukehren (`ReturnToReplays`) oder das Live-Zuschauen zu beenden (`keep_running_for_exit`).

Ist ein Gebäude, eine Verteidigung oder eine betriebsbereite Superwaffe bereit zum Platzieren oder Auslösen, veröffentlicht `app::mobile_hud` `"factoryReady"` und `"superReady"`, und `TouchHud.kt` lässt das zugehörige Steuerelement in einem festen 1,33-s-Zyklus (665 ms aktiv, 665 ms inaktiv, über `SystemClock.uptimeMillis()` unabhängig von der Simulationsgeschwindigkeit) zwischen `PanelColor` und `ActiveColor` blinken. Bei geschlossener Lade blinkt die Build- (`ic_hud_factory`) bzw. Powers-Taste (`ic_hud_powers`) in der Leiste; bei geöffneter Build-Lade blinkt die Hintergrundbox einer bereiten Gebäude- oder Verteidigungszeile oder der inaktive Tab, der sie enthält; bei geöffneter Powers-Lade blinkt jede bereite Superwaffen-Zeile.

| Bereich | Drawable | Funktion |
|---|---|---|
| Obere Zeile | `ic_hud_money.xml` | Guthaben-Anzeige der Alliierten (gebietsschemaabhängig formatiert). |
| Obere Zeile | `ic_hud_ruble.xml` | Guthaben-Anzeige der Sowjets und Yuris (gebietsschemaabhängig formatiert). |
| Obere Zeile | `ic_hud_power.xml` | Energie-Anzeige (`out / drain`, Warnfarbe bei Energiemangel; ohne Energiedaten ausgeblendet). |
| Obere Zeile | `ic_hud_chat.xml` | Öffnet den Chat-Dialog im Match (im Replay und beim Live-Zuschauen ausgeblendet). |
| Obere Zeile | `ic_hud_menu.xml` | Öffnet im normalen Match das Pausenmenü (`{"c":"menu"}`). |
| Obere Zeile | `ic_hud_close.xml` | Ersetzt `ic_hud_menu.xml` im Replay und beim Live-Zuschauen, um zu den Replays zurückzukehren bzw. das Zuschauen zu beenden. |
| Kartenwerkzeuge | `ic_hud_base.xml` | Zentriert die Kamera auf die eigene Basis (`{"c":"base"}`). |
| Kartenwerkzeuge | `ic_hud_alert.xml` | Zentriert die Kamera auf den letzten Radaralarm (`{"c":"event"}`); nur sichtbar, solange der Alarm besteht. |
| Kategorieleiste | `ic_hud_repair.xml` | Schaltet den Gebäudereparatur-Modus um (`{"c":"repair"}`, im aktiven Zustand hervorgehoben). |
| Kategorieleiste | `ic_hud_sell.xml` | Schaltet den Gebäudeverkaufs-Modus um (`{"c":"sell"}`, im aktiven Zustand hervorgehoben). |
| Kategorieleiste | `ic_hud_factory.xml` | Öffnet/schließt die **Build**-Produktionslade; blinkt bei geschlossener Lade, sobald ein Gebäude oder eine Verteidigung bereit ist. |
| Kategorieleiste | `ic_hud_orders.xml` | Öffnet/schließt die **Orders**-Lade (Angriffsbewegung, erzwungenes Feuer, Einheitenbefehle, Reparatur/Verkauf und Gebäudeaktionen). |
| Kategorieleiste | `ic_hud_teams.xml` | Öffnet/schließt die **Teams**-Lade (halten zum Zuweisen von Team 1–5, tippen zum Abrufen). |
| Kategorieleiste | `ic_hud_units.xml` | Öffnet/schließt die **Units**-Lade (Auswahlübersicht, Kampfeinheiten nach Klasse auswählen, Auswahl aufheben). |
| Kategorieleiste | `ic_hud_powers.xml` | Öffnet/schließt bei vorhandenen Superwaffen die **Powers**-Lade; blinkt bei geschlossener Lade, sobald eine Superwaffe bereit ist. |
| Bau-Tabs | `ic_hud_structures.xml` | Wählt den Gebäude-Tab (`tab: 0`); blinkt im inaktiven Zustand bei einem bereiten Gebäude. |
| Bau-Tabs | `ic_hud_defences.xml` | Wählt den Verteidigungs-Tab (`tab: 1`); blinkt im inaktiven Zustand bei einer bereiten Verteidigung. |
| Bau-Tabs | `ic_hud_infantry.xml` | Wählt den Infanterie-Tab (`tab: 2`). |
| Bau-Tabs | `ic_hud_vehicles.xml` | Wählt den Fahrzeug-Tab (`tab: 3`; umfasst im 4-Tab-Modus auch Luft- und Marineeinheiten, im 6-Tab-Modus nur Fahrzeuge). |
| Bau-Tabs | `ic_hud_aircraft.xml` | Wählt den Flugzeug-Tab (`tab: 4`, im 6-Tab-Modus sichtbar). |
| Bau-Tabs | `ic_hud_naval.xml` | Wählt den Marine-Tab (`tab: 5`, im 6-Tab-Modus sichtbar). |

`DrawerWidth.kt` (`drawerWidthPx`) bemisst die Breite der Lade nach dem breitesten bisher im Match gezeigten Zeilentitel oder Detailtext, begrenzt durch mindestens 184 dp im 4-Tab-Modus (vier 44-dp-Symbol-Tabs plus Innenabstand) bzw. 272 dp im experimentellen 6-Tab-Modus (`[VERA] ExperimentalMaster=` + `[VERA] SidebarSixTabs=`, womit die Build-Lade live zwischen 4 und 6 Tabs wechselt) und eine weiche Obergrenze von 240 dp, skaliert mit `fontScale` und auf die verfügbare sichere Breite gekappt. Auf derselben Experimental-Seite belässt **Kompakte Nicht-Bau-Laden (6 Tabs)** (`[VERA] TouchHudCompactDrawers=`, standardmäßig an) die Laden Orders, Teams, Units und Powers auf den 4-Tab-Breitenregeln (184 dp Minimum / 240 dp weiche Obergrenze mit eigener monotoner Messung), während Abwählen alle Laden einheitlich auf 6-Tab-Breite hält. Die Breite wächst monoton, sodass Blättern oder das Freischalten neuer Einträge die Lade nie schmaler springen lässt, und wird bei Match-Start, Konfigurations-, Tab-Anzahl-/Kompakt- oder Sprachwechsel zurückgesetzt; lange Zeilentitel brechen auf bis zu zwei Zeilen mit ausgewogenem Umbruch und normaler Silbentrennung um, statt die Obergrenze zu überschreiten. Alle 49 Zeichenketten des Touch-HUD (`touch_hud.xml`) liegen in 13 Sprachen vor (`en`, `zh-CN`, `zh-TW`, `de`, `es`, `pt-BR`, `ru`, `ko`, `sv`, `tr`, `ar`, `th`, `vi`). Da die Spielsprache vom Android-Systemgebietsschema abweichen und zur Laufzeit wechseln kann, veröffentlicht `app::mobile_hud` `"lang"` (`i18n::selected_language()`), und `TouchHud.kt` erzeugt daraus einen lokalisierten `Context` (`createConfigurationContext`), um `layoutDirection` (RTL für Arabisch), alle Beschriftungen, Symbolbeschreibungen, das Label des Kamera-Sticks, den Chat-Dialog, die Zahlenformatierung des Guthabens und die Ladenbreite ohne Neustart zu aktualisieren. Unter Android speichert eine Sprachwahl in den Launcher-Optionen das Optionsprofil sofort auf Platte (`persist_options_profile`), während Seitentitel der Shell, zwischengespeicherte Optionsbeschriftungen, Sprachauswahlen sowie die Beschriftungen für Spielgeschwindigkeit und Ton im Spiel live mitziehen (und Zurück/Escape zuerst ein geöffnetes Dropdown der Launcher-Optionen schließt).

Restpunkte:

- Die Tasten Beacon, Planungsmodus und Cheer der Kommandoleiste haben keine Berührungstaste: Mit Touch Controls brauchen sie eine Tastatur.
- Während ein Finger den Kamera-Stick hält, tut ein zweiter Finger auf dem Schlachtfeld nichts: Das Fenster gibt eine Berührung der Ansicht, auf der ihr erster Finger landete, damit ein Zusammenziehen beide Finger behält.

## Stolperfallen beim lokalen Windows-Build

- Cargo aus einer Developer PowerShell ausführen. Ohne `INCLUDE`/`LIB` stirbt der C-Build von `ring` mit `D8050: cannot execute 'c1.dll'`.
- `TMP`/`TEMP` auf ein Verzeichnis im Checkout zeigen lassen. Sonst scheitert der Android-Clang-Treiber mit `unable to make temporary file: Permission denied`, während `ring` seine Assembly parallel baut.
- `GRADLE_USER_HOME` in den Checkout zeigen lassen, wenn `%USERPROFILE%\.gradle` nicht beschreibbar ist: Sonst scheitert Gradle mit `Could not initialize native services … Failed to load native library 'native-platform.dll'`.

## TODO

Import/Export von Spielstand- und Kartendateien, der Rest der Touch-Oberfläche (die Shell-Seiten sind noch mausgroß), Audio-Fokus, LAN-Sperren, CI und die Soft-Keyboard-Insets, die eine Seite über die Tastatur heben würden.
