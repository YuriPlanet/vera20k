---
layout: default
title: "Browser-WebAssembly-Vorschau"
lang: de
---

# Browser-WebAssembly-Vorschau

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Wasm ist neben macOS, Windows und Linux ein optionales viertes Build-Ziel. Es nutzt den vorhandenen Client, die Regeln, die Simulation, das Menü und die Ladeeigentümer. Das Standardbrowserpaket ist Einzelspieler. Der optionale Online-Transport nutzt die separate `wasm-net`-Funktion; ein erfolgreicher Build ist kein abgeschlossener Browser-Spieltest.

## Bauen

Anforderungen: stabiles Rust, Python 3.11 oder neuer und `wasm-bindgen-cli` in der für `wasm-bindgen` in `Cargo.lock` aufgezeichneten Version (derzeit 0.2.127).

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.127 --locked
python3 tools/wasm/build.py
```

Der Helfer erstellt die Client-Bibliothek als `cdylib` mit `--target wasm32-unknown-unknown --no-default-features --features wasm` und packt seine Bindungen, Hostseite, Eisgelände und Gefechtskarte in `target/wasm-dist/`. Standardmäßig wird das `wasm`-Profil verwendet, das Spieler herunterladen: optimiert für Größe, fettes LTO, eine Codegen-Einheit und keine Symbolnamen; die Erstellung dauert um ein Vielfaches länger (am 09.11.2026 war der Einzelspieler-Wasm 16,5 MB groß, 4,6 MB komprimiert mit Brotli, gegenüber 45,6 MB und 10,3 MB mit `fast`). Verwenden Sie beim Bearbeiten `--profile fast` oder `--profile release`. Es überprüft, ob die Bindungs-CLI mit der Sperrdatei übereinstimmt, und legt einen 8-MiB-Wasm-Stack für die Engine fest. Außerdem wird zuerst `src/bin/snapshot-layout.rs` für den Host erstellt: Die Browser-Engine kompiliert die Layout-ID des gespeicherten Spiels (`VERA20K_SNAPSHOT_LAYOUT`), anstatt ihre gespeicherten Typen zur Laufzeit zu verfolgen. Desktop-Artefakttypen, Standardfunktionen und Build-Befehle bleiben unverändert.

Die Browser-Engine bettet keine der gebündelten Schriftarten der Benutzeroberfläche ein. Sie (Noto Sans, Noto Sans CJK und 19 Skriptschriften, ca. 30 MB) und die CJK-Glyphentabelle von Unifont werden mit ihren Lizenzen nach `pkg/fonts/` kopiert. Die Engine beginnt, Noto Sans und die Glyphentabelle abzurufen, die die fehlenden Buchstaben von GAME.FNT zeichnen, sobald sie geladen wird. Der Host wartet auf `fonts_ready()`, bevor er `start_game` oder `start_spawn` anruft. Es ruft jede andere Schriftart ab, wenn der Text zum ersten Mal nur ein Zeichen benötigt, das von dieser Schriftart gezeichnet wird, z. B. ein thailändischer Name in einem Chat. Ein Host, der das Paket bereitstellt, muss auch diesen Ordner bereitstellen. Jede URL trägt die Version ihrer Datei, sodass ein Browser die Schriftarten über Engine-Updates hinweg behält. Jeder Host sollte neben den Bindungen auch `pkg/Terrain/vera_ice.mix` und `pkg/Terrain/vera_ice_tiles.ini` bedienen. Dieselbe `fonts_ready()`-Zusicherung wartet darauf, dass die Engine sie vor dem Start in `/Terrain/` abruft. Warten Sie, bevor Sie eine Karte ebenfalls mit `VeraIce=yes` prüfen. Andere Karten können gestartet werden, wenn diese Dateien fehlen. Die Engine legt im Browser-Build kein Fenstersymbol fest.

Für den optionalen Online-Build:

```sh
python3 tools/wasm/build.py --network
WS_PROXY_URL=wss://gateway.example.com python3 tools/wasm/build.py --network
```

`--network` wählt `--features wasm-net` aus. `WS_PROXY_URL` wird in diesen Build kompiliert und ist standardmäßig `wss://wss.vera20k.com`; um es zu ändern, ist ein Neuaufbau erforderlich. Ein `-SPAWN`-Start kann sein eigenes Gateway mit `[Relay] GatewayUrl` benennen, das Vorrang für den Relay-Verkehr dieses Spiels hat. Die integrierte Lobby- und LAN-Signalisierung verwendet immer den kompilierten Origin. Geben Sie einen vollständigen Origin ohne Pfad, Abfrage, Fragment oder Anmeldeinformationen an. Nur Loopback-Entwicklungsadressen dürfen `ws://` verwenden, zum Beispiel `WS_PROXY_URL=ws://localhost:8788`. Desktop- und Einzelspieler-Browser-Builds verwenden diese Einstellung nicht. Beide Modi schreiben `target/wasm-dist/`; Durch die Neuerstellung des Einzelspielerpakets werden das Nur-Netzwerk-JavaScript und die Importe entfernt.

