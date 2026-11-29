---
layout: default
title: "Simulationsthread"
lang: de
---

# Simulationsthread <a id="simulation-thread"></a>

[English](../sim-thread.md) · [简体中文](../zh-CN/sim-thread.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ziel: Führen Sie die Simulation in einem eigenen Thread aus, damit die Zeichnung ihre Framerate beibehält, wenn ein Tick mehr kostet als das Framebudget. In einem 1v29-Gefecht kostet ein Tick bei etwa 2.000 Objekten etwa 25 ms gegenüber einem 22-ms-Schritt. Als sich Tick und Draw den Hauptthread teilten, sank die Bildrate auf etwa 30. Mit einem eigenen Thread verlangsamt eine langsame Simulation nur die Spielzeit: Die Kamera, der Cursor und die Benutzeroberfläche behalten die Bildrate bei, während sich Objekte einmal pro Tick bewegen, da sie immer ihren aktuellen Zustand zeichnen (`RenderPose`).

Dadurch ändert sich nichts am Gameplay. Jede Phase muss `sim-bench --frame-hashes` Frame für Frame identisch halten.

## Wo der Hauptthread gekoppelt ist <a id="where-the-main-thread-coupled"></a>

Der Ausgangspunkt vor Phase 0; Die folgenden Phasen nehmen sie auseinander.

1. **Frame-Schleife** (`app/frame.rs` `render_frame`). Für jeden Frame bereitet es die Interpolation vor, führt dann `service_match_runtime` aus und zeichnet dann. Aufholvorgänge dauern bis zu 8 Ticks oder 8 ms pro Frame (`frame_pacer.rs` `permits_catch_up`). Ein ausgeblendetes Fenster tickt weiter, ohne dass es gezeichnet wird (`handler.rs` `about_to_wait`).
2. **Mid-Tick-Client-Effekte** (`sim/world/frame_effects.rs`, implementiert von `app/match_runtime/frame_effects.rs` `FrameClientBoundary`). Diese laufen in nativer Befehl *innerhalb* eines Ticks ab und können nicht zu Post-Tick-Ereignissen werden:
   - `SoundBoundary` spielt den erreichten Sound-Präfix sofort ab. Gattling Stop muss vor der Hauptauslosung von Report beendet sein, wie in gamemd, wo Sound und Simulation einen Haupt-RNG teilen.
   - `OutcomeWaitBoundary` lässt `HouseClass::Update` (`4F860F`/`4F8736`) auf die EVA-Stimme warten. Der Frame wird angehalten, bis Vox inaktiv ist.
   - `LocalPlanningBoundary::leave_planning` gibt einen Befehl in den laufenden Frame zurück (`House4FC1EE`).
   - `NetworkCommandBoundary` ist der native `Queue_AI`-Austausch und die Prüfsummenaufzeichnung und der Vergleich, beide innerhalb des Rahmens.
   - Die verbleibenden Effekte sind der Radarverfügbarkeitssetzer, das Anhalten und Fortsetzen des Szenarios, der Produktionsstreifen und das Speichern von `before_logic`.
3. **Zeichnung liest den Live-Zustand.** Ungefähr 86 Nicht-Teststandorte in `app/presentation` lesen `SimRuntime` direkt: Entitäten, Anzeigeebenen, Nebel, Gelände, Überlagerungen, Animationen, Partikel, Projektile und Häuser. Bei der Interpolation werden nur vorherige und aktuelle Posen beibehalten. `Simulation` ist nicht `Clone`.
4. **Die App schreibt die Simulation außerhalb des Häkchens** an etwa 54 Standorten in 19 Dateien:
   - Befehle gehen in die eigene Warteschlange der Simulation und werden aus Live-Lesevorgängen codiert.
   - Auswahlblitze und Stimmen;
   - Debug- und Cheat-Tools;
   - Anhalten, Speichern, Laden und Wiederherstellen;
   - Netzabgänge.

## Keine Hindernisse <a id="not-obstacles"></a>

- `SimRuntime` ist `Send`. Eine Assertion zur Kompilierungszeit in `sim/runtime.rs` sorgt dafür, dass dies so bleibt. `src/sim` enthält kein `Rc`; seine `thread_local!`s sind Test- und Trace-Hooks.
- Die Besitzer der Mid-Tick-Effekte sind ebenfalls `Send`: `SfxPlayer`, `SoundEventQueue`, `MatchSession`, `LiveCommandSession`, `PlanningInputState`, `SelectionState`, `ClientRadarEvents` und `ScenarioPauseClock`. Eine Sonde zur Kompilierungszeit überprüfte dies, als dieser Plan geschrieben wurde. Phase 1 sollte es dahingehend bestätigen, wohin es sie bewegt.
- Der Haupt-RNG des Prozesses wird außerhalb von Speichern und dem Status-Hash gespeichert. Die Zelle der App (`sim/rng.rs` `MainRng`) ist `Arc<Mutex<_>>` und wird im Haupt-Thread und im Audio-Ausgabe-Thread gezeichnet; Die Simulation besitzt ihr Main als einfaches `SimRng`. Lediglich der Befehl der Präsentationszüge (Stimmen, Laser-Jitter) kann sich von einem Single-Threaded-Lauf unterscheiden.
- Befehle sind bereits nach Frame geplant, sodass Wiedergabeen und Lockstep nicht davon abhängen, wann der Hauptthread sie übermittelt.

## Planen <a id="plan"></a>

### Phase 0: Beim Zeichnen wird die Simulation nie geschrieben <a id="phase-0-drawing-never-writes-the-simulation"></a>

- [x] Die Hauptauslosungen benötigen eine gemeinsame Referenz (`app::state::process_main_draws`).
- [x] Radar-Geländemarkierungen verlassen die Simulation einmal pro Frame (`SimRuntime::take_radar_terrain_dirty`, `App::drain_radar_terrain_marks`). Der `RadarTerrainBacklog` der Minikarte besitzt Wiedergabesversuche und Bestätigungen.
- [x] `SimRuntime: Send` wird zur Kompilierungszeit aktiviert.
- [x] Kein `sim_runtime.as_mut()` verbleibt unter `app/presentation` oder `render`.
- [x] Das Zeichnen kann die Objekte der Live-Welt nicht erreichen: Es liest den Präsentationsrahmen und die Weltkopie (Phase 2) und Debug-Builds zeichnen jeden Rahmen aus einer Kopie, deren Entitätsspeicher bei einem Lesevorgang in Panik gerät. `render_game` selbst nimmt immer noch `&mut AppState` an.

### Phase 1: ein Häkchen, das keinen App-Status übernimmt <a id="phase-1-a-tick-that-borrows-no-app-state"></a>

Der Host lebt so lange wie der Prozess, wie der Thread, zu dem er wird. Mehrere Besitzer, die ein Tick erreicht, sind Prozessglobale in GameMD, sodass sie den Start und das Laden überleben: Der Prüfsummenring `B04474` ist eins. Ein Wirt, der mit jedem Szenario lebte und starb, konnte sie nicht halten.

Das Verschieben aller Client-Besitzer auf den Host funktioniert nicht: Der Soundplayer, der Netzwerktransport und der Eingabestatus werden mit Menüs, der Lobby und der Benutzeroberfläche geteilt. Stattdessen übernimmt ein Tick, der im Simulationsthread ausgeführt wird, vor dem Start das, was er von diesen Eigentümern liest. Es zeichnet auf, was es schreibt, und der Hauptthread wendet den Datensatz anschließend in der folgenden Befehl an (`app/match_runtime/deferred_effects.rs`):

- **Ton** wird nicht mitten im Tick geliefert. Das Rahmenende spielt bereits alle Sounds ab, die das Häkchen nicht geliefert hat, und aktualisiert die Loop-Soundpositionen.
- **Der Radarverfügbarkeitshinweis, die Freigabeanforderung des Produktionsstreifens und der Ares-Kopfgeldtext** werden aufgezeichnet und dann der Reihe nach nach dem Häkchen angewendet.
- **Planungsmodus**: Die Flagge wird vor dem Tick genommen. Beim Verlassen wird das gleiche PLANCOMMIT (`planning_mode::plan_commit_command`) ausgegeben, und der Hauptthread verlässt nach dem Häkchen seinen eigenen Planer.
- **Die Ergebnis-Stimme-Wartezeit** fragt eine Kopie der Wartezeit mit dem Sprachstatus ab, der vor dem Häkchen eingenommen wurde. Es bewegt sich nur die Wandzeit.
- **Szenario-Pause- und Resume-Effekte** gehen zum `apply_trigger_effects` des Frame-Endes, wie auf dem Headless-Pfad.

Nur die Präsentationsreihenfolge wird verschoben: Töne und der Radarhinweis folgen dem Häkchen, anstatt sich mit ihm zu verschränken. Die Wiedergabeswiedergabe, das anfängliche Speichern einer Kampagne und der Befehlsbeobachtung benötigen weiterhin die verliehenen Besitzer. Diese Frames bleiben auf dem Ausleihpfad (`DeferredClientEffects::applies`). Der `Queue_AI`-Austausch eines Netzwerkrahmens benötigt die Live-Sitzung; Phase 5 übergibt es zurück an den Hauptthread.

Erledigt:

- [x] `MatchState::sim_runtime` ist die Prozesslebensdauer `SimHost` (`app/match_runtime/sim_host.rs`), die `Option<SimRuntime>` enthält.
  - Lesevorgänge dauern `runtime()`.
  - Jeder Schreibvorgang benennt seine Route durch `write_sim(SimWrite::…)`.
  - Der Tick nimmt seine Teile durch `tick_parts()` auf.
- [x] Der Prüfsummenverlauf wurde von `MatchSession` auf den Host verschoben.
- [x] Verzögerte Clienteffekte: Jeder Frame, den der Simulationsthread aufnehmen kann, nutzt sie. In einem versteckten 1v29-Client-Lauf sind die Status-Hashes bei jedem gemeinsamen Tick von 1 bis 9000 mit und ohne identisch.
- [x] Das Radargelände wird für jede geänderte Zelle aktualisiert, anstatt die gesamte Oberfläche neu zu zeichnen.
  - Bei einem versteckten 1v29-Client-Lauf mit 600–800 Objekten sank die Frame-Zeit von 22,9 ms auf 14,5 ms und die Renderzeit von 10,5 ms auf 3,7 ms.
  - Das Häkchen nimmt jetzt den größten Teil jedes Frames ein.

### Phase 2: Beim Zeichnen wird eine Momentaufnahme gelesen, niemals die lebendige Welt <a id="phase-2-drawing-reads-a-snapshot-never-the-live-world"></a>

Drawing liest zwei Dinge, die beide dem Hauptthread gehören, und teilt keinen Speicher mit der Welt, die der Simulationsthread tickt:

- **Der Präsentationsrahmen** (`app/presentation/frame.rs`, `PresentationFrame`): ein `ObjectRecord` pro gespeichertem Objekt. Ein Datensatz speichert den Status des Objekts unter den eigenen Namen von `GameEntity`, so dass ein Schublader einen Datensatz liest, während er das Objekt liest, und außerdem, für welche Lesung er mehr von der Welt benötigt, was bei der Erfassung durch dieselben Funktionen beantwortet wird, die ein Draw aufgerufen hat: die Sicht des lokalen Spielers darauf (`Seen`), seine Platzierung (`Place`), seinen Statusstreifen (`ui_overlays::HudFacts`), seine Radarfakten (`frame_scene`) und die rahmenweiten Teile (Animationskoordinaten, Eingaben der Seitenleiste und der Sounds, Scheinwerfer, Planungsdiagramm). Werte, die nur den Datensatz und die Weltkopie (die Foot-Zeichnungstiefe) benötigen, werden berechnet, wenn ein Objekt gezeichnet wird. `SimHost::frame` erfasst es von der Heimatwelt beim ersten Lesen nach einem Schreibvorgang und `SimHost::lend` bevor ein Tick geht.
- **Die Weltkopie** (`SimRuntime::presentation_copy`): die Welt ohne ihre Objekte. Es lässt die Objekte weg (sein Entitätsspeicher ist `EntityStore::detached`, der bei einem Lesevorgang in Debug-Builds in Panik gerät, so dass in jedem Draw eine Schublade angezeigt wird, die immer noch nach einem Objekt greift), die Zonen- und Pfadraster, die Team-Skript-VM, die räumlichen Bedrohungsraster der Häuser und die anderen reinen Status-Gameplay-Lesevorgänge. Sein Nebel ist nur der des lokalen Spielers (`FogState::presentation_copy`), dessen Leichentuchwissen, wie sein Gelände, Überlagerungen, Flecken, Geländeobjekte, Interner- und Besatzungsgitter, die vorherige Kopie ist, die auf den neuesten Stand gebracht wurde, indem nur die Brocken kopiert wurden, die durch einen Schreibvorgang geändert wurden (`util::synced`); Der Klon des Rests und die Nebelkopie werden gleichzeitig neben diesen Synchronisierungen ausgeführt. Seine Dummy-Zelle, sein Verbündeter-Graph und sein Haupt-RNG sind eigenständig. Release-Builds nehmen es, wenn ein Tick verliehen wird; Debug erstellt mit jedem Frame, daher liest jede Testzeichnung die Ansicht eines verliehenen Ticks.

Der Haupt-RNG der App ist eine eigene Zelle aus der Installation eines Szenarios auf (`Simulation::install_fresh_process_main`); Die Simulation zieht ihren eigenen Generator über `&mut`. Main ist außerhalb von Saves und dem Hash: Nur die zufällige Sprachwiedergabe kann sich von gamemd unterscheiden.

Fragen pro Frame, die der Cursor an die Live-Welt stellt (Aktion, Hover, Fährenvorschau, Planungs-Hover), werden mit der Heimatwelt beantwortet und für die Ziehungen neben einem verliehenen Häkchen (`sim_host::home_answer`) aufbewahrt. Wenn jeder Frame ausgeliehen ist, findet kein Unentschieden die Heimat der Welt, also wird jeder auch gefragt, kurz bevor ein Tick geht (`cursor::answer_kept_questions`), ebenso wie die Gebäudeplatzierungsvorschau, die die Pässe neben dem Tick behalten: Alle sind höchstens einen Tick zu spät. Eine Atlasaktualisierung neben einer Zecke (eine damals veröffentlichte Entwicklung) wartet auf den Schwanz der Zecke.

Die Live-Welt und ihre Präsentationskopie teilen `SimResources`, während das Spiel läuft. Es enthält die Regeln und die Geländevorlage. Die Regeln besitzen die von Simulation und Zeichnung verwendeten Overlay-Typen. Nach einem Offline-Gefecht schreibt der Setup-Dialog die aktuellen Länder in die Regeln der beibehaltenen Welt ein. Der Host gibt die Referenz der Kopie frei, bevor er diese Welt zum Schreiben zurückgibt. Der erfasste Frame enthält keinen Inhalt: Er sortiert seine Anzeigereihenfolge bei der Erfassung.

Was der Schnappschuss kostet im Hauptthread:

- Die Datensätze, die Anzeigereihenfolge, die Koordinaten der Animationen, die Fallschirme und die Kontrollgruppen werden im Worker-Pool erfasst, während der Szenenrahmen im aufrufenden Thread erfasst wird. Ein Datensatz fragt nur, was in einer Schublade dieses Objekts steht: eine Aktionszeile nur für ein ausgewähltes oder psychisch erkanntes Objekt, die Luftangriffsfarbe nur für eine Struktur, die Ladung eines Carryalls nur für ein Flugzeug, die Gedankenkontrollzählung nur für einen Eroberungsmanager.
- Bevor ein Häkchen verschwindet, legt der Pool die Anzeigemitglieder des Frames (`PresentationFrame::display_members`) nacheinander ab, sodass keine Zeichnung neben dem Häkchen sie ablegt.
- Die Objektdatensätze und Zeichencaches eines ausgemusterten Frames werden im Pool (`sim::parallel::drop_on_pool`) freigegeben, ebenso wie der nicht synchronisierte Teil der Old-World-Kopie.
- Die Synchronisierungen der Weltkopie, der Nebel des lokalen Spielers und der Klon des Anim-Stores laufen auf dem Pool neben dem Klon seiner anderen Teile.
- Das erste Weltexemplar ist ein Ganzes; Der Desktop übernimmt es, wenn ein Szenario installiert ist (`SimHost::install`), sodass das erste verliehene Häkchen es nur synchronisiert.

Aktuelle Kosten: siehe Status.

### Phase 3: Ausleihen der Laufzeit <a id="phase-3-lending-the-runtime"></a>

`SimHost::lend` übergibt die Laufzeit für einen Job an einen persistenten Simulationsthread. Während es abwesend ist, bedient `runtime()` den veröffentlichten Präsentationsrahmen, sodass die Seitenleiste, Tooltips und die anderen Kaltleser das letzte Häkchen sehen, ohne zu warten; Ein Leser, der die Objekte braucht, hält eine Antwort mit der Welt nach Hause (Phase 2). Jede Schreibroute (`write_sim`, `tick_parts`, `install`, `take_runtime`) nimmt zunächst die Laufzeit zurück und wartet auf den Job; sein Ergebnis wartet dann im Host. Eine Panik im Job wird im Hauptthread fortgesetzt.

Ein Spielerbefehl wartet daher auf den Tick im Flug, höchstens einen Tick. Schwere Abfragen können immer noch zu Anfragen führen, die nach dem nächsten Tick beantwortet werden, wenn diese Wartezeit angezeigt wird.

### Phase 4: der Thread <a id="phase-4-the-thread"></a>

`advance_one_simulation_frame` ist in drei Teile aufgeteilt:

- die Vorbereitung im Hauptthread: Client-Lesevorgänge, fällige Befehle und die verzögerten Effekte;
- `run_deferred_tick`, das nichts von der App übernimmt;
- `finish_simulation_frame`, das Rahmenende im Hauptthread.

Ein gewöhnlicher Offline-Frame auf dem verzögerten Pfad kann an den Simulationsthread ausgeliehen werden, anstatt ihn inline auszuführen. Der Thread hat keinen Schalter: Jeder Desktop-Build verwendet ihn (`sim_host::sim_thread_available`). Kein Pass wartet auf einen verliehenen Tick (`SimHost::pass_may_run`). Ein Durchgang, bei dem er läuft, lässt kein Bild zu und nimmt nichts von der Welt, als Durchgang lässt der Schrittmacher nicht zu (`sim_tick::service_beside_tick`): Die Kamera führt die Bildlaufschritte durch, die ihre eigene Uhr schuldet, die Präsentationsdienste pro Durchgang laufen, und sie zeichnet den für den Tick veröffentlichten Rahmen. Wenn der Tick endet, weckt der Simulationsthread die Ereignisschleife (`SimHost::set_wake`, ein `EventLoopProxy`) und `about_to_wait` bedient das Match sofort, ohne ein Unentschieden, sodass der nächste Tick ohne Warten auf ein erneutes Zeichnen beendet wird. Ein Pass, der weitergeht:

1. `finish_threaded_frame`, als Erstes im Pass: Führen Sie den Schwanz des beendeten Zeckens aus und geben Sie seine Radar-Geländemarkierungen an die Minikarte weiter. Der für dieses Häkchen veröffentlichte Frame wird gelöscht und liest wieder die Live-Welt;
2. Der eigene Dienst des Passes: Pausen- und Chronodienst, Ausgangs- und Ergebnisrouting, Menüs, Speicherungen. Sie lesen eine Welt, deren letztes Häkchen der Klient vollständig erfasst hat und in der nichts im Flug ist;
3. Wenn ein Rahmen zugelassen ist, kreuzen Sie ihn inline an oder verleihen Sie ihn. Die Kreditvergabe veröffentlicht die Welt so, wie sie jetzt ist, und die Auslosung liest diesen Frame, während der Tick läuft.

Neben einem Draw kann nur ein Tick laufen, und jeder verliehene Tick kostet einen veröffentlichten Frame, sodass nur der letzte Frame eines Dienstes verliehen wird. `service_match_runtime` führt jeden Frame aus, der innerhalb seines Aufholbudgets (acht Durchgänge, acht Millisekunden) fällig ist: Bei GameSpeed ​​0, der nie wartet, sind das bis zu acht Frames pro Bild. Ein Frame, auf den ein weiterer Durchgang folgt (`LocalFramePacer::another_pass_follows`: ein weiterer Frame ist fällig, und das Budget ist nach der erwarteten Tickzeit dieses Frames noch offen) tickt inline, wie vor dem Thread, und veröffentlicht nichts, es sei denn, die Ausleihe wird als günstiger gemessen (unten). Der Frame, dem nichts folgt, wird ausgeliehen, und der Dienst endet dort: Bei einem weiteren Durchlauf würde er nur noch laufend vorgefunden werden; Ein verliehener Catch-up-Frame beendet ihn auf die gleiche Weise, und das Ende des Ticks weckt den Pass, der den nächsten fälligen Frame ausführt. Die zusätzlichen Frames der Debug-Geschwindigkeit folgen derselben Regel.

Ein verliehener Tick befreit den Hauptthread vom Tick und kostet ihn die Kopie des Frames, wenn der Tick geht, jegliches Warten darauf und den Drop des Frames (`SimHost::lend_cost`). Ein Frame, dessen Tick den Hauptthread voraussichtlich weniger kostet als der zuletzt verliehene, hat Ticks ebenfalls inline ausgeführt (`sim_tick::frame_ticks_inline`). Ein Frame, der seinen Status für das Wiedergabeprotokoll hasht, macht alles, was die Schätzung sagt: Er kostet weit mehr als die Frames um ihn herum, denen die Schätzung folgt, und auf einer großen Karte kann der Hash allein länger dauern als das Budget eines Frames. In einem 1v29-Gefecht auf der 30-Start-Karte kostet der Frame mehr als einen Tick, bis der Kampf groß ist. Wenn man also jeden letzten Frame ausleiht, läuft GameSpeed ​​0 dort um 8 bis 22 % langsamer und viel langsamer, wenn andere Programme den Simulationsthread auf einen Kern warten lassen.

Zwischen dem Versand und dem nächsten Durchgang darf nichts im Hauptthread die Live-Welt übernehmen: Ein Schreibvorgang wartet auf den Tick, und der Tick lief dann nicht neben dem Draw. Die EXIT-Prüfung pro Durchgang prüft daher den veröffentlichten Frame, bevor er die Welt erobert, und der Draw-Time-Radar-Drain hinterlässt die Markierungen am Ende, während ein Tick draußen ist. `SimHost` zählt Jobs, die vorzeitig zurückgenommen wurden, und protokolliert sie alle 1.024 Ticks und wenn ein Szenario endet. Fensterereignisse warten der Reihe nach, während ein Häkchen aus ist, da ein Ereignis die Welt schreiben kann (`App::release_held_events`). Der Durchgang, der den Tick findet, führt sein Ende aus, spielt sie erneut ab und bedient ihn dann, sodass die Eingabe höchstens einen Tick später als inline erfolgt. Die Zeigerbewegung wird fortgesetzt, ohne dass etwas davor gehalten wird, sodass der Cursor weiterhin der Hand folgt. Eine Bewegung, die die Welt schreibt, wartet auf das Häkchen. Der verfasste IME-Text wartet mit den gehaltenen Ereignissen, sodass er eine zuvor gedrückte Taste nicht überholen kann. Captures und Hidden Runs behalten die alte Befehl bei: Ihr Pass wartet auf das Häkchen, sodass jedes Bild auf ein fertiges Bild folgt.

Während ein Tick verliehen wird, zeigt die Zeichnung die Welt einen Tick hinter der Simulation.

Ein Netzwerkrahmen (LAN oder online) kann auf die gleiche Weise ausgeliehen werden. Auf dem Thread führt es Logic und seine Prüfsumme aus und stoppt bei `Queue_AI`: `DeferredClientEffects` beantwortet den Austausch mit einem Warten und zeichnet die Prüfsumme auf. Durch Beenden des Ticks wird dieser Datensatz auf den Verlauf angewendet und der Frame dann inline fortgesetzt, während eine Netzwerkwartezeit fortgesetzt wird (`FrameResume::QueueHandoff`): Die Live-Sitzung führt den Austausch, den Versand, den FRAMEINFO-Vergleich und das Commit aus. Die Sitzung verlässt nie den Hauptthread und der Frame behält der Befehl von gamemd bei: Logik, Prüfsumme, Austausch, Warten, Versand. Ein Häkchen am Thread führt daher niemals zu Abgängen oder einem EXIT. Zwei Messungen folgen dem Frame über die Übergabe hinweg: `MainTick55D3DA/55DE0D` mal der Logikbesuch bis zu `Queue_AI` im Thread, und die Kosten des Frames sind allein der Teil des Threads. Online wird die Frage, ob auf einen Frame ein weiterer Durchgang folgt, von der Staffelgrenze und dem Online-Schrittmacher abgefragt, wie es die Aufholschleife fragt, und nicht vom lokalen Timer.

Diese Frames bleiben immer inline:

- Wiedergabe, das erste Speichern und Beobachten einer Kampagne (der verzögerte Pfad gilt nicht für sie);
- eine Netzwerkwiederherstellung, die viele Frames pro Durchgang wiedergibt und jeweils auf den letzten wartet;
- fortgesetzte Frames: Ergebnis-, Netzwerk- und Prüfsummenwartezeiten;
- `ExactOneStep` Diagnose- und Debug-Frame-Schritte, die innerhalb des Aufrufs enden müssen. Ein bereits im Flug befindlicher Tick endet, bevor ein genauer Schritt gezählt wird.

Ein Durchgang, dessen abgeschlossener Tick eine Ergebniswartezeit, einen gestoppten Frame, ein offenes Menü, eine Pause oder ein Ergebnis zur Weiterleitung hinterlassen hat, löst nichts aus: Schritt 2 sieht es vor Schritt 3.

Der Browser verleiht Ticks nur in seinem Multithread-Paket (unten).

Restbestände:

- Der Simulationsthread führt immer noch einen Tick pro Übergabe aus: Der Hauptthread führt den Schwanz jedes Ticks aus und sendet den nächsten. Das Kielwasser hält diese Lücke auf Kosten des Schwanzes, kein Bild.
- Zu den gehaltenen Fensterereignissen gehören `Resized` und `ScaleFactorChanged`: Ein Fenster, dessen Größe geändert wird, während ein Häkchen aus ist, konfiguriert seine Oberfläche neu, wenn das Häkchen zurück ist (`follow_window_size` deckt die Ziehungen dazwischen ab). Während Ereignisse gehalten werden, können die Pfeiltasten nicht scrollen, da eine gehaltene Tastenfreigabe sie noch nicht erreicht hat.
- Bei GameSpeed ​​0 ist die Tickrate durch das Catch-up-Budget begrenzt, acht Frames oder acht Millisekunden pro Bild, wie vor dem Thread. Um diese Frames hintereinander im Simulationsthread auszuführen, müssen die Client-Eingaben jedes Frames und sein Ende den Durchgang des Hauptthreads verlassen.
- Bei 20.000 Einheiten und 30 Häusern (`sim-bench --scenario march --presentation-frame`) erhöht sich die mittlere Tick-Zeit von 54,0 ms auf 64,6 ms, wenn bei jedem Tick ein Frame beibehalten wird. Der endgültige Hash bleibt unverändert. Ein verliehener Tick gewinnt daher nur dann, wenn der Draw, neben dem er läuft, mehr kostet als sein Rahmen.
- Ein Tick, dessen Ende nicht ausgeführt wurde, wenn ein Debug-Tool oder ein Ladevorgang die Laufzeit zurücknimmt, behält sein Ergebnis bis zum nächsten Durchgang oder verwirft es, wenn ein Szenario installiert wird.

### Der Browser <a id="the-browser"></a>

Die Standardbrowserpakete haben keine Threads und ticken inline. Das Multithread-Paket (`tools/wasm/build.py --threads`, [Wasm guide](wasm.md#multi-threaded-build-experimental)) verleiht Ticks wie der Desktop, aber der Haupt-Thread des Browsers stoppt, wann immer er auf einen anderen Thread wartet, sodass sich zwei Dinge unterscheiden:

- **Der Thread ist ein Web-Worker** (`web::sim_worker`): ein Modul-Worker, der den Speicher der Engine teilt und auf die gleiche Weise gestartet wurde, wie wasm-bindgen-rayon die Worker des Pools startet, jedoch mit dem 8-MiB-Stack des Hauptthreads. Die Arbeiter des Pools erhalten die 2 MiB von wasm-bindgen und ein Wasm-Stack, der überläuft, schreibt über den Heap. Der erste Durchgang eines Szenarios startet es, und zwar erst, wenn die Seite ursprungsübergreifend isoliert ist und `initThreadPool` den Pool gestartet hat: Ohne den Pool führt Rayon seine Arbeit im Hauptthread aus, auf die die parallele Arbeit des Workers vergeblich warten würde. Bis der Worker ausgeführt wird, ticken Frames inline. Es ist experimentell und ausgeschaltet, es sei denn, die Seite schaltet es ein: `set_simulation_thread` braucht `1`, um es einzuschalten, `always`, um jeden Frame zu verleihen, den es aufnehmen kann, oder `0`. Die Ausleihe erfolgt dann nach den Desktop-Regeln.
- **Nichts weckt die Schleife.** Im nächsten Animationsframe wird gefragt, ob der Tick beendet ist. Jedes Fensterereignis wartet, während ein Tick aus ist, die Zeigerbewegung gilt auch, und eine Route ohne Schreiben (ein Debug-Tool, ein Teardown) dreht sich, bis der Tick endet, und zählt als vorzeitige Rückkehr. Die anderen Routen lassen einen Leih-Tick in Ruhe: Abfahrten, die EXIT-Prüfung und der Radar-Drain sowie Netzwerk-Frames übergeben Queue_AI an den Haupt-Thread zurück, sodass die WebSocket-Sitzung ihn nie verlässt.

Nichts, weder die Auslosung noch ein Häkchen können im Hauptthread warten (`util::sync`). Das Precheck-Memo des Zonenrasters und die Haupt-RNG-Zelle der App werden mit dem Mutex von `wasm_sync` gesperrt, der sich dort dreht. Einmalzellen, die beide erreichen können (die statischen Tabellen, z. B. `adjust_for_z_standard`), warten nie: Zwei Threads, die eine auf einmal füllen, berechnen sie beide, und ein Wert wird beibehalten. (`wasm_sync`s eigene Once-Celle liest den privaten Zustand der Standardbibliothek und dreht sich für immer in der Nacht, die der Build verwendet.) Der Host und der Worker übergeben sich gegenseitig die Laufzeit über eine Ein-Slot-Mailbox auf demselben Mutex, da der Absender eines Standardkanals auf eine eigene Sperre warten kann. Eine Panik bricht einen Wasm-Worker ab, sodass sein Häkchen nie zurückkommt: Der Panik-Hook behält die Nachricht und der Haupt-Thread gerät bei seinem nächsten Durchgang mit ihr in Panik, der `engine-error` an den Host meldet. Eine Falle, die der Hook nie sieht, beispielsweise ein Zuordnungsfehler, erreicht über das Worker-Skript dieselbe Stelle.

Restbestände:

- Während der Pool die parallele Arbeit eines Ticks ausführt, wartet der Simulations-Worker darauf, wie es der Haupt-Thread getan hat, anstatt sich anzuschließen. Der Pool behält einen Worker pro CPU-Thread, aber den Haupt-Thread.
- Ein Durchgang, der feststellt, dass der Tick läuft, pumpt kein Audio und bedient kein Netzwerk bis zum nächsten, höchstens einen Tick später. Auf dem Desktop bringt die Spur der Zecke diesen Pass sofort.
- Die Panik eines Poolarbeiters während eines Inline-Ticks führt immer noch dazu, dass sich der Hauptthread in Rayon dreht, sodass die Registerkarte einfriert, anstatt dies zu melden.

## Status (Snapshot rendern, Phasen 2–3) <a id="status-render-snapshot-phases-23"></a>

Fertig: Die Zeichnung liest nur den Präsentationsrahmen und die Weltkopie. Die Welt, in der der Simulationsthread tickt, teilt keinen Speicher mit ihnen (abgesehen vom schreibgeschützten `SimResources`). Entitäten, das Zonenraster, Nebelebenen und Teamskriptdefinitionen können nicht mehr beim Schreiben kopiert werden. Die App und die Simulation nutzen separate Haupt-RNG-Generatoren.

Nicht erledigt:

- **Snapshot-Kosten.** Das Ziel sind 2 ms pro Tick bei 20.000 Objekten. Gemessen in einem Release-Build auf dem Sim-Bench-Marsch mit 20.000 Einheiten und 30 Häusern auf einer 12-Kern-Maschine. Andere Builds wurden bei einer Auslastung von 30–40 gehalten, dem Teil des Hauptthreads pro verliehenem Tick: Erfassen des Frames 5,0–5,6 ms (Aufzeichnungen und Szenenframe nebeneinander), Synchronisieren der Weltkopie 3,5–3,8 ms, Freigeben des alten Frames 0 ms (1,6–1,9 ms Poolarbeit), insgesamt 8,5–9,4 ms. Der Code vor diesen Änderungen wird daneben ausgeführt: 9,3–10,6 + 2,7–3,0 ms Erfassung, 6,4–7,4 ms Kopieren, 3,4–3,5 ms Freigeben, insgesamt 21,8–24,5 ms. Ein Datensatz ist 1.104 Bytes groß. Die Datensätze werden durch das Lesen von 20.000 im Speicher verstreuten Objekten gebunden: Jedes berührt mehrere Cache-Zeilen seines `GameEntity`. Links: Antwortplatzierung, Beleuchtung und Statusleiste nur für Objekte in der Nähe des Bildschirms (Radarinformationen bleiben für jedes Objekt erhalten).
- **Der Simulationsthread tickt von alleine**, mehrere Ticks pro Übergabe (der erste Rest von Phase 4), ist die nächste Phase.

## Validierung <a id="validation"></a>

- `sim-bench --frame-hashes` bleibt vor und nach jeder Phase identisch: 1v29 auf der 30-Start-Karte und Einzelhandel `xmp34u4.map` für Brücken.
- Wiedergabesdeterminismustests bestehen.
- Browser (Multithread-Paket): Ein Offline-1v29-Gefecht mit `set_simulation_thread("always")` erfordert kein vorzeitiges Zurücksetzen und akzeptiert Eingaben, und `tools/spawn/run.sh browser` mit `SIM_THREAD=always,0` und `always` endet ohne Desynchronisation.
- Messen Sie vor Phase 2 die CPU-Auslastung des Clients bei 2.000 Einheiten. Übersteigt die Zeichnung allein das Rahmenbudget, bedarf es eigener Arbeit.

## Wohin ein 30-Häuser-Rahmen gehört <a id="where-a-30-house-frame-goes"></a>

Gemessen auf der 30-Häuser-Match-Karte (`python -m tools.scale_map target/scale/match30.map --starts 30`, dann `sim-bench --scenario match --map target/scale/match30.map --houses 30 --ticks 300`): 22.142 Live-Objekte, 21.059 KI-Besuche und 18.114 Bodenprozesse pro Frame. Der Release-Build benötigt 52,2 ms pro Frame; Der 45-fps-Schritt benötigt 22 ms.

Die folgende Aufteilung ergibt sich aus Spannen pro Objekt in einem Probe-Build, den `main` nicht unterstützt; `main`s `--frame-profile` meldet den gleichen Frame in den Phasenslots von `sim::frame_profile`. Die Spannen kosteten zwei Takt-Lesevorgänge pro Objekt und brachten den Frame auf 54,5 ms, also lesen Sie die Zeilen als Proportionen.

| Teil der Runde eines Objekts | Frau |
|---|---|
| vor dem AI-Besuch | 0,7 |
| der KI-Besuch | 6,6 |
| zwischen Besuch und Prozess | 1,7 |
| Der Prozess des Bodenlokomotors | 28,8 |
| nach dem Prozess | 7,7 |
| andere Klassenzweige | 7,5 |

Innerhalb des Prozesses: Schleife für ausstehende Arbeiten 16.2, Gleis-/Wendetor 5.9, Gehzugang 2.2, Pfadanforderung 1.0, Ende 2.3; Die 6,2 ms der Inline-Pfadsuche werden innerhalb dieser Teile gezählt, nicht daneben. Innerhalb des Post-Process-Schwanzes: Feuern 3,0, Trittfrequenz des Fußes 1,2, Fußgeräusche 0,7, Leerlauf-Scatter/Huckepack/ausstehender Eintrag 0,7, Verkleidung/Sinken/Anhänger 2,1.

Keine einzelne Site kostet 5 ms. Um den Rahmen zu halbieren, ist entweder der Sharding-Durchgang unten oder ein allgemeiner Schnitt in der Arbeit pro Objekt erforderlich. Keine Zeile erreicht alleine den 22-ms-Schritt.

### Inline-Pfadsuchen <a id="inline-path-searches"></a>

95 Suchvorgänge pro Frame laufen inline: 9.147 Erweiterungen und 6,2 ms, davon besitzen 14 Suchvorgänge über 100 µs (die langsamsten 1,6 ms) etwa 5 ms. Nach Standort: Fahren/Schiff 61 Suchen und 4,6 ms, Gehen 14,8 und 0,6, Gehen-Zulassung 19,2 und 1,0, Schweben und verbundene Autos keine. Es handelt sich um unmittelbare Anfragen, einen Missionsauftrag oder einen Fahr-/Versandprozesspfad. Der Umzugsunternehmen benötigt diesen Frame. Eine Verschiebung in den Batch würde also das Verhalten ändern, was beim Batch bereits bei Laufanfragen ohne Warteschlange der Fall ist. `defer_path_search` lehnt etwa 292 Anfragen nach einem Frame ab, aber nur, weil der Foot bereits eine Antwort auf seinen Anspruch hat; Der Schlüssel einer beanspruchten Antwort stimmt 0,4-mal pro Frame nicht überein.

Zwei Versuche, sie zu entfernen, wurden gemessen und rückgängig gemacht:

- Durch das Zurückstellen nur der Anfragen für die eigene Zelle blieb die Inline-Zählung bei 95 und der Status-Hash wurde geändert.
- Durch die Beantwortung mehrerer Anfragen pro Fuß und Frame ((`ready` hält einen Slot pro Registrierung, `pending` nicht mehr einen pro Fuß) wurde die Anzahl von 95,2 auf 94,1 und der Frame von 53,8 auf 54,2 ms erhöht und der Status-Hash geändert. Die Ein-Antwort-pro-Fuß-Regel ist nicht das, was diese Suchen inline hält: Von den 298 Slots, die ein Durchgang durchführte, enthielten 202 eine Antwort und 96 waren leer, weil `batched_search` die Anfrage ablehnte (eine Zielumleitung, die eigene Zelle des Fußes, eine `Stopped`- oder `CellEntryUnavailable`-Suche oder kein Ziel). Jeder dieser Füße sucht dann in seinem eigenen Zug, und eine Inline-Suche kostet etwa das Zehnfache des Batches pro Erweiterung, da sie ihre eigenen Code-2-Ketten durchläuft, wobei der Batch bei jeder Suche, die danach fragt, die Kette einer Zelle teilt.

## Geteilter Objektdurchgang, Kosten <a id="sharded-object-pass-costed"></a>

Der Pass (`Simulation::advance_live_object_pass`) durchläuft lebende Objekte in Stable-ID-Befehl, und jede Runde schreibt neben seiner eigenen Entität mehrere Besitzer: die Zellen- und Belegungsaufzeichnungen des Substrats, Geländeobjekte, Produktionswarteschlangen, Nebel und Leichentuch, Schallereignisse, die Gesundheit und den Lebenszyklus einer anderen Entität durch Schaden und Tötungen sowie die Registrierungen des Pfadstapels. Eine Ausnahme bilden die Sichtebenen: Der Pass verschiebt sie bereits und wendet sie parallel an.

Sharding kann den heutigen Zug in seiner jetzigen Form nicht bestimmen. Jeder dieser Schreibvorgänge benötigt ein Shard-lokales Overlay, das in der Shard-Befehl zusammengeführt wird, und jeder Lesevorgang benötigt die Regel „Die Schreibvorgänge meines Shards, dann der Start des Frames“, wodurch ein Schreibvorgang einen Tick später für einen anderen Shard sichtbar wird. Das ist eine Abweichung: Eine Sonde, die denselben Schnappschuss in umgekehrter Befehl durchlaufen hat, divergierte, wobei der Pfadstapel aktiviert oder deaktiviert war.

Die Auszahlung: Der Durchgang beträgt 48 der 52,2 ms des Release-Builds (92 %). Laut Amdahl dauert es bei 5× auf dem Pass 13–14 ms und bei 8× 10–11 ms, beide innerhalb von 22 ms.

Eine reine Bench-Sonde zählte die Schreibvorgänge, die ein Overlay auf derselben Karte durchführen würde, wobei der Zustands-Hash unverändert blieb: 154.380 veränderliche Handouts der eigenen Entität pro Frame, 548 einer anderen Entität (0,35 % der Handouts, etwa eine pro 40 Objekte) und 15.691 Schreibvorgänge des gemeinsam genutzten Zellengitters (0,71 pro Objekt). Diese Bereitstellung ist gering, da ein Shard seine eigenen Entitäten vollständig besitzt. Der Durchgang ist eher lesegekoppelt als schreibgekoppelt: Diese Zellenschreibvorgänge sind wichtig, weil andere Runden sie lesen.

Status: beiseite legen. Die Inszenierung passt; Das Aufteilen der `&mut Simulation`-Tasks in Per-Shard-Ansichten funktioniert nicht, und es gibt keine Gegenpreise, die funktionieren. Ein erster Schritt, der das Verhalten identisch hält, würde jeden Schreibvorgang bereitstellen und ihn in der gleichen Stable-ID-Befehl auf einen Thread anwenden, mit einem Schreibzähler pro Besitzer und dem endgültigen Hash von `sim-bench`, der gegenüber `main` unverändert bleibt; Es würde zeigen, welche Besitzer-Schreibvorgänge wirklich objektübergreifend sind, bevor ein Thread ausgeführt wird. Das gleichzeitige Ausführen von Shards ist der Schritt, der die Abweichung mit sich bringt.
