---
layout: default
title: "Android-Build"
lang: de
---

# Android-Build <a id="android-build"></a>

[English](../android.md) · [简体中文](../zh-CN/android.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


**Status: anfängliche Android-Unterstützung.** Der Mitwirkende berichtete von einem Debug-APK, das den Einführungsfilm abspielte, das Hauptmenü erreichte und eine Einzelhandelsinstallation auf einem Android 16 arm64-Tablet (OnePlus Pad 2 Pro) importierte. Die Überprüfungskorrekturen wurden nicht auf Android-Hardware erstellt oder getestet; die früheren Ergebnisse unten bestätigen sie nicht. Die offenen Posten unten unterscheiden dies noch von einer Veröffentlichung.

## Layout <a id="layout"></a>

Alles Android-spezifische befindet sich in `android/`: Es ist sowohl das `vera20k-android` Cargo-Paket als auch das Gradle-Projektstammverzeichnis.

| Pfad | Was es ist |
|---|---|
| `android/Cargo.toml`, `android/src/lib.rs` | Die `vera20k-android` cdylib: `android_main`, die Korrektur des Arbeitsverzeichnisses und die Übergabe an `vera20k::entry::run_with_loop`. Der Körper ist `#![cfg(target_os = "android")]`, daher kompilieren Desktop-Builds ihn leer. |
| `android/app/` | Das einzige Gradle-Modul: `VeraActivity`, `hasCode="true"`. |
| `android/app/src/main/java/org/vera20k/VeraActivity.kt` | Startet die Systemordnerauswahl und liest den ausgewählten Baum über Androids `ContentResolver`. |
| `android/app/src/main/java/org/vera20k/AssetImportJob.kt` | Besitzt Einfuhrzulassung, Stornierung, sichere Zielpfade und atomare Veröffentlichung der fertigen Kopie. Seine Dateisystemtests laufen auf der JVM. |
| `android/app/src/main/jniLibs/` | Wobei `cargo ndk -o` `libvera20k_android.so` schreibt. Generiert, git-ignoriert. |
| `src/entry.rs` | Gemeinsamer Start mit der Desktop-Binärdatei: Protokollierung, Panic-Hook, Banner, Ereignisschleife, Exit-Status. `main.rs` besteht jetzt nur noch aus den CLI-Schaltern und einem Aufruf dazu. |

Der Bibliotheksname muss synchron bleiben: Die Kiste ist `vera20k-android`, also ist das Artefakt `libvera20k_android.so` und das `android.app.lib_name` des Manifests ist `vera20k_android`.

## Gebäude <a id="building"></a>

Voraussetzungen: `platforms;android-36`, `build-tools;36.1.0`, `ndk;28.2.13676358`, `cargo-ndk`, ein JDK 17+, dem `JAVA_HOME` und `PATH` zustimmen. Der Gradle-Wrapper ist festgeschrieben, daher ist keine separate Gradle-Installation erforderlich – beim ersten `gradlew`-Lauf wird die angeheftete Distribution heruntergeladen.

Führen Sie jeden der folgenden Befehle im Repository-Stammverzeichnis aus.

```powershell
# 0. Once per checkout. AGP only auto-generates a debug keystore at
#    %USERPROFILE%\.android, and build.gradle.kts points it into the checkout
#    instead, so it has to be created here. android/.android/ is git-ignored.
New-Item -ItemType Directory -Force android\.android | Out-Null
keytool -genkeypair -keystore android\.android\debug.keystore `
  -storepass android -alias androiddebugkey -keypass android `
  -keyalg RSA -keysize 2048 -validity 10000 `
  -dname "CN=Android Debug,O=Android,C=US"
rustup target add aarch64-linux-android

# 1. Native library for one ABI. Shipping strips symbols: an unstripped Rust
#    .so is commonly 100 MB+.
#    --platform 26 is required, not cosmetic: cpal's AAudio backend links
#    -laaudio, which only exists in the NDK sysroot from API 26, and
#    cargo-ndk otherwise links at its default level (21) and fails with
#    "ld.lld: error: unable to find library -laaudio".
$env:CARGO_PROFILE_SHIPPING_STRIP = "symbols"
cargo ndk -t arm64-v8a --platform 26 -o android\app\src\main\jniLibs build `
  --profile shipping -p vera20k-android --no-default-features

# 2. Package. Point android\local.properties at the SDK first:
#    sdk.dir=D\:\\Programming\\android-sdk
android\gradlew.bat -p android :app:assembleDebug
```

`x86_64` ist nur für den Emulator; Installieren Sie `x86_64-linux-android` mit `rustup` und fügen Sie `-t x86_64` hinzu, wenn Sie es benötigen. Lassen Sie es für Veröffentlichungen fallen. Verwenden Sie unter macOS/Linux `mkdir -p android/.android`, Schrägstrichpfade, eine Shell-Umgebungszuweisung für `CARGO_PROFILE_SHIPPING_STRIP` und `./android/gradlew -p android :app:assembleDebug`.

## Launcher-Symbol <a id="launcher-icon"></a>

Der Desktop wählt zur Laufzeit sein Fenstersymbol aus (`src/app/window_icon.rs`): der rote Einzelhandelsstern, der aus dem `GAME.EXE` des Players gelesen wird, oder das VERA-Bild, wenn das Kontrollkästchen VERA-Symbol auf der Optionsseite aktiviert ist. Ein Launcher-Symbol muss eine im Paket kompilierte Ressource sein, daher trägt Android stattdessen beides:

- `res/mipmap-*/ic_launcher_retail.png` von `.github/release/icon.png`, der rote Stern, den die Release-Pakete bereits ausliefern – die Standardeinstellung, passend zu `[VERA] VeraIcon=false`.
- `res/mipmap-*/ic_launcher_vera.png` von `src/app/vera_icon.png`, das Bildmaterial, das das VERA-Symbolfeld auswählt.

Der rote Stern ist Spielkunst, nicht unsere: Command & Conquer, Red Alert und Yuri's Revenge sind Marken von Electronic Arts Inc., und das Programmsymbol ist der rote Stern von Red Alert 2, Eigentum von Electronic Arts. VERA20k ist nicht mit Electronic Arts verbunden oder wird von Electronic Arts unterstützt. `.github/release/README.txt.in` und die Windows-Versionsressource sagen dasselbe für die Release-Pakete.

Jede Dichte verfügt außerdem über ein `*_foreground.png` auf einer 108-dp-Leinwand mit der Grafik innerhalb der 72-dp-Sicherheitszone und `res/mipmap-anydpi-v26/ic_launcher_<name>.xml` kombiniert es mit einem Hintergrund in mittlerer Farbe, sodass jede Launcher-Maske das Symbol korrekt zuschneidet. `res/values/ic_launcher_backgrounds.xml` enthält diese Farben.

Das gleiche Bildmaterial ist das Splash-Symbol für Android 12+: Das Thema jedes Eintrags (`Theme.Vera20k.RetailSplash` / `Theme.Vera20k.VeraSplash`, per Alias ​​deklariert) benennt seinen eigenen Vordergrund, sodass das Startfenster dem Symbol entspricht, auf das der Spieler getippt hat. Vor Android 12 ist das Startfenster das gemeinsame `splash_background`-Bildmaterial, das beide Einträge verwenden.

Nach der Änderung eines der Quellbilder neu generieren:

```powershell
python android/tools/make_launcher_icons.py
```

Das VERA-Symbolfeld (`[VERA] VeraIcon`) der Optionsseite wählt zur Laufzeit zwischen ihnen aus. Ein Launcher-Symbol ist eine kompilierte Ressource, daher deklariert das Manifest zwei `activity-alias`-Einträge – `org.vera20k.LauncherRetail` (aktiviert) und `org.vera20k.LauncherVera` – und `VeraActivity.applyAppIcon` aktiviert einen und deaktiviert den anderen über `PackageManager` mit `DONT_KILL_APP`. Rust ruft es beim Start und bei jedem Umschalten über `vera20k::util::app_icon` auf, das die Android-Kiste in `android_main` einhakt.

Zwei Verhaltensweisen, die zu erwarten sind. Erstens schließt das Ändern des Kästchens **das Spiel** ab: Durch das Deaktivieren des Alias, der die Aufgabe gestartet hat, wird diese Aufgabe entfernt, und ein Prozess kann keinen zweiten bedienen (winit erstellt eine einzelne Ereignisschleife pro Prozess), sodass die Aktivität absichtlich endet, anstatt einen Prozess ohne Kopf zurückzulassen. Öffnen Sie das Spiel erneut über sein neues Symbol. Es wurde versucht, es automatisch neu zu starten, aber aufgegeben: Es braucht einen Hintergrundaktivitätsstart, den Android ablehnt, sobald der Prozess nicht mehr im Vordergrund steht. Zweitens übernimmt der Startbildschirm das neue Symbol, wenn der Launcher seine Liste das nächste Mal neu lädt, und eine vor dem Schalter angeheftete Verknüpfung behält das Symbol der alten Komponente (der Launcher besitzt angeheftete Verknüpfungen, nicht die App). Der Eintrag des App-Umschalters wird sofort anhand der Aufgabenbeschreibung aktualisiert.

## LAN-Spiel auf Android <a id="lan-play-on-android"></a>

Für die LAN-Wiedergabe zwischen Geräten ist Folgendes erforderlich, und wenn etwas fehlt, sieht es genauso aus wie ein Entdeckungsfehler:

- beide Peers in einem Subnetz und einem Zugangspunkt, wobei die Client-Isolation des Zugangspunkts deaktiviert ist;
- beide auf demselben Band, wenn der Router 2,4 und 5 GHz unterschiedliche Subnetze bereitstellt;
- Die Firewall eines Desktop-Peers ermöglicht eingehenden UDP 1234-Zugriff.

Die LAN-Lobby bindet die App an WLAN, während sie geöffnet ist (`ConnectivityManager.bindProcessToNetwork`, `util::lan_network`), sodass ihre Sendungen auch dann über WLAN gesendet werden, wenn der Mobilfunk aktiv ist oder das WLAN kein Internet hat. Eine WLAN-Änderung, während die Lobbyliste angezeigt wird, öffnet die Sockets der Lobby im neuen Netzwerk wieder; Ein Wechsel während eines Raumes oder eines Spiels wartet auf die Lobby.

Zwei weitere Bedingungen ergeben sich aus dem Spiel:

- **Ein Build, ein Funktionssatz** ([build check](Networking.md#build-check)). Das APK ist mit `--no-default-features` erstellt, daher muss es auch ein Desktop-Peer sein. Das Spiel des Hosts wird in der Liste angezeigt, aber der Host lehnt die Teilnahme ab: Der Gast sieht die Meldung „Anfrage abgelehnt“ und „VERA20k-Build oder aktivierte Gameplay-Funktionen unterscheiden sich.“
- **Spielernamen sind die LAN-Identität** und ein Konflikt sieht so aus, als ob „der andere Spieler nicht existiert“. Ein Spieler verwirft Werbung, deren Name mit seinem eigenen übereinstimmt, sodass zwei Peers, die auf der Standardeinstellung `[New Player]` belassen wurden, niemals die Spiele des anderen sehen. Android verfügt noch über keine Texteingabe, daher fügt die Aktivität die letzten drei Hexadezimalziffern der Android-ID hinzu: Eine Neuinstallation gelangt als `[New Player]-1A2` (`util::device_identity`) in die Lobby. Die ID übersteht eine Neuinstallation und das Löschen von App-Daten und ändert sich nur bei einem Zurücksetzen auf die Werkseinstellungen. Jede andere Plattform behält den Aktiennamen.

Ein Gast benötigt außerdem die Karte des Gastgebers in seiner eigenen Kartenbibliothek.

## Bewusste Entscheidungen <a id="deliberate-choices"></a>

- **`NativeActivity`, nicht `GameActivity`.** Kleinster M0. Es verfügt über keinen IME, daher ist die Texteingabe (Spielername, Chat, Passwörter) unbrauchbar, bis P6 wählt: Winit auf `android-game-activity` umstellen oder ein Java `EditText` überlagern und JNI hinzufügen.
- **Nur Vulkan.** Das Manifest erfordert `android.hardware.vulkan.level 0`; Nur GLES-Geräte können nicht installiert werden. Ob das vorhandene `webgl`-Fallback auf eine Laufzeitfähigkeitsprüfung portiert werden soll, liegt in der Entscheidung von P4.
- **`configChanges` deckt alles ab, was Winit verarbeitet**, sodass Drehung und geteilter Bildschirm als Größenänderung und nicht als Aktivitätsneuaufbau erfolgen. Eine zweite Aktivität im selben Prozess kann nicht funktionieren – winit erstellt eine Ereignisschleife pro Prozess – also beendet `android_main` den Prozess, anstatt die neue Aktivität auf seinem Splash zu belassen.
- **Systemordnerauswahl.** Der Importer fordert Lesezugriff auf den ausgewählten Baum an und schreibt nur in den privaten App-Speicher. Es ist keine Berechtigung für alle Dateien erforderlich.
- **Vor dem Wechseln der Installation importieren.** Jede Kopie wird in ein neues privates App-Verzeichnis verschoben. Nur eine erfolgreiche Kopie aktualisiert den Spielpfad über den Eigentümer der Rust-Konfiguration, wobei andere Einstellungen und die vorherige Installation erhalten bleiben. Beim Abbrechen wird darauf gewartet, dass der Arbeiter anhält und aufräumt, bevor ein neuer Versuch gestartet werden kann.

Führen Sie die Importregressionstests mit `./android/gradlew -p android :app:testDebugUnitTest` (`android\\gradlew.bat -p android :app:testDebugUnitTest` unter Windows) aus.

## Was ist noch offen <a id="what-is-still-open"></a>

1. **Release-Validierung.** Das Rezept verwendet `--profile shipping` und entfernt Symbole, aber die früheren Geräteergebnisse des Mitwirkenden stammten von einem Debug-APK. Erstellen Sie den aktuellen Code neu, überprüfen Sie die ELF/APK-Ausrichtung und -Signatur und wiederholen Sie die Gerätetests, bevor Sie ihn als Release behandeln.
2. **Live-Importfortschritt.** Das Dialogfeld zeigt den Schritt der Kopie und den Ordner an, in dem sie gelandet ist, und die Kopie weist einen Ordner ohne `ra2md.mix`/`ra2.mix` zurück, bevor sie irgendetwas berührt, aber der Bytezähler ist verdrahtet und nicht beansprucht: Die Kopie meldet alle 16 MB und die Karte rendert `Copying: N MB` nur, wenn zwischen zwei Berichten ein Frame gezeichnet wird, den eine schnelle lokale Kopie vollständig überspringen kann.
3. **Hochformat, nicht Querformat.** Das Manifest fragt nach `sensorLandscape`, aber Android 16 ignoriert die Manifestausrichtung auf großen Bildschirmen: Die Oberfläche wurde im Hochformat mit 2400 x 3392 angezeigt (Protokoll unten). Drehung und ein hochformatfähiges Layout sind P4/P6-Arbeit und keine offensichtliche Lösung.
4. **Keine Fehleroberfläche auf dem Gerät.** `system_dialog` hat keinen Android-Zweig, daher ist ein schwerwiegender Startfehler hier nur in `files/logs/ra2.log` sichtbar. Ein `Toast`/`AlertDialog` über JNI ist noch offen.
5. **Ein Prozess, ein Spiel.** Das Verlassen des Menüs beendet den Prozess absichtlich: Winit kann keine zweite Ereignisschleife erstellen, daher würde ein zwischengespeicherter Prozess beim nächsten Tippen des Launchers nur zu einem Spritzer führen. Ein zukünftiges Multiaktivitätsdesign müsste den Eintrag um diese Einschränkung herum überarbeiten.

## Von Mitwirkenden gemeldete Ergebnisse vor Überprüfungskorrekturen <a id="contributor-reported-results-before-review-fixes"></a>

Dies sind die Ergebnisse des ursprünglichen Autors, die als historischer Kontext beibehalten wurden. Sie wurden für den aktuellen Code nicht unabhängig reproduziert.

- `cargo check -p vera20k -p vera20k-core -p vera20k-android` (Host): passt.
- `cargo ndk -t arm64-v8a --platform 26 ... build` Links `libvera20k_android.so`: ELF64 AArch64, `android_main` exportiert, alle LOAD-Segmente 0x4000-ausgerichtet, sodass NDK r28 bereits die 16-KB-Seiten von Android 15 erfüllt.
- `gradlew :app:assembleDebug` erzeugt ein installierbares APK: `org.vera20k`, Versionscode 207, Versionsname 0.2.7 (gelesen von `Cargo.toml`), minSdk 26, targetSdk 36, nativer Code `arm64-v8a`. `zipalign -c -P 16` meldet das gepackte `.so` bei 16384-Byte-Ausrichtung und `apksigner verify` durchläuft.
- **Auf Hardware** (OnePlus/OPPO OPD2413, Android 16, API 36, Adreno 830): `adb install` + Start erreicht `Initialization complete` mit `Vulkan` Adapter `Adreno (TM) 830`, Oberfläche `3392x2400 Rgba8UnormSrgb`, AAudio bei 512 Frames/44100 Hz und das Protokoll bei `/data/user/0/org.vera20k/files/logs/ra2.log` – also das Datenverzeichnis, die Einstellungen, Protokollierung, Vulkan und Audiopfade funktionieren alle auf Android.
- **Der Intro-Film wird abgespielt und durch Berühren übersprungen.** Durch Tippen während des Films wird `Touch skipped the movie` protokolliert und auf der Shell (`Loaded ra2ts_l.bik for main menu`, Musik `Drok`) gelandet, die malt.
- **Das Fenster trägt `KEEP_SCREEN_ON`** für die Prozesslebensdauer, sodass der Film die Anzeige ohne synthetische Eingabe behält.
- **Das Verlassen und Zurückkehren funktioniert in beide Richtungen**: Bildschirm ausschalten, dann aktivieren und HOME dann erneut betreten, beide protokollieren `Application resumed — surface rebuilt` und zeichnen das Menü erneut; Das Verlassen des Menüs und das anschließende Tippen auf das Symbol ist ein Kaltstart.
- **Ein erfolgreicher Import wurde durchgeführt.** Ohne Installation bietet die Karte „Spieledateien importieren“; Ordner auswählen öffnet die Systemauswahl, der ausgewählte Baum wird in `files/ra2` kopiert, `files/config.toml` wird geschrieben, die Kartennamen, die kopiert werden (`Game files: /data/user/0/org.vera20k/files/ra2`), und der nächste Start wird abgespielt. Ein Ordner ohne `ra2md.mix`/`ra2.mix` wurde vor dem Kopieren abgelehnt. Fehlgeschlagene und abgebrochene Kopien erfordern einen Gerätetest mit dem aktualisierten Importablauf.
- Erstellen Sie die native Seite mit `--profile fast` (oder `shipping`) für alles, was Sie auf dem Gerät ausführen: Das `dev`-Profil ist langsam genug, dass der Intro-Film den Hauptthread aushungert und Android die App für eine ANR beendet.
- Verwendete Toolchain: cmdline-tools 23.0, platform/android-36, build-tools 36.1.0, NDK 28.2.13676358, AGP 8.11.1, Gradle 8.13, JDK 19.

## Fallstricke beim lokalen Windows-Build <a id="windows-local-build-gotchas"></a>

- Führen Sie Cargo über eine Entwickler-PowerShell aus. Ohne `INCLUDE`/`LIB` stirbt der C-Build von `ring` mit `D8050: cannot execute 'c1.dll'`.
- Zeigen Sie `TMP`/`TEMP` auf ein Verzeichnis innerhalb der Kasse. Andernfalls schlägt der Android Clang-Treiber `unable to make temporary file: Permission denied` fehl, während `ring` seine Assembly parallel erstellt.
- Zeigen Sie `GRADLE_USER_HOME` innerhalb der Kasse, wenn `%USERPROFILE%\.gradle` nicht beschreibbar ist: Gradle schlägt andernfalls mit `Could not initialize native services … Failed to load native library 'native-platform.dll'` fehl.

## TODO <a id="todo"></a>

Speichern/Zuordnen von Dateien importieren/exportieren, Touch-Benutzeroberfläche, Audiofokus, LAN-Sperren, CI.
