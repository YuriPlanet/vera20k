---
layout: default
title: "VSCR – VERA Script Language Design Draft (RFC 0002-Entwurf, noch nicht eingereicht)"
lang: de
---

# VSCR – VERA Script Language Design Draft (RFC 0002-Entwurf, noch nicht eingereicht) <a id="vscr-vera-script-语言设计草案rfc-0002-草案尚未提交"></a>

[English](../../rfcs/0002-vscr-language.en.md) · [简体中文](../../rfcs/0002-vscr-language.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Status: Entwurf (nicht eingereicht, nicht gepusht, noch kein RFC). Geltungsbereich: Eine Mod-Skriptsprache, die aus reinem Text besteht, von der Engine nullkompiliert, interpretiert und ausgeführt wird und die gleiche Host-Semantik wie das Wasm-Modul aufweist.

## 1. Positionierung <a id="1-定位"></a>

VSCR ist für Mods gedacht, die „einige Regeln ändern und auf Ereignisse reagieren“: Der Autor schreibt eine `.vscr` Textdatei und fügt sie in den Mod oder die Map ein. Es wird analysiert und statisch überprüft, wenn das Spiel geladen wird. Wenn das Ereignis eintrifft, wird es von der Engine interpretiert und ausgeführt. Es wird nicht versucht, beliebige Algorithmen auszuführen.

**Do**: Ereignisreaktion, Zustandsbeurteilung, Entscheidungshilfen (Schaden/Produktionsgenehmigung usw.), Aufrufen der vorhandenen Aktionen der Engine (Atombomben, Luftabwürfe, Verstärkungen, Missionsanweisungen), Lesen und Schreiben des Skriptstatus pro Objekt/global.

**Nicht tun** (in Version 1 ausdrücklich ausgeschlossen): Dynamische Speicherzuweisung, Arrays und Listen, Schließungen, Rekursion, Gleitkomma, Datei-/Netzwerk-/Uhrzugriff, Regeltabellen-Hot-Rewriting, vollständige Objektdurchquerung pro Frame, Abfragen, die Listen zurückgeben.

Grund: Diese unterbrechen entweder den Determinismus/die Archivierung oder verschlingen das Rahmenbudget bei 20.000 Einheiten (siehe §13 vs. RFC 0001 für Budgetmessungen). Mods, die einen neuen Algorithmus benötigen, verwenden das WASM-Modul.

## 2. Datei und Laden <a id="2-文件与加载"></a>

- Die Erweiterung ist `.vscr`, UTF-8, LF oder CRLF; `//` ist ein Zeilenkommentar und `/* */` ist ein Blockkommentar.
- Anweisung der ersten Zeile: `script "First Shot Nuke" version 1`. `version` ist die Sprachversion, nicht die Mod-Version; Das Laden unbekannter Sprachversionen wird direkt verweigert und erklärt.
- Die Obergrenze für eine einzelne Datei beträgt 256 KB; maximal 16 Skriptdateien pro Spiel.
- Scope-Layering: Das Mod-Skript wird zuerst geladen, und das Kartenskript wird später geladen. Handler mit demselben Namen sind dateiübergreifend zulässig und werden alle in der Ladereihenfolge ausgeführt; Doppelte Namen in derselben Datei stellen einen Ladefehler dar.
- Die Pfadauflösung ist auf das Mod-Root-/Map-Verzeichnis beschränkt und lehnt `..` und absolute Pfade ab.

Bindungen werden in INI geschrieben (hierarchisch mit verarbeiteten Regeln gelesen, gleicher Pfad wie Ares/NPatch-Schlüssel):

```ini
[VeraScript]
File=scripts/nuke_on_first_shot.vscr
Stride=15
Budget=100000
```

Die Karte kann auch ein Segment mit demselben Namen schreiben, `File=` ist relativ zum Kartenverzeichnis; `Stride=` deckt die Schrittgröße von `OnFrame` ab und `Budget=` deckt das Budget für einen einzelnen Callback-Schritt ab.

## 3. Geben Sie ein <a id="3-类型"></a>

| Geben Sie | ein Darstellung | Semantik |
|---|---|---|
| `int` | i64 | Zweierkomplement, Umbruch bei Überlauf (OK, keine Panik) |
| `Fixed` | `SimFixed` (I16F16, siehe `util::fixed_math`) | Simulation Fixpunkt; Multiplikation und Division verwenden die vorhandene Verpackung und Rundung dieses Moduls, Überlaufsättigung |
| `bool` | 1 Bit | `true` / `false` |
| `Unit` `House` `Cell` `Type` `Weapon` | i64-Handle mit Generation | Kann `null` sein; Vergleich verwendet nur `==`/`!=` |
| `string` | Index der Symboltabelle | Nur Name und Aufforderungstext, nicht an Berechnung oder Zusammenfügung beteiligt |

- Literaler Wert: `int` dezimal oder `0x` hexadezimal; `Fixed` muss mit `f` angehängt werden und eine exakte Dezimalzahl sein (`1.5f` wird von `SimFixed::lit` geparst), **wissenschaftliche Notation wird nicht akzeptiert**, um Parsing-Unterschiede zu vermeiden.
- Die Konvertierungen sind nur explizit: `Fixed(i)`, `Int(f)` (zu Null hin abschneiden), `Bool(i)` (nicht Null ist wahr).
- Es gibt keine Arrays, Strukturen oder String-Verkettungen; Wenn Sie „mehrere Slots“ benötigen, verwenden Sie das benannte globale/objektbezogene Flag (§9), und es gibt eine Obergrenze für die Anzahl der Slots.
- Regeln für Handle-Lesevorgänge: `Alive(u)` / `Exists(u)` sind immer sicher; Andere Lesevorgänge von `null` oder verschwundenen Objekten sind Laufzeitfehler (§12), eine stille Rückgabe von 0 ist nicht zulässig.

## 4. Lexikon <a id="4-词法"></a>

```
ident      := [A-Za-z_][A-Za-z0-9_]*
int_lit    := dec | "0x" hex
fixed_lit  := dec "." dec "f"
string_lit := '"' (任何非引号字符，允许 \\" 与 \\\\ 转义) '"'
keyword    := script | version | void | decide | if | else | for | in | while
            | return | break | continue | true | false | null | int | Fixed
            | bool | Unit | House | Cell | Type | Weapon
```

Bei Sprachbezeichnern muss die Groß-/Kleinschreibung beachtet werden. Engine-Namen (Typ-IDs, INI-Schlüssel, Abschnittsnamen) werden entsprechend der ASCII-Groß-/Kleinschreibung gefaltet, im Einklang mit der INI-Behandlung von gamemd.

## 5. Ausdrücke <a id="5-表达式"></a>

Priorität von niedrig nach hoch: `||`, `&&`, `== != < <= > >=`, `+ -`, `* / %`, ein Yuan `! -`, Anruf/Mitglied.

- `&&`, `||` Kurzschluss; Bedingung muss `bool` sein.
- Ganzzahldivision/Modulo-Kürzung in Richtung Null; Eine Division durch Null ist ein Laufzeitfehler.
- Keine implizite Typkonvertierung: `int + Fixed` ist ein statischer Typfehler.
- Nur integrierte Funktionsaufrufe, keine Benutzerfunktionen (also keine Probleme mit Rekursion/Aufrufdiagrammen). Mehrere Logikelemente werden mithilfe mehrerer Handler ausgedrückt.

## 6. Erklärung <a id="6-语句"></a>

```
stmt := decl | assign | call ";" | if | for | while | return | break | continue | block
decl := Type ident "=" expr ";"
assign := ident "=" expr ";" | ident ("+=" | "-=") expr ";"
if := "if" "(" expr ")" block ("else" (if | block))?
for := "for" ident "in" expr ".." expr block
while := "while" "(" expr ")" block
block := "{" stmt* "}"
```

- Variablen müssen zum Zeitpunkt der Deklaration im Blockbereich initialisiert werden.
- Die Ober- und Untergrenze von `for` werden jeweils einmal ausgewertet und `step` ist immer 1; Der Schleifenkörper wird basierend auf der Anzahl der Schritte berechnet.
- `while` Es gibt keine statische Obergrenze und das Budget wird zur Deckung der Untergrenze verwendet; Endlosschleife → das Skript wird deaktiviert (§12) und das Spiel geht weiter.
- `return` hat keinen Wert im `void`-Handler; Es muss einen Wert im `decide`-Handler haben und alle Pfade müssen Rückgabewerte haben (statische Prüfung).

## 7. Handler- und Ereignistabelle (v1 zehn Punkte) <a id="7-handler-与事件表v1-十个点"></a>

Der Name und die Unterschrift jedes Handlers sind festgelegt; Schreiben nicht implementierter Namen → lädt Fehler und listet verfügbare Namen auf (wird nicht stillschweigend ignoriert). Alle Handler werden im selben Skript in der Deklarationsreihenfolge und in den Skripten in der Ladereihenfolge registriert.

| Handler | Parameter | Website aufrufen | Bemerkungen |
|---|---|---|---|
| `OnScenarioStart` | — | Nach dem Laden der Szene und vor dem ersten Bild | Global/Flag | initialisieren
| `OnFrame` | — | Ende der Modulphase, jeder `Stride` Frame | Standard 15 (1 Sekunde); Führen Sie nur Dinge aus, die sich auf „Objekte beziehen, die sich auf diesen Frame beziehen“ |
| `OnWeaponFire` | `Unit firer, Unit target, Type weapon` | Nach dem Brennen und Absenden | Das Ergebnis ist wirksam |
| `OnDamage` | `Unit victim, int amount, Unit attacker` | Nach Verletzungseinreichung | Schreibgeschützte Benachrichtigung |
| `decide int OnTakeDamage` | `Unit victim, int amount, Unit attacker, Type warhead` | Vor Schadensmeldung synchronisieren | Zurück zum endgültigen Blutabzug, eingeklemmt in `0..2*amount` |
| `OnObjectDied` | `Unit victim, Unit killer` | Unterwerfung nach dem Tod | `killer` kann `null` | sein
| `OnBuilt` | `Unit building, House owner` | Nachdem der Bau abgeschlossen und eingereicht wurde | |
| `OnUnitComplete` | `Unit unit, House owner` | Nach Auslieferung des Geräts ab Werk | |
| `decide bool OnProductionAllowed` | `House house, Type type` | Ermittlung der Produktionslizenz, Synchronisierung | `false` bedeutet Ablehnung, die Engine wird sie wie gewohnt ablehnen und das Konto | aufzeichnen
| `OnSuperWeaponReady` | `House house, Type sw` | Nachdem Chaowu fertig und eingereicht ist | |

Timing-Regeln (im Einklang mit dem Wasm-Modul, um zukünftige Konflikte zwischen den beiden Semantiksätzen zu vermeiden):

- `decide` Der Klassenhandler wird nur synchron am Engine-Übermittlungspunkt aufgerufen, ohne Warteschlange oder erneuten Eintritt, und der Befehl ist der Befehl der Objekterstellung seriell.
- Gewöhnliche Ereignisse werden am Übermittlungspunkt in die Skriptwarteschlange geschrieben und in der Befehl ihres Eintritts in die Warteschlange zu Beginn der Modulphase des nächsten Frames übermittelt; Es gibt keine Rückrufe im selben Frame, um eine Abhängigkeit von der Wiedereintrittsreihenfolge zu vermeiden.
- Modulphasenposition: Ende des Trigger-Schritts von `advance_master_frame` (nach der Kartentrigger-Abfrage, vor Leichentuch/Teams/Objektdrehungen/Fabriken/Häusern), gleicher Slot wie RFC 0001 §5.

Nachfolgende Versionen werden `TargetChanged`, `FireAllowed`, `Retaliate`, `DeployAllowed`, `Promoted`, `Cloaked` usw. hinzufügen; Jedes Mal, wenn ein Punkt hinzugefügt wird, müssen der Clearing-Anrufpunkt und mögliche Aktionen in die Tabelle geschrieben werden.

## 8. Host-Funktion (v1-Manifest) <a id="8-host-函数v1-清单"></a>

Der Namespace verwendet die Form `Owner.Verb`, alle sind integrierte Funktionen und benutzerdefinierte Namen mit demselben Namen werden nicht akzeptiert.

**Einheit**: `Alive(u)`, `Health(u)`, `MaxHealth(u)`, `SetHealth(u, n)`, `TypeOf(u)`, `HouseOf(u)`, `CellOf(u)`, `Mission(u)`, `SetMission(u, mission)`, `IsOnMap(u)`, `Veterancy(u)`

**Haus**: `Owner(h)`, `IsPlayer(h)`, `Credits(h)`, `SetCredits(h, n)` (mit oberen und unteren Begrenzungsklemmen), `CountUnits(h, Type)`, `Defeat(h)`, `IsDefeated(h)`

**Typ**: `Type("E1")` (gibt `null` zurück, wenn es nicht existiert), `Cost(Type)`, `TechLevel(Type)`, `IsBuilding(Type)`, `IsInfantry(Type)`

**Zelle**: `Cell(x, y)`, `X(c)`, `Y(c)`, `Distance(a, b)` (Rückgabe `Fixed`), `CellOf(u)`

**Welt**: `NearestUnit(c, Type, range)` (derselbe Abstand basiert auf der Erstellungsserie, je nachdem, welcher Wert kleiner ist, das einzige Ergebnis), `NearestEnemy(h, c, range)`, `Frame()` (aktuelle Bildnummer, `int`)

**Zufällig**: `Random(lo, hi)` (`int`, geschlossenes Intervall)

**Aktion**: `Nuke(h, c)`, `Spawn(Type, h, c)`, `Reinforce(h, Type, n)`, `Notify(h, "text")`

**Staat**: `Global("name")`, `SetGlobal("name", n)`, `Flag(u, "name")`, `SetFlag(u, "name", n)`, `ClearFlag(u, "name")`

**Regeln** (schreibgeschützt, v1 enthält nur diese Elemente): `RuleInt("General", "SomeKey")` Es wird erst geöffnet, wenn es implementiert ist; v1 bietet keine Schnittstelle zum Lesen von Regeln, um eine Halbsatzsemantik zu vermeiden.

Zwang:

- Es wird keine Abfrage bereitgestellt, die eine Sammlung zurückgibt. Wenn Sie Statistiken für „alle Einheiten“ erstellen möchten, verwenden Sie eine Engine-seitige Aggregation wie `CountUnits`.
- Hostnamen, die nicht aufgeführt sind, melden während des Ladezeitraums einen Fehler und werden zur Laufzeit nicht abgedeckt.
- Zusätzlich zur Anzahl der Schritte zählt jeder Host-Aufruf eine zusätzliche „Arbeitslast“ (gescannte Objekte werden anhand der Anzahl der Objekte berechnet), was mit dem Abrechnungskaliber von wasm übereinstimmt, um zu verhindern, dass ein Anruf das Budget umgeht.

## 9. Staatsmodell <a id="9-状态模型"></a>

- Skript global: `Global`/`SetGlobal`, der Schlüssel ist der Symbolname und der Wert ist `int`. Beschränkung pro Skript auf 64 Schlüssel, 64-Bit-Werte.
- Flag pro Objekt: `Flag`/`SetFlag`, Schlüsselsymbolname + `int` Wert; Darf nur an `Unit`/`House` aufgehängt werden, jedes Skript hat eine Obergrenze von 16 Schlüsseln pro Objekt.
- Timer/Warteschlange: Bei `Stride` zählt nur die auf der Engine-Seite zu liefernde Warteschlange, und das Skript kann keine eigene Uhr erstellen.
- Alle Staaten umfassen Archivierung, Status-Hashing und Online-Verifizierung (§10).

## 10. Archiv und online <a id="10-存档与联机"></a>

Dem Archiv wird ein neuer Skriptstatus hinzugefügt:

```
ScriptState {
    slots: [ { name, version, bytes_hash, globals, flags, pending_queue, stride_phase, budget_used, disabled } ]
}
```

- Das Archiv speichert nur `bytes_hash`, nicht den Skripttext; Lesen Sie die Dateien in der Mod/Map erneut und vergleichen Sie die Hashes beim Laden. Inkonsistenz → Laden und Spezifizieren verweigern („script scripts/x.vscr geändert: erwartet A, tatsächlich B“), kein „teilweises Laden“ durchführen.
- Es wird ein neues Drahtfeld hinzugefügt, das alte Layout wird immer mit Leerzeichen gefüllt und der Skriptstatus wird übertragen (der Schalter ist „kein Skript“), was mit dem `npatch_inputs`-Ansatz von NPatch konsistent ist.
- Mehrspieler-Lobby: `(name, version, bytes_hash)` des Skript-Slots gibt `multiplayer_rules_digest` ein und gibt einen für Spieler lesbaren Eintragsnamen in `app::rules_parts` („Skript-Inkonsistenz: nuke.vscr Version 2 ≠ 3“); `src/lib/rulesDiff.ts` fügt entsprechende Texterstellung hinzu. Wenn es Unstimmigkeiten gibt, verweigern Sie den Start des Spiels und bleiben Sie nicht hängen.

## 11. Budget und Ausführung <a id="11-预算与执行"></a>

- Das Budget für einen einzelnen Callback-Schritt beträgt standardmäßig `100000` Schritte (konfigurierbar), und das Gesamtbudget pro Frame beträgt `1000000` Schritte; Beide Zahlen werden nach der Messung eingefroren und in das Dokument geschrieben, anstatt im Code verstreut zu sein.
- Abrechnung: 1 Schritt für Anweisungen, 1 Schritt für Ausdrucksknoten, Hostaufrufe werden basierend auf der Arbeitslast angehängt (Attribut lesen 1, Einzelobjektscan 1 pro Objekt, Aggregation basierend auf der Rückgabegröße).
- Verarbeitung bei Überschreitung des Budgets: Dieser Rückruf wird **einmal** auf den nächsten Frame verschoben; Wenn der nächste Frame immer noch über dem Budget liegt → verwerfen Sie den Rückruf und zeichnen Sie das Protokoll auf, und das Skript wird nicht deaktiviert. `decide` Klasse über Budget → Den „unveränderten“ Standardwert zurückgeben (`OnTakeDamage` gibt den Originalwert zurück, `OnProductionAllowed` gibt `true` zurück), um sicherzustellen, dass die Engine weiterläuft.
- Pro Frame werden maximal `4096` Datensätze geliefert; Wenn die Warteschlange voll ist, wird die älteste verworfen und `Notify` dem Host mitgeteilt (nur Einzelmaschine/Host).

## 12. Fehlerbehandlung <a id="12-错误处理"></a>

- Ladezeitraum: Dateiname, Zeile, Spalte, Fehlercode, lesbare Informationen; Alle Fehler werden gleichzeitig gemeldet (hört nicht beim ersten Fehler auf), bis zu 32 Fehler. Skripte, die nicht geladen werden können, nehmen nicht an diesem Spiel teil und das Spiel meldet „Skript X konnte nicht geladen werden und wurde übersprungen“.
- Laufzeit: Typfehler können nicht auftreten (statisch geprüft); `null` Dereferenzierung, Division durch Null, Out-of-Bounds-Handle, Budgetüberschreitung → Das Skript ist deaktiviert, die generierten Effekte werden nicht zurückgesetzt, das Spiel fordert einmal dazu auf und schreibt ein Protokoll. Niemals in Panik geraten, niemals das Spiel unterbrechen.
- Alle externen Daten (INI-Werte, Kartensegmente, Dateien) werden am Ausgang geklemmt: `Budget` wird in `[1000, 1000000]` geklemmt, `Stride` wird in `[1, 450]` geklemmt, übergroße/negative Zahlen werden auf den Standardwert zurückgesetzt und protokolliert.

## 13. Gewissheit <a id="13-确定性"></a>

- Die Rundungsregeln für Ganzzahlumbruch, `Fixed` Sättigung und `util::fixed_math` sind in diesem Dokument eingefroren; Cross-Platform verlässt sich nur auf diese Regeln und verwendet kein `f32/f64`.
- Befehl: Skript-Ladereihenfolge → wie Dateideklarationsreihenfolge → Warteschlangen-FIFO; Objektübergreifende Ereignisse werden durch serielle Erstellung erstellt. Abfragen werden durch `(距离, creation serial)` unterbrochen.
- Zufällig: `Random` übernimmt den Wert aus einem unabhängigen Substream, der von `(scenario seed, script slot, frame, handler, 调用序号)` abgeleitet ist, und die Domänenbezeichnung wird von den nativen und wasm-Streams getrennt; Skripte, die `Random` nicht aufrufen, haben keinen Einfluss auf die native Zufallssequenz.
- Liest keine Wanduhren, liest keine Umgebungsvariablen, verlässt sich nicht auf die Iterationsreihenfolge von `HashMap`; Der Host durchsucht Indizes anstelle der Hash-Durchquerung.

## 14. Beziehung zu wasm <a id="14-与-wasm-的关系"></a>

- Gemeinsam: Ereignispunkte, Hostsemantik (Eigenschaften/Aktionen/Dekoratoren/Budgetkaliber), Archivbits, Online-Digest-Einträge.
- Nicht geteilt: Ausführungsmethode (Interpretation vs. Sandbox-Bytecode), Autoren-Toolkette, Leistungsobergrenze.
- Auf Produktebene kann nur vscr gesendet werden; Wenn wasm in Zukunft verbunden wird, wird anstelle eines zweiten Regelsatzes ein zweites Ausführungs-Backend zur gleichen Hosttabelle hinzugefügt. Auf diese Weise degeneriert „Kann es wasm ersetzen?“ zu „Sollten wir das schwere Algorithmusmodul beibehalten“ und wird nicht zu zwei Sätzen von Semantiken, die miteinander driften.

## 15. Werkzeuge <a id="15-工具"></a>

- `vscrc` (Prüfer unter `src/bin/`): `--check <file>` Analysieren + statische Prüfung und Diagnose drucken; `--hooks` Listen Sie die in dieser Version verfügbaren Handler- und Hostfunktionen auf; `--hash` Skript-Hash drucken. CI erfordert keinen neuen Workflow, der Checker läuft innerhalb vorhandener Rust-Tests.
- TextMate-Syntaxdatei (`.vscr` hervorgehoben), mit Dokumenten verteilt.
- Es gibt 3 Beispielskripte: erste Atombombe, halbierter Schildschaden und regelmäßige Überprüfung der verbleibenden Soldaten, um die Niederlage festzustellen.

## 16. Version <a id="16-版本"></a>

- `version 1` Die Schnittstelle ist für dieses Dokument eingefroren. Die kleine Sprachversion fügt nur den Handler-/Hostnamen hinzu und ändert nichts an der Semantik; Die große Version kann die Semantik ändern, und die Dateien der alten Version werden weiterhin gemäß der alten Semantik ausgeführt (die Engine behält zwei Sätze von Interpreterregeln bei oder weigert sich, sie zu laden und zu erklären).
- Der Skript-Hash deckt die Dateibytes ab; Die Sprachversion und die Hostversion werden verdaut, um „unterschiedliche Semantiken für Skripte mit demselben Namen“ zu vermeiden.

## 17. Beispiel <a id="17-示例"></a>

```c
script "First Shot Nuke" version 1

void OnScenarioStart() {
    SetGlobal("nuked", 0);
}

void OnWeaponFire(Unit firer, Unit target, Type weapon) {
    if (Global("nuked") != 0) return;
    if (HouseOf(firer) == HouseOf(target)) return;
    if (IsBuilding(TypeOf(target))) return;

    SetGlobal("nuked", 1);
    Nuke(Owner(HouseOf(firer)), CellOf(target));
    Notify(Owner(HouseOf(firer)), "First blood: nuke launched.");
}

decide int OnTakeDamage(Unit victim, int amount, Unit attacker, Type warhead) {
    if (TypeOf(victim) != Type("GAPOWR")) return amount;
    if (Flag(victim, "shielded") == 0) return amount;
    return amount / 2;
}

void OnFrame() {
    if (IsDefeated(Owner)) return;
    if (CountUnits(Owner, Type("E1")) == 0) Defeat(Owner);
}
```

## 18. Erkennen Sie den Landepunkt <a id="18-实现落点"></a>

- Der Sprachkern befindet sich in der Kernkiste: `src/script/{lexer,parser,ast,check,ir,eval,state}.rs`. Es hat keine externen Abhängigkeiten und kann unter wasm32 kompiliert werden.
- Sampling-/Verkabelungsverstärker `src/sim/script_host.rs`: Der Besitzer der Sim sorgt für Lesen, Schreiben und Aktionen. Die Skriptseite enthält nur das Handle und kopiert nicht den Status.
- Anlaufstellen: Ereignis-Einreichungsstelle von `trigger_runtime`, Genehmigungsstelle von `production`/`factory`, Schadens-Einreichungsstelle, Todes-Einreichungsstelle; Die Modulphasenvereinheitlichung wurde in `advance_master_frame` hinzugefügt.
- Archiv: `sim/snapshot` `ScriptState` hinzugefügt und die Migrationskette wird gemäß dem Präzedenzfall von `npatch_inputs` verarbeitet.
- Tests: Parser (keine Panik bei fehlerhaften Eingaben), statische Prüfung, Budget (bei Überschreitung verzögern/verwerfen), Determinismus (dasselbe Skript wird zweimal mit demselben Hash ausgeführt), Archiv-Roundtrip, Ablehnung von Online-Digest-Inkonsistenzen, Isolierung von Ladefehlern.

## 19. Meilensteine <a id="19-里程碑"></a>

| Bühne | Inhalt | Größenschätzung |
|---|---|---|
| M1 | Lexer + Parser + alle statischen Prüfungen + `vscrc --check` | ~900 Zeilen + Tests |
| M2 | Dolmetscher + Budget + 3 Bearbeiter (`OnScenarioStart`/`OnWeaponFire`/`decide OnTakeDamage`) | ~800 Zeilen |
| M3 | Verbleibender Handler + Abschluss der Hostfunktion + Zustandsmodell | ~700 Zeilen |
| M4 | Archiv/Hash/Online-Digest + Migration + Fixierung einfrieren | ~400 Zeilen |
| M5 | Dokumentation, Beispiele, TextMate-Syntax | Dokumentation |

## 20. Ausstehende Probleme <a id="20-待定问题"></a>

1. `Fixed` Multiplikation und Division werden schließlich von `fixed` durchgeführt. Der Standardpfad der Kiste ist immer noch der vorhandene Pfad von `util::fixed_math` – er muss vor M1 ermittelt werden, sonst wird das plattformübergreifende Hashing instabil.
2. `OnFrame` Ob standardmäßig geöffnet werden soll (Standard ist einmal pro Sekunde) und ob die tatsächlichen Kosten von `CountUnits` unter 20.000 Einheiten liegen, muss M2 nachtesten, bevor die Budgetzahl eingefroren wird.
3. Die INI-Schreibmethode des in die Karte eingebetteten Skripts (ob die mehrzeilige Zeichenfolge bei der INI-Analyse von gamemd intakt beibehalten werden kann) muss überprüft werden, bevor eine Entscheidung getroffen wird, andernfalls wird nur `File=` unterstützt.
4. Schlüssellimit pro Objekt-Flag (16 sind ausreichend) und ob das Flag „nach Typ“ erforderlich ist.
5. Die Methode zum Zusammenführen mit der RFC 0001-Hosttabelle: Ob die beiden Tabellensätze oder vscr direkt die Schnittstellendefinition von wasm lesen; Letzteres wird bevorzugt, muss aber vor der Implementierung des RFC entschieden werden.
