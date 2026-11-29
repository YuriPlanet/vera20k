---
layout: default
title: "Browser-WebAssembly-Vorschau"
lang: de
---

# Browser-WebAssembly-Vorschau <a id="browser-webassembly-preview"></a>

[English](../wasm.md) · [简体中文](../wasm.zh-CN.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


[English](wasm.md) | [简体中文](wasm.zh-CN.md)

Wasm ist neben macOS, Windows und Linux ein optionales viertes Build-Ziel. Es nutzt den vorhandenen Client, die Regeln, die Simulation, das Menü und die Ladeeigentümer. Das Standardbrowserpaket ist Einzelspieler. Der optionale Online-Transport nutzt die separate `wasm-net`-Funktion; Ein erfolgreicher Build ist kein abgeschlossener Browser-Spieltest.

## Bauen <a id="build"></a>

Anforderungen: stabiles Rust, Python 3.11 oder neuer und `wasm-bindgen-cli` in der für `wasm-bindgen` in `Cargo.lock` aufgezeichneten Version (derzeit 0.2.127).

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.127 --locked
python3 tools/wasm/build.py
```

Der Helfer erstellt die Client-Bibliothek als `cdylib` mit `--target wasm32-unknown-unknown --no-default-features --features wasm` und packt seine Bindungen, Hostseite, Eisgelände und Gefechtskarte in `target/wasm-dist/`. Standardmäßig wird das `wasm`-Profil verwendet, das Spieler herunterladen: optimiert für Größe, fettes LTO, eine Codegen-Einheit und keine Symbolnamen; Die Erstellung dauert um ein Vielfaches länger (am 09.11.2026 war der Einzelspieler-Wasm 16,5 MB groß, 4,6 MB komprimiert mit Brotli, gegenüber 45,6 MB und 10,3 MB mit `fast`). Verwenden Sie beim Bearbeiten `--profile fast` oder `--profile release`. Es überprüft, ob die Bindungs-CLI mit der Sperrdatei übereinstimmt, und legt einen 8-MiB-Wasm-Stack für die Engine fest. Außerdem wird zuerst `src/bin/snapshot-layout.rs` für den Host erstellt: Die Browser-Engine kompiliert die Layout-ID des gespeicherten Spiels (`VERA20K_SNAPSHOT_LAYOUT`), anstatt ihre gespeicherten Typen zur Laufzeit zu verfolgen. Desktop-Artefakttypen, Standardfunktionen und Build-Befehle bleiben unverändert.

Die Browser-Engine bettet keine der gebündelten Schriftarten der Benutzeroberfläche ein. Sie (Noto Sans, Noto Sans CJK und 19 Skriptschriften, ca. 30 MB) und die CJK-Glyphentabelle von Unifont werden mit ihren Lizenzen nach `pkg/fonts/` kopiert. Die Engine beginnt, Noto Sans und die Glyphentabelle abzurufen, die die fehlenden Buchstaben von GAME.FNT zeichnen, sobald sie geladen wird. Der Host wartet auf `fonts_ready()`, bevor er `start_game` oder `start_spawn` anruft. Es ruft jede andere Schriftart ab, wenn der Text zum ersten Mal nur ein Zeichen benötigt, das von dieser Schriftart gezeichnet wird, z. B. ein thailändischer Name in einem Chat. Ein Host, der das Paket bereitstellt, muss auch diesen Ordner bereitstellen. Jede URL trägt die Version ihrer Datei, sodass ein Browser die Schriftarten über Engine-Updates hinweg behält. Jeder Host sollte neben den Bindungen auch `pkg/Terrain/vera_ice.mix` und `pkg/Terrain/vera_ice_tiles.ini` bedienen. Das gleiche `fonts_ready()`-Versprechen wartet darauf, dass die Engine sie vor dem Start in `/Terrain/` abruft. Warten Sie, bevor Sie eine Karte ebenfalls mit `VeraIce=yes` prüfen. Andere Karten können gestartet werden, wenn diese Dateien fehlen. Die Engine legt im Browser-Build kein Fenstersymbol fest.

Für den optionalen Online-Build:

```sh
python3 tools/wasm/build.py --network
WS_PROXY_URL=wss://gateway.example.com python3 tools/wasm/build.py --network
```

`--network` wählt `--features wasm-net` aus. `WS_PROXY_URL` wird in diesen Build kompiliert und ist standardmäßig `wss://wss.vera20k.com`; Um es zu ändern, ist ein Neuaufbau erforderlich. Ein `-SPAWN`-Start kann sein eigenes Gateway mit `[Relay] GatewayUrl` benennen, das Vorrang für den Relay-Verkehr dieses Spiels hat. Die integrierte Lobby- und LAN-Signalisierung verwendet immer den kompilierten Ursprung. Geben Sie einen vollständigen Ursprung ohne Pfad, Abfrage, Fragment oder Anmeldeinformationen an. Nur Loopback-Entwicklungsadressen dürfen `ws://` verwenden, zum Beispiel `WS_PROXY_URL=ws://localhost:8788`. Desktop- und Einzelspieler-Browser-Builds verwenden diese Einstellung nicht. Beide Modi schreiben `target/wasm-dist/`; Durch die Neuerstellung des Einzelspielerpakets werden das Nur-Netzwerk-JavaScript und die Importe entfernt.

Das Online-Paket erfordert ein separat laufendes [WS/UDP gateway](../tools/wasm/gateway/README.md). Die Standarddomäne ist eine Build-Einstellung und keine Bereitstellungsgarantie. Das Gateway leitet jede binäre WS-Nachricht als ein unverändertes UDP-Datagramm weiter und leitet bestehende HTTPS-Lobby-Anfragen weiter. Die ursprünglichen Spielprotokolle und Server bleiben unverändert. Siehe [network implementation](wasm-net.en.md) für Eigentumsrechte, Kompilierungsgrenzen und Laufzeitakzeptanzanforderungen.

Der entsprechende Kompilierungsbefehl (ohne JS-Paketierung) lautet:

```sh
python3 -m tools.cargo_run -- rustc -p vera20k --lib \
  --target wasm32-unknown-unknown --no-default-features --features wasm \
  --profile fast --locked --crate-type cdylib -- -C link-arg=-zstack-size=8388608
```

## Lokale Vorschau <a id="local-preview"></a>

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/wasm-dist
```

Öffnen Sie `http://localhost:8000` in einem Browser mit WebGPU oder WebGL2. Die Seite erfordert einen sicheren Kontext (HTTPS oder localhost). Wählen Sie einen extrahierten Einzelhandelsressourcenordner für Yuri's Revenge aus und klicken Sie dann auf Start. Der Einzelspieler-Host liest diese Dateien lokal. Beim Online-Spielen kann die ausgewählte Karte über das bestehende Kartenübertragungsprotokoll geteilt werden, während andere Einzelhandelsressourcen lokal bleiben. Mit diesem Klick wird Audio vorbereitet, um die Autoplay-Richtlinien des Browsers zu erfüllen. Ressourcenbytes werden im Speicher gehalten, daher benötigen große Installationen erheblichen Browserspeicher.

Der Host installiert `Maps/Arctic_Circle_16_Ice_Passages.map` bei der ersten Verwendung im Browserprofil. Stellen Sie den Ordner `Maps/` neben der Seite bereit. Die Änderungen und Löschungen der Spieler bleiben über alle Besuche hinweg bestehen.

Der Host stellt Einstellungen/Speicherschreibvorgänge in IndexedDB für diesen Ursprung wieder her und stellt sie in die Warteschlange. Auf der Seite werden Speicherfehler und ausstehende Schreibvorgänge angezeigt. Die Engine schreibt den Speicher vollständig, bevor die asynchrone Speichertransaktion abgeschlossen ist. Warten Sie auf den gespeicherten Status, bevor Sie schließen. Durch das Löschen der Site-Daten werden diese Kopien entfernt. Persistenzrückrufe melden nur `/saves/`, was `restore_user_file` akzeptiert. Die bereitgestellte Seite registriert auch das separate `set_replay_callback((name, bytes) => ...)` und speichert nur das letzte geschlossene Diagnosewiedergabesegment in einer separaten IndexedDB-Datenbank auf diesem Ursprung. Laden Sie die neueste Version von **Lokale Diagnosewiederholungen** herunter. Diese Dateien werden niemals in der Engine wiederhergestellt oder hochgeladen. Der normale Ausgang wartet auf beide Warteschlangen. Ein benutzerdefinierter Host, der keinen Replay-Callback registriert, verwirft diese Segmente. Importierte Einzelhandelsressourcen werden nicht beibehalten; sie werden bei jedem Besuch erneut gelesen. Wenn der Browser über die Dateisystemzugriffs-API verfügt (Chrome, Edge), behält der Launcher ein Lese-Handle für den ausgewählten Ordner in einer separaten `vera20k-wasm-launcher`-Datenbank und bietet beim nächsten Besuch mit einem Klick „Weiter“ an; andere Browser fragen erneut nach dem Ordner.

## Multithread-Build (experimentell) <a id="multi-threaded-build-experimental"></a>

`--threads` führt jeden Tick auf einem Simulations-Web-Worker neben der Auslosung und dessen parallele Arbeit auf einem Rayon-Pool von Web-Workern aus. Es wird mit `--network` und `--lan` kombiniert und muss jede Nacht angepinnt werden, da die Standardbibliothek mit Wasm-Atomics neu erstellt werden muss. Desktop- und Standardbrowser-Builds bleiben stabil. Die Option bleibt außerhalb von [build check](Networking.md#build-check): Ein Thread-Paket spielt mit demselben Paket, das ohne es erstellt wurde.

```sh
rustup toolchain install nightly-2026-10-15 --profile minimal --component rust-src --target wasm32-unknown-unknown
python3 tools/wasm/build.py --threads
python3 tools/wasm/serve.py
```

Shared Memory erfordert eine ursprungsübergreifende Isolierung, daher muss die Seite mit `Cross-Origin-Opener-Policy: same-origin` und `Cross-Origin-Embedder-Policy: require-corp` bereitgestellt werden. `serve.py` sendet beide; Bei einem einfachen `http.server` ist dies nicht der Fall, und die Hostseite meldet dann die fehlenden Header, wenn der Pool nicht gestartet werden kann. Andere Hosts müssen sie ebenfalls senden und nach `init()` auf `initThreadPool(workers)` warten; Ohne diesen Aufruf führt das Paket die Simulationsarbeit seriell im Hauptthread aus.

Rendering, Audio, Eingabe und die Netzwerksitzung bleiben im Hauptthread, der nie auf einen anderen Thread wartet, da es beim Warten dort zu Traps kommt. Eine Seite kann neben der Zeichnung auch Ticks für einen Simulationsarbeiter ausführen, wie es der Desktop-Simulationsthread tut ([The browser](sim-thread.md#the-browser)). Standardmäßig ist es deaktiviert: Rufen Sie `set_simulation_thread("1")` vor `start_game` oder `start_spawn` auf (der bereitgestellte Host übernimmt `?simulation-thread=1`). Ein Frame geht dann an den Worker, wenn sein Tick mehr kostet als die Veröffentlichung des Frames; `"always"` leiht dem Arbeiter jeden Rahmen, den er ertragen kann, und `"0"` hält ihn fern. Während ein Häkchen ausgeführt wird, zeichnet die Seite den zuletzt veröffentlichten Frame und hält Fensterereignisse zurück, bis das Häkchen wieder gesetzt ist. Frames, die im Hauptthread laufen (alle bei ausgeschaltetem Worker; andernfalls folgt ein weiterer Catch-up-Frame, Wiedergabeen und Netzwerkwiederherstellungen), drehen sich, während der Pool funktioniert, und führen in der Zwischenzeit keinen Engine-Code aus. Die Ergebnisse hängen nicht von der Poolgröße oder davon ab, wo ein Tick ausgeführt wurde. Eine Panik oder Falle beim Simulationsarbeiter oder eine Panik bei einem Poolarbeiter während seines Ticks wird im nächsten Frame als `engine-error` gemeldet; Eine auf einem Pool-Worker während eines Haupt-Thread-Ticks lässt den Haupt-Thread rotieren, sodass die Registerkarte stattdessen einfriert.

## Kompatibilitätsgrenze <a id="compatibility-boundary"></a>

Alle Browser-Implementierungen erfordern sowohl die `wasm` Cargo-Funktion als auch das `wasm32-unknown-unknown`-Ziel. Durch die Aktivierung von `wasm` auf einem Desktop-Ziel werden weiterhin die Desktop-Implementierungen ausgewählt. Ein Browser-Build ohne `wasm` wird abgelehnt.

- `util::time` exportiert die vorhandenen Standarduhren auf dem Desktop und `web-time` im Browser erneut; Simulations-Tick- und RNG-Algorithmen bleiben unverändert.
- `util::file_system` exportiert Standarddateivorgänge erneut auf dem Desktop. Browser-Importe live unter `/retail`, Mods unter `/mods/<folder>`, Speicherungen unter `/saves` und Profile unter `/saves/profile`; MIX-Archive teilen importierte Bytes anstelle der Speicherzuordnung.
- Die Browserarbeit läuft seriell über die vorhandene Parallelarbeitsschnittstelle. Native Rayon- und Worker-Thread-Pfade bleiben auf dem Desktop ausgewählt.
- GPU-Erfassungserträge durch die vorhandenen Initialisierungsjobs. Beim Rendern werden ein Offscreen-sRGB-Rahmen und ein Canvas-Präsentationsdurchgang verwendet. Browser-Textur-Uploads blockieren nicht das Warten auf den GPU-Abschluss.
- Ohne einen WebGPU-Adapter greift der Browser-Build auf WebGL2 zurück. WebGL2 hat keine Speicherpuffer, berechnet oder reinterpretiert Texturansichten, daher wählen die Renderer, die sie verwenden, dort Renderzieläquivalente aus (`render::webgl`, `gpu::webgl_fallback`); jedes andere Gerät behält seinen Weg. Ein nativer Test übersetzt seine Shader in GLSL ES 3.00 und `VERA20K_TEST_WEBGL_FALLBACK=1` führt die GPU-Goldens durch seine Durchgänge auf einem nativen Gerät aus.
- Der Browsereintrag stellt eine Leinwand, Statusrückrufe und Speicherrückrufe bereit; Die vorhandene App behält die Start- und Match-Lifecycle-Eigentumsrechte.

Nur `wasm-net` ermöglicht zusammen mit dem Browserziel Fetch, WS-Sockets und verzögerte Netzwerkladewartezeiten. Desktop-Builds, einschließlich derjenigen, die `wasm-net` aktivieren, behalten natives UDP bei und blockieren HTTPS und Thread-Planung. Das `wasm`-Einzelspielerpaket gibt immer noch einen expliziten nicht unterstützten Fehler an Netzwerkeintrittspunkten zurück. Browser-LAN-Erkennung und direkte UDP-Verbindungen werden nicht unterstützt.

Das Dialogfeld „Karte generieren“, das in einem eigenen Thread generiert, und die synchrone GPU-Screenshot/-Erfassung sind im Browser ebenfalls nicht verfügbar. Dies gilt auch für die Zeile „Online-Karten“ von „Choose Map“ und die Spielerzahlen auf der Online-Anmeldeseite, die das Spiel in eigenen Threads aus der Lobby liest (`src/app/worker.rs`). Eine Seite erstellt eine zufällige Map-Datei mit `generate_map(input)` statt ([random maps](spawn.md#random-maps)): Auf dem Thread-Paket mit gestartetem Pool wird es auf einem Pool-Worker ausgeführt, andernfalls auf dem Thread der Seite. Tastenkombinationen für verschobene Satzzeichen auf Tastaturlayouts außerhalb der USA werden nicht vollständig zugeordnet. Bei Chat-Änderungen wird der Text der Eingabemethode durch einen versteckten Textbereich geleitet, den die Engine der Seite hinzufügt, während einer aktiv ist (`src/web/ime.rs`), sodass eine Hostseite kein Markup dafür benötigt. Große Atlas-Arbeiten und synchrone Speichervorbereitungen können die Browser-Ereignisschleife weiterhin aufhalten; Die Laufzeit-/Leistungsvalidierung ist hervorragend.

## Schecks <a id="checks"></a>

```sh
python3 -m unittest tools.tests.test_cargo_run
python3 -m tools.cargo_run -- test -p vera20k-core --lib --features wasm util::file_system::tests
python3 -m tools.cargo_run -- test -p vera20k-core --lib --features wasm sim::parallel_web_tests
python3 -m tools.cargo_run -- check -p vera20k --lib --bins
python3 -m tools.cargo_run -- check -p vera20k --lib --bins --features wasm
node --test tools/wasm/tests/*.test.cjs
npm --prefix tools/wasm/gateway ci
npm --prefix tools/wasm/gateway test
python3 -m unittest tools.tests.test_wasm_build
```

Die Speicher-Dateisystem-Tests prüfen verschachtelte Ressourcen, gemeinsam genutzte Archivbytes, fehlende Dateien, Verzeichniserstellung, exklusive Speichererstellung und wiederhergestellte Änderungszeiten. Der Serienarbeitstest vergleicht geordnete Ergebnisse mit der nativen Ausführung. Der separate manuelle Wasm-Workflow bündelt Einzelspieler- und Online-Builds, ohne die Desktop-Workflows zu ändern. Netzwerkprüfungen umfassen Transportgrenzen und Plattformisolation; Vollständige Browser/Browser- und Browser/Desktop-Matches, Konvergenz, Wiederverbindung und Wiedereintritt nach dem Match erfordern tatsächliche Spieltests. Für vom Browser gerenderte Ausgabe, Audio, dauerhaftes Neuladen und Speichern/Laden ist ebenfalls eine Laufzeitvalidierung erforderlich.

## Rückrufe im Lebenszyklus <a id="lifecycle-callbacks"></a>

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

- `match-ended`: ein Ereignis für jedes installierte Spiel, das über die Szenario-Ausstiegspfade (Sieg/Niederlage, Abbruch, Verbindungsabbruch oder Motorabschaltung) endet. `match` enthält `result`, `exit_code`, `mode`, `match_id`, `source_index`, `frames`, `duration_seconds`, `opponents_left` und nullable `reason` unter Verwendung des vorhandenen Vokabulars für externe Startergebnisse sowie nullable `network_quality` (siehe unten). Es enthält außerdem `map` (die verbrauchte Kartenquelle), nullbares `map_name` (das `[Basic] Name` der Karte; Einzelhandels-Multiplayer-Karten haben normalerweise keines), `local_house` (den Simulationsnamen des lokalen Hauses), eine Dezimalzeichenfolge `seed` und nullbares `scores`. Partiturzeilen enthalten `house`, `country`, `survived`, `kills`, `losses`, `built`, `raw_score` und `score`; Sie lesen den endgültigen Schnappschuss der Simulation ohne neue RNG-Zeichnungen. `scores: null` bedeutet, dass kein Terminal-Score-Snapshot erstellt wurde, einschließlich Abbruch- und Kooperationspfaden. `network_quality` ist nur bei einem Online-Staffelspiel anwesend: Der Bericht, den `finish` eines Lobbyspiels trägt (`network_quality` in `docs/lobby-protocol.md`). Der Bericht eines Beobachters kann auch `failure` `watch_desync` oder `watch_lost` nennen; Ein Beobachter sendet kein `finish`, daher werden sie in der Liste weggelassen. Dies sind Beobachtungen dieses Klienten, die wie im Zeitraffer beobachtet wurden; Desktop `-SPAWN` schreibt dasselbe Objekt in `spawn_result.json` und jeder Client protokolliert es einmal als `Network quality:`, wenn die Übereinstimmung seinen Transport zurückgibt. Gewöhnliche Menüstarts behalten ihren normalen Punktestand/Menüablauf bei. Ein Neustart der Kampagne beendet das Spiel als `quit`; Durch das Laden eines gespeicherten Spiels aus einem Spiel wird es ohne `match-ended` ersetzt.
- `engine-exited`: ein Terminalereignis nach dem Herunterfahren der Anwendung, mit `reason: "quit" | "match-ended" | "error"` und nullbarem Fehlertext. Fehlende Asset-Fehler behalten ihre Fehlermeldung, wenn der Spieler auf „Beenden“ drückt. Ein Startfehler vor Beginn eines Spiels gibt kein fiktives `match-ended` aus.
- `engine-error`: eine Best-Effort-Panikbenachrichtigung mit Fehlertext. Es verspricht keinen geordneten Abriss. Eine Browserbeendigung oder eine Wasm-Trap, die nie den Panic-Hook erreicht, können keinen Rückruf garantieren.

Bei einem Start von `start_spawn` werden die Schaltfläche „Weiter“ auf dem Ergebnisbildschirm und die Fortsetzung der Kampagne übersprungen. Es friert sein Ergebnis ein, schließt die bestehende Bereinigung zum Beenden/Verlassen des Netzwerks ab, liefert `match-ended` und fordert sofort das Herunterfahren des Motors an; `engine-exited` folgt. Die alte Statusbenachrichtigung `spawn:finished:<json>` bleibt einmalig für bestehende Ergebniskonsumenten erhalten. Ein für `ExpectedRulesDigest` abgelehnter Start fügt diesem Bericht `"failure": "rules_mismatch"` und `rules_parts` des Spiels hinzu ([rules parts](spawn.md#rules-parts)).

Sobald `engine-exited` zurückgekehrt ist, kann dieselbe Seite `start_spawn` erneut aufrufen: Importieren Sie die Dateien des nächsten Starts mit `import_spawn_file`, rufen Sie `prepare_audio` auf und übergeben Sie eine neue Leinwand. Die importierten Einzelhandelsdateien bleiben erhalten, daher wird `import_file` abgelehnt und das Ändern des Spielordners erfordert eine neue Seite; `restore_user_file`, `version`, `probe` und `generate_map` funktionieren zwischen den Starts, und bei jedem Start werden die Einstellungen neu gelesen. Die Ausgabe `AudioContext` bleibt ebenfalls erhalten, sodass für einen späteren Start keine neue Benutzergeste erforderlich ist. Die Dateien eines Starts unter `/spawn` werden beim Beenden entfernt. `can_start_spawn()` gibt an, ob ein weiterer Start gestartet werden kann. Es bleibt falsch, während ein Spiel läuft, nach `start_game` und nach einer Panik, die alle eine neue Seite/Instanz benötigen. Der lineare Speicher schrumpft nie, daher möchte ein Host möglicherweise auch eine neue Seite, sobald sich `memory.buffer.byteLength` der 4-GiB-Grenze nähert.

### Mods und Importe in Teilen <a id="mods-and-imports-in-parts"></a>

Der Browser-Build spielt einen Mod ab, wie es der Desktop tut (`app::mods`, docs/modding.md): Seine Dateien lesen sich, als ob sie oben auf den Spielordner kopiert würden. Die Seite hat keinen eigenen Mods-Ordner, daher bringt sie den Mod zum Abspielen:

- `import_mod_file(folder, name, bytes)` legt eine Datei eines Mods unter `/mods/<folder>/<name>` ab. Zwischen den Starts, als `import_spawn_file`.
- `set_mod(folder)` wählt den Mod aus, der als nächstes von `start_spawn`, `start_game` oder `probe` abgespielt wird (`null` für keinen). Es handelt sich um config.tomls `[paths] mod` auf dem Desktop. Ein fehlender Ordner oder ein `Needs=` über dieser Version startet also das Originalspiel und gibt den Grund an. `probe` meldet dann die Regelübersicht und Kampagnen des Mods.
- `remove_mod(folder)` löscht die Dateien eines Mods aus dem Engine-Speicher, bevor ein anderer importiert wird. Der lineare Speicher wird nicht verkleinert, aber beim nächsten Import wird er wiederverwendet.
- Eine Seite spielt in einem Spiel einen Mod und im nächsten einen anderen oder gar keinen. Bei jedem Start wird der Kartenordner des Mods neu gesetzt (`map::source::set_mod_dir`). Der Startdatensatz des Desktops (`mod-start.txt`) wird nicht gespeichert: Ein Start, der stirbt, beendet die Seite.

Jede Datei kann auch in Teilen ankommen, sodass eine große Datei nicht vollständig sowohl in der Seite als auch in der Engine gehalten werden muss: `import_begin(kind, name, length)` legt die Bytes im Engine-Speicher beiseite, wobei `kind` `"retail"`, `"spawn"` oder `"mod:<folder>"` nach denselben Regeln wie die drei Importaufrufe erfolgt; `import_part(bytes)` füllt sie der Reihe nach aus und gibt `true` zurück, sobald der letzte Teil die Datei gespeichert hat. Eine Seite kann zwischen Teilen nachgeben, so dass die eigene Fortschrittsanzeige weiter gezeichnet wird.

Der Aufruf „Start“ aus einem Lebenszyklusrückruf wird abgelehnt. Rückrufausnahmen verhindern das Herunterfahren nicht. Zurückgegebene Versprechen werden von Rust nicht erwartet.

Nach `engine-exited` sendet auch ein gestarteter Motor den Status `Exited`. Der bereitgestellte Host verwendet diesen Status: Er verbirgt das Spiel, wartet auf ausstehende IndexedDB-Schreibvorgänge und versucht dann, die Registerkarte zu schließen, wobei eine Warnung sichtbar bleibt, wenn der Speicher fehlschlägt. Eine Hosting-Website kann stattdessen zu ihrer eigenen Lobby zurückkehren, sobald die Speicherung abgeschlossen ist. Durch das Neuladen werden importierte Einzelhandelsbytes verworfen. Beim Beenden der Engine wird das Audiosignal des Browsers angehalten. Allein das Stoppen von winit würde WebAudio am Leben lassen. Desktop-Start, Scores, Prozess-Exit-Codes und Ergebnisdatei-Schreibvorgänge bleiben unverändert.