Das Online-Paket erfordert ein separat laufendes [WS/UDP gateway](../../tools/wasm/gateway/README.md). Die Standarddomäne ist eine Build-Einstellung und keine Bereitstellungsgarantie. Das Gateway leitet jede binäre WS-Nachricht als ein unverändertes UDP-Datagramm weiter und leitet bestehende HTTPS-Lobby-Anfragen weiter. Die ursprünglichen Spielprotokolle und Server bleiben unverändert. Siehe [network implementation](../en/wasm-net.md) für Eigentumsrechte, Kompilierungsgrenzen und Laufzeitakzeptanzanforderungen.

Der entsprechende Kompilierungsbefehl (ohne JS-Paketierung) lautet:

```sh
python3 -m tools.cargo_run -- rustc -p vera20k --lib \
  --target wasm32-unknown-unknown --no-default-features --features wasm \
  --profile fast --locked --crate-type cdylib -- -C link-arg=-zstack-size=8388608
```

## Lokale Vorschau

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/wasm-dist
```

Öffnen Sie `http://localhost:8000` in einem Browser mit WebGPU oder WebGL2. Die Seite erfordert einen sicheren Kontext (HTTPS oder localhost). Wählen Sie einen extrahierten Retail-Ressourcenordner für Yuri's Revenge aus und klicken Sie dann auf Start. Der Einzelspieler-Host liest diese Dateien lokal. Beim Online-Spielen kann die ausgewählte Karte über das bestehende Kartenübertragungsprotokoll geteilt werden, während andere Retail-Ressourcen lokal bleiben. Mit diesem Klick wird Audio vorbereitet, um die Autoplay-Richtlinien des Browsers zu erfüllen. Bei jedem Start kopiert die Seite die gewählten Dateien in ihr origin-privates Dateisystem, und die Engine liest sie von dort, wenn das Spiel sie anfordert ([Spiel-Dateien](#game-files)); eine Installation braucht also so viel freien Speicherplatz und nicht mehr Arbeitsspeicher, als das Spiel verwendet.

Der Host installiert `Maps/Arctic_Circle_16_Ice_Passages.map` bei der ersten Verwendung im Browserprofil. Stellen Sie den Ordner `Maps/` neben der Seite bereit. Die Änderungen und Löschungen der Spieler bleiben über alle Besuche hinweg bestehen.

Der Host stellt Einstellungen/Speicherschreibvorgänge in IndexedDB für diesen Origin wieder her und stellt sie in die Warteschlange. Auf der Seite werden Speicherfehler und ausstehende Schreibvorgänge angezeigt. Die Engine schreibt den Speicher vollständig, bevor die asynchrone Speichertransaktion abgeschlossen ist. Warten Sie auf den gespeicherten Status, bevor Sie schließen. Durch das Löschen der Site-Daten werden diese Kopien entfernt. Persistenzrückrufe melden nur `/saves/`, was `restore_user_file` akzeptiert. Die bereitgestellte Seite registriert auch das separate `set_replay_callback((name, bytes) => ...)` und speichert nur das letzte geschlossene Diagnosewiedergabesegment in einer separaten IndexedDB-Datenbank auf diesem Origin. Laden Sie die neueste Version von **Lokale Diagnosewiederholungen** herunter. Diese Dateien werden niemals in der Engine wiederhergestellt oder hochgeladen. Der normale Ausgang wartet auf beide Warteschlangen. Ein benutzerdefinierter Host, der keinen Replay-Callback registriert, verwirft diese Segmente. Die kopierten Retail-Dateien werden bei jedem Start ersetzt. Wenn der Browser über die Dateisystemzugriffs-API verfügt (Chrome, Edge), behält der Launcher ein Lese-Handle für den ausgewählten Ordner in einer separaten `vera20k-wasm-launcher`-Datenbank und bietet beim nächsten Besuch mit einem Klick „Weiter“ an; andere Browser fragen erneut nach dem Ordner.

<a id="multi-threaded-build-experimental"></a>
## Multithread-Build (experimentell)

