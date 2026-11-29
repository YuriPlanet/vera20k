---
layout: default
title: "Zugänglichkeit des Farbsehens: Endgültiger Umfang"
lang: de
---

# Zugänglichkeit des Farbsehens: Endgültiger Umfang <a id="color-vision-accessibility-final-scope"></a>

[English](../color-vision-config.md) · [简体中文](../zh-CN/color-vision-config.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


> Endgültiger Umfang, umgesetzt. Dies ist sowohl die Spezifikation als auch das Feature-Dokument (verlinkt von `docs/index.md`). In früheren Entwürfen wurden Alternativen und offene Fragen erfasst; Sie werden hier gelöst. Siehe „Implementierungsstatus“ für die ausgelieferte Form und „Residuen“ für was noch einer Validierung bedarf.

All dies ist eine reine VERA-Präsentationserweiterung. gamemd hat kein Äquivalent, daher gibt es keine native Funktion/Adresse, die zitiert werden könnte, und die nativen Oracle-Regeln für von gamemd abgeleitete numerische Kernel gelten nicht. Nichts erreicht `sim/`, das Netzwerk, einen Speichervorgang oder eine Wiedergabe; Zwei Clients können sich unterscheiden, ohne dass es zu einer Desynchronisierung kommt.

## Entscheidung <a id="decision"></a>

Liefern Sie **ein Dropdown-Menü in den Optionen und einen Daltonisierungsfilter für das gesamte Ansichtsfenster für das endgültig zusammengesetzte Bild.** Die Auswahl wird beim nächsten Bild wirksam. Der Filter wird zuletzt im Frame ausgeführt, nachdem die Spielwelt, die Seitenleiste, die Benutzeroberfläche, die Menüs und jedes Overlay gezeichnet wurden, sodass der gesamte Bildschirm gemeinsam neu eingefärbt wird. `Off` ist die Standardeinstellung und schließt den Durchgang kurz.

Keine Stärkekontrolle, keine CVD-sichere Palette, keine Formredundanz, keine gemeinsam genutzte Laufzeitkonfigurationsdatei, keine Machado-Matrizen. Die Gründe sind unten aufgeführt.

## Die Kontrolle <a id="the-control"></a>

Ein `Setting::List` auf der Seite `Display` blieb als `[VERA] ColorVisionMode=<int>` erhalten.

| Zeile | `ini_value` | Matrix | Bedeutung |
|---|---|---|---|
| `Off` | 0 | Identität | Einzelhandelsbild (Standard) |
| `Not sure? (red-green)` | 1 | Deuteranopie | die übliche Rot-Grün-Korrektur, empfohlen |
| `Red-green, green type` | 2 | Deuteranopie | Deuteranopie / Deuteranomalie |
| `Red-green, red type` | 3 | Protanopie | Protanopie / Protanomalie |
| `Blue-yellow` | 4 | Tritanopie | Tritan-Defekte |

`Not sure? (red-green)` und `Red-green, green type` sind die **gleiche Matrix**. Beim ersten handelt es sich um eine Abkürzung zur Kennzeichnung von Spielern, die ihren Mangel nicht benennen können, und nicht um einen fünften Filter. In einer eigenen Zeile steht, welche Korrektur es verwendet. Unbekannte oder außerhalb des gültigen Bereichs liegende INI-Werte werden auf `Off` zurückgesetzt, sodass ein handbearbeitetes Profil niemals einen Filter aktiviert, den der Build nicht kennt.

Die Statuszeilenhilfe muss in jeder ausgelieferten Sprache (`shell_text::every_status_help_fits_the_status_line_in_every_language`) in eine Zeile passen, sodass der ausgelieferte Text nur das enthält, was ein Spieler benötigt, bevor er den Schalter umlegt: Er wird sofort angewendet (im Gegensatz zu `HouseColorStrength`s „Der nächste Kampf nutzt ihn“), die Farbtöne werden verschoben, anstatt dass das Originalbild wiederhergestellt wird, und `Off` kehrt in den Einzelhandel zurück. „Nicht sicher? (rot-grün)“ sagt, was `Generic` tut; Die geringe Zuverlässigkeit und Seltenheit des blau-gelben Modells (< 0,01 % der Männer) werden hier erfasst und im einzeiligen Statustext nicht berücksichtigt. Der Einstellungsbildschirm selbst wird durch den Filter gezeichnet und dient daher gleichzeitig als Live-Vorschau.

## Abdeckung: Warum keine Kraftkontrolle <a id="coverage-why-no-strength-control"></a>

Der Schweregrad wurde berücksichtigt, weil etwa drei Viertel der Menschen mit einem Rot-Grün-Mangel farbenschwach und nicht farbenblind sind: Ihre Zapfenreaktionskurven liegen zu nahe beieinander und fehlen nicht. Eine Dichromatmatrix voller Stärke ist für Dichromate kalibriert und korrigiert diese über.

**Produktentscheidung: Das ausgelieferte Team Color Strength (`[VERA]` `HouseColorStrength=`, VERA PR #3453) dient dieser Population bereits im Kampf.** Die Erhöhung der Sättigung und des Wertes der acht Hausfarben behebt genau das Problem der „Unterschiede werden komprimiert“, das anomale Trichromaten haben, ohne einen Farbton zu verschieben. Durch das Hinzufügen eines Schiebereglers für den Schweregrad würde eine zweite, härtere Korrektur zusätzlich zu einer sanfteren Korrektur erfolgen, die bereits funktioniert. Zur Kalibrierung wären außerdem Spieltests mit Farbenblinden erforderlich, was ein Betreuer mit normalem Sehvermögen nicht durchführen kann. Der Filter bleibt also pro Typ binär.

Die beiden Funktionen ergänzen sich und sind nicht redundant, und das macht das Paar komplett:

| Brauchen | Serviert von |
|---|---|
| Unterscheiden Sie acht Teams im Kampf (farbschwach) | Band Boost (#3453, versendet) |
| Lesen Sie *alle* farbcodierten Informationen auf dem Bildschirm (farbenblind) | Final-Frame-Filter (diese Spezifikation) |

Band Boost betrifft nur die `[Colors]` Rampen mit 16 Farbtönen und ihre Verbraucher (Sprite-Atlas, Voxel-Rampentextur, Radarpunkte, Ziellinien, Seitenleistenreihen). Der Filter berührt jedes Pixel, einschließlich Gesundheitsstreifen, Auswahlklammern, Erz, Superwaffenanzeigen, Laser, Menüakzente und den Optionsbildschirm selbst. Ein farbschwacher Spieler, der nur die Teamidentität benötigt, muss den Filter nie aktivieren.

Rest, aufgezeichnet, aber nicht umgesetzt: Band-Boost hilft farbschwachen Spielern nicht, *Nicht-Team*-UI-Farben zu lesen. Sollte sich herausstellen, dass dies bei Spieltests von Bedeutung ist, handelt es sich bei der Lösung um eine mildere Voreinstellung desselben Filters und nicht um einen zweiten Mechanismus.

## Matrixdaten (kompilierbar) <a id="matrix-data-compile-ready"></a>

Die Simulation zeigt einem normalen Betrachter, was ein CVD-Betrachter bereits sieht; Es hilft diesem Betrachter nicht. Durch die Daltonisierung wird der verlorene Fehler in einen Kanal geleitet, den das mangelhafte Auge noch trennen kann:

```
M_correct = M_sim + M_shift * (I - M_sim)
```

Referenzeingaben aus Open-Northland PR #45 (RGB-Raum vereinfachte ColorJack-/Brettel-Form, nur Dichromatie), zur Wiederverwendung ohne Quellenangabe angeboten:

```
SIM.protanopia    = [0.567, 0.433, 0; 0.558, 0.442, 0; 0, 0.242, 0.758]
SIM.deuteranopia  = [0.625, 0.375, 0; 0.700, 0.300, 0; 0, 0.300, 0.700]
SIM.tritanopia    = [0.950, 0.050, 0; 0, 0.433, 0.567; 0, 0.475, 0.525]
SHIFT_RED_GREEN   = [0, 0, 0; 0.7, 1, 0; 0.7, 0, 1]
SHIFT_BLUE_YELLOW = [1, 0, 0.7; 0, 1, 0.7; 0, 0, 0]
```

Die Auswertung der Formel ergibt die zu kompilierenden Konstanten (überprüft mit einem kleinen Skript; jede Zeile summiert sich zu 1, sodass der Weißpunkt erhalten bleibt):

```
CORRECT.deuteranopia = [ 0.625000,  0.375000,  0.000000;
                         0.262500,  0.737500,  0.000000;
                         0.262500, -0.262500,  1.000000]
CORRECT.protanopia   = [ 0.567000,  0.433000,  0.000000;
                         0.303100,  0.696900,  0.000000;
                         0.303100, -0.303100,  1.000000]
CORRECT.tritanopia   = [ 1.000000, -0.332500,  0.332500;
                         0.000000,  0.667500,  0.332500;
                         0.000000,  0.475000,  0.525000]
```

`Off` ist die Identitätsmatrix. Klemmen Sie das transformierte RGB auf 0..1; Lassen Sie Alpha unberührt.

**Diese Matrizen arbeiten mit gammakodierten sRGB-Werten, nicht mit linearem Licht.** PR #45 wendete sie über ein SVG `feColorMatrix` mit `color-interpolation-filters="sRGB"` an, und VERAs endgültiger Frame ist ein sRGB-Ziel. Lesen Sie die codierten Kanalbytes (über die unnormierte Geschwisteransicht auf Native, siehe unten), wenden Sie die Matrix auf diese Bytes an und schreiben Sie sie zurück. Kein sRGB<->linearer Roundtrip. Dies ist auch der Grund, warum Machado (2009) hier *nicht* verwendet wird: Seine Matrizen sind für lineares RGB-Licht definiert und sein tatsächlicher Wert ist der kontinuierliche `severity`-Parameter und die CIEDE2000-Messung, die beide nicht im Geltungsbereich liegen. Die Übernahme würde eine Umstellungspflicht ohne Vorteil mit sich bringen.

Das frühere Problem „zwei nicht übereinstimmende Matrixmodelle“ wird durch den Umfang gelöst, nicht durch die Auswahl eines Gewinners: Die dE00-Messungen von #3453 gehören zur CVD-safe-Palette-Kette, die nicht erstellt wird. Wenn diese Kette jemals wiederbelebt wird, muss sie separat kalibriert werden und darf diese Filtermatrizen **nicht** als Auswahlmodell wiederverwenden.

## Implementierungskarte <a id="implementation-map"></a>

### Einstellung, Enumeration, Benutzeroberfläche <a id="setting-enum-ui"></a>

| Sorge | Standort / Vorlage |
|---|---|
| Aufzählungsform (`ALL`, `label()`, `choices()`, `ini_value()`, `from_ini_value()`) | `src/ui/main_menu_dialogs/options.rs:318-377` (`HealthBarMode`) |
| Dropdown-ID | `options.rs:454-464` (`LauncherComboId`) |
| Seitenplatzierung | `options.rs:1484-1498` (`Category::Display`) |
| Ereignis + Wertfeld + `select_*()` | `options.rs:683-725`, `:745-835`, `:1350-1404` |
| Label-/Hilfekonstanten | `options.rs:59-141` |
| Beschriftung + Statushilfe + Popup-Treffer + ausgewählte Zeile + Gesichts-Accessor | `src/ui/main_menu_dialogs/options/shell.rs:1072-1080`, `:935-948`, `:981-986`, `:784-790`, `:697-700` |
| Kombinierter Gesichtstext + offene Listenzeilen | `src/app/frontend/skirmish_shell_render/launcher_options.rs:247-257`, `:315-332` |
| Profilfeld / Standard / Lesen / Schreiben | `src/app/persistence/options_profile.rs:173-177`, `:336`, `:582-586`, `:717-796` |
| **Array fester Größe** | `options_profile.rs:363-371`: `vera: [...; 31]`, Schlüssel zuletzt angehängt |
| Ereigniskette | `src/app/persistence/options/launcher.rs:24-66`, `:101-148`, `:157-234`; `src/app/shell_main_menu.rs:86-242` |
| Pro-Frame-Accessor | `src/app/state.rs:62-66` (`health_bar_mode()` ist die Vorlage) |
| i18n | `src/i18n/vera20k.*.ini` (10 Dateien); 7 neue Tasten (Beschriftung, Hilfe, 5 Zeilen); `VERA:` Präfix; `src/i18n/mod.rs:1426-1432` schlägt fehl, wenn einer Sprache eine | fehlt

Bei der Überprüfung des Codes wurden zwei nicht offensichtliche Einschränkungen festgestellt:

- Hängen Sie den neuen Schlüssel **am Ende** des Arrays `vera` an. Der Test `options_profile.rs:1583-1588` bestätigt einen zusammenhängenden Lauf der ersten zehn `[VERA]` Zeilen; Durch Einfügen in der Mitte wird es unterbrochen.
- Fügen Sie das neue `Setting::List` zum Array `every` in `options.rs:2172-2238` (`every_control_is_on_exactly_one_page`) hinzu, andernfalls schlägt dieser Test fehl. Es gibt keine Golden-Profile-Datei; Die beiden `formatted_sections()`-Tests leiten ihre Erwartungen aus dem Array ab.

Fügen Sie die Aufzählung in `src/ui/` neben `HealthBarMode` ein (es besitzt seine i18n-Labels) und die Matrixkonstanten in `src/render/` neben dem Pass. `rules/` ist der Kern und dies ist ein reines Präsentationsproblem; Stellen Sie dort keinen Tisch auf. Behalten Sie einen Besitzer für den Modus: das Profilfeld, lesen Sie jeden Frame über einen Accessor.

### Final-Frame-Pass <a id="final-frame-pass"></a>

| Sorge | Standort / Vorlage |
|---|---|
| Neue Dateien | `src/render/color_vision.rs`, `src/render/color_vision.wgsl` |
| Moduldeklaration | `src/render/mod.rs:22-111` |
| Passinhaber / Bau | `src/render/gpu.rs`: `GpuContext` besitzt ein `ColorVisionFilter`; kein `RendererState`-Feld, keine Größenänderungsverdrahtung – der Pass erstellt seinen Snapshot neu, wenn sich die Frame-Ausdehnung oder das Format ändert |
| Einfügepunkt | `src/app/frame.rs` nach `timer.end_frame`, vor `queue.submit` / `output.present`, plus jedem anderen direkten gegenwärtigen Pfad (siehe unten) |
| Vollbild-Passvorlage | `src/render/chrono_screen.rs` (Shader-Quelle + codierte Ansichten), `src/render/depth_shift.rs` (minimal), `src/render/scaled_copy.rs:404-475` (Pipeline + Dual-Shader-Test) |
| Lesen/Schreiben mit gleicher Textur | `src/render/screen_presentation.rs:12-60` |
| sRGB-Helfer | `src/render/webgl.rs`: `srgb_wgsl()` (geteilt `srgb_encode` / `srgb_decode` von `palette_light.wgsl`) |

Voraussetzungen für den Pass:

- Ein Vollbild-Dreieck (`draw(0..3)`), `texture_2d<f32>` + `textureLoad`, eine einzelne Uniform, die die 3x3-Matrix hält. Keine Speicherpuffer, keine Berechnung, keine neu interpretierten Ansichten – der WebGL2-Fallback hat nichts davon (`src/render/webgl.rs:1-14`).
- Zuerst `copy_texture_to_texture(output.texture -> scratch)`, dann mit der Scratch-Bindung in `output.texture` rendern; wgpu verbietet das Lesen und Schreiben derselben Textur in einem Durchgang. Beide Oberflächenpfade legen `COPY_SRC` offen, einschließlich der Offscreen-Textur des Browsers `WebPresent` (`web_present.rs:30-33`).
- **Ein Shader für beide Builds.** Die Oberflächentextur hat keine unnormierte Geschwisteransicht (`gpu.rs:424` legt `view_formats: vec![]` fest), daher binden beide Pfade normale sRGB-Ansichten: Hardware dekodiert beim Laden, der Shader ruft `srgb_encode` auf, wendet die Matrix an, klemmt, dann `srgb_decode` für den Speicher. Gespeicherte Bytes stimmen auf nativem und WebGL2 überein, es ist kein `encoded_format`- oder `fallback_*`-Paar erforderlich.
- Überspringen Sie den gesamten Durchgang, wenn der Modus `Off` ist: kein Kopieren, kein Zeichnen, kein einheitliches Schreiben. Dadurch bleibt das Einzelhandelsbild byteidentisch und die Standardkosten liegen bei Null.
- Validieren Sie den einzelnen zusammengesetzten Shader über Naga, indem Sie `scaled_copy.rs:457-475` folgen.

**Warum dieser Einfügepunkt die Benutzeroberfläche abdeckt.** Die Benutzeroberfläche des Spiels wird in `composition_view` innerhalb von `render_game` gezeichnet (Phase 4-6 von `src/app/presentation/render/mod.rs`), aber Menüs, Punktebildschirme, Leistungsüberlagerung, Statustext, Bildschirmverwacklungen und der Software-Cursor werden direkt in `output.texture` in `frame.rs:1008-1464` gezeichnet. `scaled_copy.wgsl` ist nur ein Zoom-/Seitenleisten-Resampler, der in der Mitte des Bildes verwendet wird und bei 100 % Zoom vollständig übersprungen wird (`src/app/renderer_state.rs:62-95` verwendet ein einfaches `copy_texture_to_texture`). Nur ein Durchgang ganz am Ende von `frame.rs` sieht jedes Pixel.

**Jeder vorhandene Pfad verwendet denselben Filter.** Der Fortschrittsbildschirm für das Laden der Karte wird außerhalb der Frame-Schleife synchron neu gezeichnet: `pump/render.rs` (`present_blank`, `present_native_loading`), `pump.rs` (`present_saved_game_loading`) und `frontend/startup_splash.rs` (`render_and_present`) jeweils einen Frame abrufen, senden und `output.present` selbst aufrufen. Ein nur an `frame.rs` angeschlossener Filter zeigte daher für die gesamte Ladung unkorrigierte Farben an. `GpuContext` besitzt den Filter und veröffentlicht die Matrix einmal pro Frame (`AppState::color_vision_matrix`); alle fünf gegenwärtigen Pfade rufen `gpu.encode_color_vision(...)` vor ihrem `submit` auf. Der Startup veröffentlicht den persistenten Modus vor dem ersten Splash, da noch kein `AppState` existiert und `Off` immer noch die gesamte GPU-Arbeit überspringt. Der Test `every_direct_present_path_encodes_the_shared_filter` schlägt fehl, wenn ein neuer direkter `output.present` Pfad den Aufruf vergisst.

**Screenshots und Aufnahmen bleiben ungefiltert.** Alle Rücklesungen (`frame.rs:1471-1576`) werden früher im selben Befehlspuffer codiert als die Zeichnung des Filters, sodass sie den unkorrigierten Frame beobachten. Es muss kein Screenshot-Code geändert werden.

**Browser-Builds benötigen keinen zweiten Pfad.** In wasm ist `GpuFrame.texture` bereits gegen die Offscreen-sRGB-Textur `WebPresent` (`src/render/gpu.rs:594-599`) ausgetauscht; `WebPresent::present` liest seine codierten Bytes über eine unnormierte Ansicht und kopiert sie anschließend in die unnormierte Leinwand. Der Filter schreibt sRGB-kodierte Bytes in dieselbe Textur, sodass die Darstellung unverändert bleibt.

## Tests und Abnahme <a id="tests-and-acceptance"></a>

Fokussierte Tests durch Produktionscode, mit Grenzen statt Sweeps:

1. `Off` veröffentlicht keine Matrix (der Durchgang wird übersprungen); Ohne verlorene Informationen bleibt `correction(I, shift)` die Identität, und jeder der drei Modi erweitert sich auf die oben kompilierten `CORRECT`-Konstanten mit Zeilensummen gleich 1. Eine reine Nur-VERA-Funktion benötigt kein natives Oracle oder Golden.
2. `[VERA] ColorVisionMode=`-Roundtrips durch `apply_ini` / `transform_settings` und unbekannte Werte (`7`, `-1`, nicht numerisch) werden auf `Off` beschränkt, während nicht besessene Schlüssel erhalten bleiben.
3. Die zusammengestellte WGSL (gemeinsam genutzte sRGB-Helfer + Pass-Body) wird durch Naga analysiert und validiert; Eine Quelle deckt sowohl natives als auch WebGL2 ab.
4. Ein Quellwächter bestätigt, dass jeder Produktions-`output.present(`-Pfad `encode_color_vision` aufruft, sodass ein neues synchrones Repaint den Filter nicht stillschweigend löschen kann (die Ladebildschirm-Regression oben).

Objektives Akzeptanzziel aus den Messungen von #3453 (Machado 2009 + CIEDE2000, `dE00 < 10` zeigt die gleiche Farbe an): Erhöhen Sie die schlechtesten Paare – DarkSky/Magenta 2,7 unter Deuteranopie, DarkGreen/Orange 1,4 unter Protanopie, DarkGreen/DarkSky 7,7 unter Tritanopie – über 10 unter dem passenden Modell. Ein normalsichtiger Rezensent kann nicht beurteilen, inwieweit die Farbtonverschiebung angenehm bleibt, daher ist **die endgültige Freigabe eines Spieltests durch einen Spieler mit Farbsehbehinderung erforderlich**; dE00 ist ein Proxy, kein Ersatz. Stellen Sie außerdem sicher, dass der zusätzliche Vollbilddurchgang bei 20.000 Einheiten keine messbare Regression der Framekosten darstellt, bevor Sie ihn als kostenlos betrachten.

## Implementierungsstatus <a id="implementation-status"></a>

Alles davon ist reiner VERA-Präsentationscode:

- Neu: `src/render/color_vision.rs` (Kompilierungszeit-Matrizen, das Bestehen, vier Tests) und `src/render/color_vision.wgsl` (ein Vollbild-Dreieck, gespeist mit den gemeinsamen sRGB-Helfern von `palette_light.wgsl`).
- Der Filter lebt von `GpuContext` (`src/render/gpu.rs`), dem einzigen Besitzer, den jeder Frame-Ausgabepfad teilt. `app/frame.rs` veröffentlicht den Modus oben in `render_frame` und codiert ihn vor `submit`; Die vier synchronen Lade-/Splash-Present-Pfade kodieren dieselbe veröffentlichte Matrix.
- Einstellungen: `ColorVisionMode` enum + `Setting::List` auf der Anzeigeseite, `[VERA] ColorVisionMode=`, die Launcher-Ereigniskette, ein Accessor pro Frame in `app/state.rs` und 7 neue `VERA:ColorVision*` Schlüssel in allen 10 Sprachdateien. `docs/index.md` verlinkt diese Datei als Feature-Dokument.
- Map-Load-Repaints umgehen die Frame-Schleife, sodass alle fünf vorhandenen Pfade jetzt `GpuContext::encode_color_vision` gemeinsam nutzen, das von einem Quellwächter fixiert wird.

Vorgeschlagene Validierung: `cargo check`; die vier oben aufgeführten Schwerpunkttests; `cargo test -p vera20k --lib` für Regressionen anderswo; ein `--profile fast` nativer Build zur visuellen Überprüfung. Spiel-Screenshots und Capture-Readbacks werden vor dem Filter codiert und bleiben unkorrigiert. Vergleichen Sie daher den Bildschirm selbst.

Noch nicht verifiziert: ein wasm/WebGL2-Build, ein Bildvergleich im Spiel, ein 20.000-Einheiten-Frame-Kosten-Benchmark und ein Spieltest durch einen Spieler mit Farbsehbehinderung.

## Reste <a id="residuals"></a>

- Die Matrizen, die dE00-Zahlen und die Prävalenzschätzungen stammen aus den beiden PR-Beschreibungen und veröffentlichten Bevölkerungsdaten und sind keine Wiedergabe der VERA-Einzelhandelspalette in diesem Repository. Hierbei handelt es sich um Dichromatiematrizen, die auf ein farbenblindes Publikum angewendet werden. Sie sind bewusst nicht auf anomale Trichromie abgestimmt, wozu die mitgelieferte Bandverstärkung dient.
- Eine Matrix kann keine Informationen erfinden, die nicht vorhanden sind. Wenn ein Farbpaar vollständig zusammenbricht, kann es das Paar auseinanderziehen, aber das Ergebnis sieht möglicherweise nicht wie eine der ursprünglichen Farben aus. In schweren Fällen ist immer noch ein Hinweis ohne Farbe erforderlich (Minimap-Punktformen, Build-Cell-Markierungen); Das Follow-up zu #3453 nennt es und es liegt ausdrücklich **außerhalb dieses Bereichs** und wird nicht als Idee gelöscht.
- CVD-sichere Paletten (der andere Nachfolger von #3453) sind aus dem gleichen Grund wie die Schweregradkontrolle außerhalb des Geltungsbereichs: Der mitgelieferte Band-Boost deckt den Bedarf an Teamidentität im Kampf ab. Wenn sie wiederbelebt werden, benötigen sie ihre eigenen reproduzierbaren dE00-Auswahlnachweise.