`--threads` führt jeden Tick auf einem Simulations-Web-Worker neben der Ziehung und dessen parallele Arbeit auf einem Rayon-Pool von Web-Workern aus. Es wird mit `--network` und `--lan` kombiniert und muss nightly angepinnt werden, da die Standardbibliothek mit Wasm-Atomics neu erstellt werden muss. Desktop- und Standardbrowser-Builds bleiben stabil. Die Option bleibt außerhalb von [build check](Networking.md#build-check): Ein Thread-Paket spielt mit demselben Paket, das ohne es erstellt wurde.

```sh
rustup toolchain install nightly-2026-10-15 --profile minimal --component rust-src --target wasm32-unknown-unknown
python3 tools/wasm/build.py --threads
python3 tools/wasm/serve.py
```

Shared Memory erfordert eine origin-übergreifende Isolierung, daher muss die Seite mit `Cross-Origin-Opener-Policy: same-origin` und `Cross-Origin-Embedder-Policy: require-corp` bereitgestellt werden. `serve.py` sendet beide; bei einem einfachen `http.server` ist dies nicht der Fall, und die Hostseite meldet dann die fehlenden Header, wenn der Pool nicht gestartet werden kann. Andere Hosts müssen sie ebenfalls senden und nach `init()` auf `initThreadPool(workers)` warten; ohne diesen Aufruf führt das Paket die Simulationsarbeit seriell im Hauptthread aus.

Rendering, Audio, Eingabe und die Netzwerksitzung bleiben im Hauptthread, der nie auf einen anderen Thread wartet, da es beim Warten dort zu Traps kommt. Eine Seite kann neben der Zeichnung auch Ticks für einen Simulationsarbeiter ausführen, wie es der Desktop-Simulationsthread tut ([The browser](sim-thread.md#the-browser)). Standardmäßig ist es deaktiviert: Rufen Sie `set_simulation_thread("1")` vor `start_game` oder `start_spawn` auf (der bereitgestellte Host übernimmt `?simulation-thread=1`). Ein Frame geht dann an den Worker, wenn sein Tick mehr kostet als die Veröffentlichung des Frames; `"always"` leiht dem Arbeiter jeden Frame, den er ertragen kann, und `"0"` hält ihn fern. Während ein Tick läuft, zeichnet die Seite den zuletzt veröffentlichten Frame und hält Fensterereignisse zurück, bis der Tick wieder gesetzt ist. Frames, die im Hauptthread laufen (alle bei ausgeschaltetem Worker; andernfalls folgt ein weiterer Catch-up-Frame, Wiedergabeen und Netzwerkwiederherstellungen), drehen sich, während der Pool funktioniert, und führen in der Zwischenzeit keinen Engine-Code aus. Die Ergebnisse hängen nicht von der Poolgröße oder davon ab, wo ein Tick ausgeführt wurde. Eine Panik oder ein Trap beim Simulationsarbeiter oder eine Panik bei einem Poolarbeiter während seines Ticks wird im nächsten Frame als `engine-error` gemeldet; eine auf einem Pool-Worker während eines Haupt-Thread-Ticks lässt den Haupt-Thread rotieren, sodass die Registerkarte stattdessen einfriert.

## Kompatibilitätsgrenze

Alle Browser-Implementierungen erfordern sowohl die `wasm` Cargo-Funktion als auch das `wasm32-unknown-unknown`-Ziel. Durch die Aktivierung von `wasm` auf einem Desktop-Ziel werden weiterhin die Desktop-Implementierungen ausgewählt. Ein Browser-Build ohne `wasm` wird abgelehnt.

- `util::time` exportiert die vorhandenen Standarduhren auf dem Desktop und `web-time` im Browser erneut; Simulations-Tick- und RNG-Algorithmen bleiben unverändert.
- `util::file_system` exportiert Standarddateivorgänge erneut auf dem Desktop. Im Browser werden die Retail-Dateien unter `/retail` eingebunden und bei Bedarf gelesen ([Spiel-Dateien](#game-files)); importierte Mods liegen unter `/mods/<folder>`, Speicherungen unter `/saves` und Profile unter `/saves/profile`; MIX-Archive importierter Dateien teilen ihre Bytes, statt sie speicherzuzuordnen.
- Die Browserarbeit läuft seriell über die vorhandene Parallelarbeitsschnittstelle. Native Rayon- und Worker-Thread-Pfade bleiben auf dem Desktop ausgewählt.
- GPU-Acquisition-Erträge durch die vorhandenen Initialisierungsjobs. Beim Rendern werden ein Offscreen-sRGB-Framebuffer und ein Canvas-Präsentationsdurchgang verwendet. Browser-Textur-Uploads blockieren nicht das Warten auf den GPU-Abschluss.
- Ohne einen WebGPU-Adapter greift der Browser-Build auf WebGL2 zurück. WebGL2 hat keine Speicherpuffer, berechnet oder reinterpretiert Texturansichten, daher wählen die Renderer, die sie verwenden, dort Renderzieläquivalente aus (`render::webgl`, `gpu::webgl_fallback`); jedes andere Gerät behält seinen Weg. Der OpenGL-Kompatibilitätsmodus des Desktops fordert dasselbe Gerät an, ebenso ein Metal-Start, dessen Shader-Compiler Speicher-Arrays ablehnt (`gpu::storage_array_refusal`). Ein nativer Test übersetzt seine Shader in GLSL ES 3.00 und `VERA20K_TEST_WEBGL_FALLBACK=1` führt die GPU-Goldens durch seine Durchgänge auf einem nativen Gerät aus.
- Der Browsereintrag stellt eine Leinwand, Statusrückrufe und Speicherrückrufe bereit; die vorhandene App behält die Start- und Match-Lifecycle-Eigentumsrechte.

Nur `wasm-net` ermöglicht zusammen mit dem Browserziel Fetch, WS-Sockets und verzögerte Netzwerkladewartezeiten. Desktop-Builds, einschließlich derjenigen, die `wasm-net` aktivieren, behalten natives UDP bei und blockieren HTTPS und Thread-Planung. Das `wasm`-Einzelspielerpaket gibt immer noch einen expliziten nicht unterstützten Fehler an Netzwerkeintrittspunkten zurück. Browser-LAN-Erkennung und direkte UDP-Verbindungen werden nicht unterstützt.

Das Dialogfeld „Karte generieren“, das in einem eigenen Thread generiert, und die synchrone GPU-Screenshot/-Erfassung sind im Browser ebenfalls nicht verfügbar. Dies gilt auch für die Zeile „Online-Karten“ von „Karte auswählen“ und die Spielerzahlen auf der Online-Anmeldeseite, die das Spiel in eigenen Threads aus der Lobby liest (`src/app/worker.rs`). Eine Seite erstellt eine zufällige Map-Datei mit `generate_map(input)` statt ([random maps](spawn.md#random-maps)): Es läuft auf dem Thread der Seite, auch im Thread-Paket, da nur dieser Thread die Retail-Dateien liest ([Spiel-Dateien](#game-files)). Tastenkombinationen für verschobene Satzzeichen auf Tastaturlayouts außerhalb der USA werden nicht vollständig zugeordnet. Bei Chat-Änderungen wird der Text der Eingabemethode durch einen versteckten Textbereich geleitet, den die Engine der Seite hinzufügt, während einer aktiv ist (`src/web/ime.rs`), sodass eine Hostseite kein Markup dafür benötigt. Große Atlas-Arbeiten und synchrone Speichervorbereitungen können die Browser-Ereignisschleife weiterhin aufhalten; die Laufzeit- und Leistungsvalidierung steht noch aus.

## Prüfungen

```sh
python3 -m unittest tools.tests.test_cargo_run
python3 -m tools.cargo_run -- test -p vera20k-util --lib --features wasm util::file_system::tests
python3 -m tools.cargo_run -- test -p vera20k-assets --lib --features wasm assets::mix_archive::external::tests
python3 -m tools.cargo_run -- test -p vera20k-rules --lib --features wasm rules::voxel_asset_catalog::lazy_model::tests
python3 -m tools.cargo_run -- test -p vera20k-sim-execution --lib --features wasm sim::parallel_web_tests
python3 -m tools.cargo_run -- check -p vera20k --lib --bins
python3 -m tools.cargo_run -- check -p vera20k --lib --bins --features wasm
node --test tools/wasm/tests/*.test.cjs
npm --prefix tools/wasm/gateway ci
npm --prefix tools/wasm/gateway test
python3 -m unittest tools.tests.test_wasm_build
```

Die Speicher-Dateisystem-Tests prüfen verschachtelte Ressourcen, gemeinsam genutzte Archivbytes, fehlende Dateien, Verzeichniserstellung, exklusive Speichererstellung und wiederhergestellte Änderungszeiten sowie eingebundene Dateien in Bereichen gelesen. Die MIX-Tests prüfen, dass ein Archiv in einer eingebundenen Datei beim Öffnen nur seinen Index liest und jeden Eintrag einmal, wie dasselbe Archiv im Speicher. Die Modelltests prüfen, dass die Bindung ein Modell aus einem Skelett mit den Teilen und Grenzen des vollen Modells annimmt und sein erster Zeichnungsvorgang die Datei einmal dekodiert und nichts zeichnet, wenn sich ihre Bytes geändert haben. Der eigene Test des Lesers (`tools/wasm/tests/retail_reader.test.cjs`) führt sein Worker-Protokoll in einem Node-Worker-Thread aus. Der Serienarbeitstest vergleicht geordnete Ergebnisse mit der nativen Ausführung. Der separate manuelle Wasm-Workflow bündelt Einzelspieler- und Online-Builds, ohne die Desktop-Workflows zu ändern. Netzwerkprüfungen umfassen Transportgrenzen und Plattformisolation; Vollständige Browser/Browser- und Browser/Desktop-Matches, Konvergenz, Wiederverbindung und Wiedereintritt nach dem Match erfordern tatsächliche Spieltests. Für vom Browser gerenderte Ausgabe, Audio, dauerhaftes Neuladen und Speichern/Laden ist ebenfalls eine Laufzeitvalidierung erforderlich.

## Rückrufe im Lebenszyklus

Registrieren Sie `set_lifecycle_callback(callback)` nach `init()` und vor `start_game` oder `start_spawn`. Der Rückruf empfängt ein JavaScript-Objekt:

```js
set_lifecycle_callback(event => {
    if (event.type === 'match-ended') {
        showMatchResult(event.match);
    } else if (event.type === 'engine-exited') {
        // Flush the host's pending persistence writes before navigating.
        showExitPage(event.reason, event.error);
    } else if (event.type === 'engine-error') {
        showFatalError(event.error);
    }
});
```

- `match-ended`: ein Ereignis für jedes installierte Spiel, das über die Szenario-Ausstiegspfade (Sieg/Niederlage, Abbruch, Verbindungsabbruch oder Engine-Abschaltung) endet. `match` enthält `result`, `exit_code`, `mode`, `match_id`, `source_index`, `frames`, `duration_seconds`, `opponents_left` und nullable `reason` unter Verwendung des vorhandenen Vokabulars für externe Startergebnisse sowie nullable `network_quality` (siehe unten). Es enthält außerdem `map` (die verbrauchte Kartenquelle), nullbares `map_name` (das `[Basic] Name` der Karte; Retail-Multiplayer-Karten haben normalerweise keines), `local_house` (den Simulationsnamen des lokalen Hauses), eine Dezimalzeichenfolge `seed` und nullbares `scores`. Score-Zeilen enthalten `house`, `country`, `survived`, `kills`, `losses`, `built`, `raw_score` und `score`; Sie lesen den endgültigen Schnappschuss der Simulation ohne neue RNG-Zeichnungen. `scores: null` bedeutet, dass kein Terminal-Score-Snapshot erstellt wurde, einschließlich Abbruch- und Kooperationspfaden. `network_quality` ist nur bei einem Online-Relay-Spiel anwesend: Der Bericht, den `finish` eines Lobbyspiels trägt (`network_quality` in `docs/en/lobby-protocol.md`). Der Bericht eines Beobachters kann auch `failure` `watch_desync` oder `watch_lost` nennen; ein Beobachter sendet kein `finish`, daher werden sie in der Liste weggelassen. Dies sind Beobachtungen dieses Klienten, die in Echtzeit beobachtet wurden; Desktop `-SPAWN` schreibt dasselbe Objekt in `spawn_result.json` und jeder Client protokolliert es einmal als `Network quality:`, wenn das Match seinen Transport zurückgibt. Gewöhnliche Menüstarts behalten ihren normalen Punktestand/Menüablauf bei. Ein Neustart der Kampagne beendet das Spiel als `quit`; Durch das Laden eines gespeicherten Spiels aus einem Spiel wird es ohne `match-ended` ersetzt.
- `engine-exited`: ein Terminalereignis nach dem Herunterfahren der Anwendung, mit `reason: "quit" | "match-ended" | "error"` und nullbarem Fehlertext. Fehlende Asset-Fehler behalten ihre Fehlermeldung, wenn der Spieler auf „Beenden“ drückt. Ein Startfehler vor Beginn eines Spiels gibt kein fiktives `match-ended` aus.
- `engine-error`: eine Best-Effort-Panikbenachrichtigung mit Fehlertext. Es verspricht keinen geordneten Abriss. Eine Browserbeendigung oder eine Wasm-Trap, die nie den Panic-Hook erreicht, können keinen Rückruf garantieren.
- `graphics-lost`: Der Browser hat den WebGL-Kontext der Leinwand verloren, und die Engine konnte ihre Grafik auf einem neuen Gerät nicht neu aufbauen: Der Kontext blieb 10 Sekunden fern, ging auf der Seite ein viertes Mal verloren, oder der Neuaufbau scheiterte (ein Verlust, während ein Match lädt oder ein Film läuft, oder ein wgpu-Fehler in der neu aufgebauten Grafik). `error` hält den Grund. Das Match läuft ungezeichnet weiter, weiterhin in seinem Netzwerkspiel, bis der Host die Seite neu lädt und dorthin zurückkehrt. Ein Verlust, aus dem die Engine sich erholt (`App::recover_graphics`), sendet nichts.

Bei einem Start von `start_spawn` werden die Schaltfläche „Weiter“ auf dem Ergebnisbildschirm und die Fortsetzung der Kampagne übersprungen. Es friert sein Ergebnis ein, schließt die bestehende Bereinigung zum Beenden/Verlassen des Netzwerks ab, liefert `match-ended` und fordert sofort das Herunterfahren der Engine an; `engine-exited` folgt. Die alte Statusbenachrichtigung `spawn:finished:<json>` bleibt einmalig für bestehende Ergebniskonsumenten erhalten. Ein für `ExpectedRulesDigest` abgelehnter Start fügt diesem Bericht `"failure": "rules_mismatch"` und `rules_parts` des Spiels hinzu ([rules parts](spawn.md#rules-parts)).

Sobald `engine-exited` zurückgekehrt ist, kann dieselbe Seite `start_spawn` erneut aufrufen: Importieren Sie die Dateien des nächsten Starts mit `import_spawn_file`, rufen Sie `prepare_audio` auf und übergeben Sie eine neue Leinwand. Die eingebundenen Retail-Dateien bleiben; `mount_retail` kann zwischen Starts andere einbinden. `restore_user_file`, `version`, `probe` und `generate_map` funktionieren zwischen den Starts, und bei jedem Start werden die Einstellungen neu gelesen. Die Ausgabe `AudioContext` bleibt ebenfalls erhalten, sodass für einen späteren Start keine neue Benutzergeste erforderlich ist. Die Dateien eines Starts unter `/spawn` werden beim Beenden entfernt. `can_start_spawn()` gibt an, ob ein weiterer Start gestartet werden kann. Es bleibt falsch, während ein Spiel läuft, nach `start_game` und nach einer Panik, die alle eine neue Seite/Instanz benötigen. Der lineare Speicher schrumpft nie, daher möchte ein Host möglicherweise auch eine neue Seite, sobald sich `memory.buffer.byteLength` der 4-GiB-Grenze nähert.

### Spiel-Dateien

<a id="game-files"></a>

Die Engine ruft Retail-Ressourcen nie ab und hält sie nicht im Speicher: Die Seite bewahrt sie in ihrem origin-privaten Dateisystem (OPFS) auf, und die Engine liest sie, wenn das Spiel sie anfordert, wie der Desktop seine speicherzugeordneten Archive liest.

- `mount_retail(files)` nimmt ein Array von `[name, handle]`-Paaren, `name` ein relativer Ressourcenpfad (`"ra2md.mix"`, `"Taunts/TAUAM05.WAV"`) und `handle` das OPFS-`FileSystemFileHandle` der Datei, und gibt ein Promise zurück. Es löst auf, sobald jede Datei offen und ihre Größe bekannt ist. Es lehnt mit einem `Error` ab, dessen Meldung mit `in_use:` beginnt, wenn eine andere Seite eine Datei offen hält (synchrone OPFS-Zugriffs-Handles sind exklusiv: das Spiel ist in einem anderen Tab offen), sonst mit dem Fehler des Browsers. Ein zweiter Aufruf schließt vor einem Start oder nach dem Beenden der Engine zuerst die Dateien des vorigen; während ein Spiel läuft, wird er abgelehnt, und ein Start wartet auf kein Einbinden (er wird abgelehnt, bis das Promise sich erledigt). Eine Datei, die der Spieler von seiner eigenen Platte wählte, liegt nicht im OPFS: erst dorthin kopieren, wie es die mitgelieferte Seite tut.
- Das Snippet der Engine (`src/web/retail_reader.js`) startet einen eigenen Worker aus einer Inline-Quelle (eine Blob-URL, eine Seite, deren Content-Security-Policy Worker einschränkt, muss also `blob:` in `worker-src` erlauben) und übergibt ihm die Handles; der Worker öffnet pro Datei ein synchrones Zugriffs-Handle und bedient jeden Lesevorgang über zwei SharedArrayBuffers, die Seite muss also origin-übergreifend isoliert sein. Der Thread der Seite, der nicht warten darf, dreht, bis die Bytes da sind (ein Lesevorgang von 1 MiB dauert unter einer Millisekunde); ein Lesevorgang ohne Antwort in 5 s scheitert als E/A-Fehler. Die Dateien schließen bei `pagehide`, damit eine andere Seite sie öffnen kann; eine aus dem Back-Forward-Cache wiederhergestellte Seite liest keine mehr und braucht ein Neuladen.
- Ein MIX-Archiv in einer eingebundenen Datei liest beim Öffnen seinen Kopf und Index und jeden Eintrag, wenn das Spiel ihn zum ersten Mal anfordert, und behält ihn dann für die Lebensdauer des Archivs; ein darin verschachteltes Archiv wird an seiner Stelle auf dieselbe Weise gelesen. Ein Anteil eines noch nicht behaltenen Eintrags (ein Titellied, ein Film) wird für diesen Spieler allein gelesen und danach freigegeben. Eine lose Datei (eine INI, ein Spottruf) wird ganz gelesen, wenn sie angefragt wird. Das Spiel liest dieselben Bytes wie auf dem Desktop, Regel-Digests und Datei-Hashes stimmen also mit Desktop-Spielern überein. Ein fehlgeschlagener Lesevorgang wird einmal protokolliert, und der Eintrag liest sich als fehlend.
- Nur der Thread der Seite liest diese Dateien: Im Thread-Paket kann weder ein Pool- noch ein Simulations-Worker das, weshalb `generate_map` auf dem Thread der Seite läuft.

### Mods und Importe in Teilen

Der Browser-Build spielt einen Mod ab, wie es der Desktop tut (`app::mods`, docs/en/modding.md): Seine Dateien lesen sich, als ob sie oben auf den Spielordner kopiert würden. Die Seite hat keinen eigenen Mods-Ordner, daher bringt sie den Mod zum Abspielen:

- `import_mod_file(folder, name, bytes)` legt eine Datei eines Mods unter `/mods/<folder>/<name>` ab. Zwischen den Starts, als `import_spawn_file`.
- `set_mod(folder)` wählt den Mod aus, der als nächstes von `start_spawn`, `start_game` oder `probe` abgespielt wird (`null` für keinen). Es handelt sich um VERA.INIs `[Paths] Mod` auf dem Desktop. Ein fehlender Ordner oder ein `Needs=` über dieser Version startet also das Originalspiel und gibt den Grund an. `probe` meldet dann die Regelübersicht und Kampagnen des Mods.
- `remove_mod(folder)` löscht die Dateien eines Mods aus dem Engine-Speicher, bevor ein anderer importiert wird. Der lineare Speicher wird nicht verkleinert, aber beim nächsten Import wird er wiederverwendet.
- Eine Seite spielt in einem Spiel einen Mod und im nächsten einen anderen oder gar keinen. Bei jedem Start wird der Kartenordner des Mods neu gesetzt (`map::source::set_mod_dir`). Der Startdatensatz des Desktops (`mod-start.txt`) wird nicht gespeichert: Ein Start, der stirbt, beendet die Seite.

Auch eine Start- oder Mod-Datei kann in Teilen ankommen, sodass eine große Datei nicht vollständig sowohl in der Seite als auch in der Engine gehalten werden muss. `import_begin(kind, name, length)` legt die Bytes im Engine-Speicher beiseite; `kind` ist `"spawn"` oder `"mod:<folder>"` und folgt denselben Regeln wie die zwei Importaufrufe. `import_part(bytes)` füllt sie der Reihe nach und gibt `true` zurück, sobald der letzte Teil die Datei gespeichert hat. Eine Seite kann zwischen Teilen nachgeben, so dass die eigene Fortschrittsanzeige weiter gezeichnet wird.

Der Aufruf „Start“ aus einem Lebenszyklusrückruf wird abgelehnt. Rückrufausnahmen verhindern das Herunterfahren nicht. Zurückgegebene Promises wartet Rust nicht ab.

Nach `engine-exited` sendet auch eine gestartete Engine den Status `Exited`. Der bereitgestellte Host verwendet diesen Status: Er verbirgt das Spiel, wartet auf ausstehende IndexedDB-Schreibvorgänge und versucht dann, die Registerkarte zu schließen, wobei eine Warnung sichtbar bleibt, wenn der Speicher fehlschlägt. Eine Hosting-Website kann stattdessen zu ihrer eigenen Lobby zurückkehren, sobald die Speicherung abgeschlossen ist. Beim Neuladen werden die eingebundenen Retail-Dateien geschlossen. Beim Beenden der Engine wird das Audiosignal des Browsers angehalten. Allein das Stoppen von winit würde WebAudio am Leben lassen. Desktop-Start, Scores, Prozess-Exit-Codes und Ergebnisdatei-Schreibvorgänge bleiben unverändert.

## Touch-HUD (Experiment)

<a id="touch-hud-experiment"></a>

Eine Seite kann auf einem Telefon oder Tablet ihre eigene Berührungsoberfläche über die Leinwand zeichnen, anstelle der Seitenleiste und der Kommandoleiste. Die Engine bietet vier Aufrufe:

- `set_touch_hud(on)` vor `start_spawn`/`start_game`: Das Match spielt nur mit dem Radar, das oben links schwebt, über einem bildschirmfüllenden Schlachtfeld und ohne Kommandoleiste. Ziehen mit einem Finger zeichnet den Auswahlrahmen; zwei Finger schwenken die Kamera, ebenso der Stick des Overlays (`pan`).
- `touch_hud_state()`: was das Overlay zeigt, ein JSON-String, etwa alle 150 ms erneuert; leer, solange das HUD aus ist. Jedes Objekt hat `v` (1) und `inGame`. Im Match hat es außerdem `credits`, `power` (`out`, `drain`, `low`), `observer`, `tabs` (vier `{active, disabled}`: Building, Defense, Infantry, Vehicle), `items` (jeder baubare Eintrag aller vier Leisten: `tab`, `id`, `name`, `cost`, `progress` 0 bis 1, `ready`, `hold`, `building`, `queued`, `enabled`), `supers` (`section`, `name`, `ready`, `progress`, `online`, `armed`), `selection` (`id`, `name`, `count` je Typ), `groups` (die Größen der Teams 1 bis 5), `attackMove`, `forceFire`, `orderLock` (`attackMove`, `forceFire` oder null), `aim` (`building` oder `super`, während eines gezielt wird, sonst null), `building` (`id`, `name`, `factory`: das eine ausgewählte eigene Gebäude), `info` (`id`, `type`, `name`, `hp`, `max`, `mine`, `building`, `cost`: was ein langer Druck zeigte, solange es lebt), `alert` (wo der neueste Basis- oder Erntefahrzeug-Angriff liegt, den das Radar noch zeigt, als `[x, y]`-Anteile der Leinwand, außerhalb davon unter 0 oder über 1), `repair`, `sell` und `radar` (das Kartenbild des Radars als `[x, y, w, h]`-Anteile der Leinwand). Jeder `selection`-Eintrag hat außerdem `hp` (seine durchschnittliche Gesundheit, 0 bis 1), `building` und `deploy`. `menu` ist wahr, solange das Menü im Spiel offen ist: Das Overlay tritt zur Seite, und Berührungen wirken als einfache Tipps darauf.
- `touch_hud_picture(id)`: ein Cameo für eine Produktionskarte oder eine Superwaffe (`items[].id`, `supers[].section`), als `{width, height, data}` mit RGBA-Bytes; `null`, solange die Engine es zeichnet (in einem späteren Frame erneut fragen), `undefined`, wenn es keines gibt.
- `touch_hud_command(json)`: ein Druck. `c` benennt ihn: `tab` (`tab` 0 bis 3), `cameo` (`id`, optional `right` für Halten/Abbruch), `super` (`section`), `order` (`order`: `attackMove`, `forceFire`, `guard`, `deploy`, `scatter`, `stop`, `follow` oder `formation`; `attackMove` und `forceFire` nehmen `lock`, um nach jedem Befehl bereit zu bleiben, bis erneut gedrückt wird), `confirm` und `cancelAim` (das Gezielte platzieren oder abfeuern, oder das Zielen beenden), `closeInfo`, `selectAllType` (`id`), `selectObject` (`id`), `building` (`action`: `repair`, `sell` oder `primary`, am einen ausgewählten eigenen Gebäude), `combat` (optional `kind`: `infantry`, `vehicle` oder `aircraft`), `group` (`n`, optional `assign`), `selectType` (`id`), `deselect`, `base`, `event`, `menu`, `chat` (`text`: eine ganze Zeile, gesendet wie das Chat-Eingabefeld und Enter sie senden), `repair`, `sell` und `pan` (`dx`, `dy`: die Kamera um so viele CSS-Pixel des Bildschirms bewegen, jeden Frame gesendet, in dem ein Stick gehalten wird). Jeder geht durch die Eingabe, die die Seitenleiste, die Kommandoleiste oder ihre Taste nutzt.

Mit eingeschaltetem HUD spielt ein Finger auf dem Schlachtfeld so: Ein Tipp klickt, zwei Tipps auf einen eigenen Einheitentyp wählen jeden davon auf dem Bildschirm aus, ein Zug zeichnet den Auswahlrahmen, zwei Finger schwenken und ziehen zusammen, ein Tipp mit zwei Fingern löst einen Rechtsklick aus, und ein langer Druck zeigt, was darunter liegt (`info`), oder beginnt auf leerem Boden den Auswahlrahmen. Während ein Gebäude oder eine Superwaffe gezielt wird (`aim`), beginnt das Zielen in der Bildschirmmitte, ein Tipp bewegt es nur, und `confirm` platziert oder feuert. Ohne HUD gilt nichts davon.

Eine Seite prüft, dass die Aufrufe existieren und `v` eine ist, die sie kennt, bevor sie ihr Overlay zeigt.