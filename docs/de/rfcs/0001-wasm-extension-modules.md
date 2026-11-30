---
layout: default
title: "RFC 0001: Wasm-Erweiterungsmodule"
lang: de
---

# RFC 0001: Wasm-Erweiterungsmodule <a id="rfc-0001-wasm-extension-modules"></a>

[English](../../rfcs/0001-wasm-extension-modules.md) · [简体中文](../../rfcs/0001-wasm-extension-modules.zh-CN.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


[简体中文](0001-wasm-extension-modules.zh-CN.md)

| | |
| --- | --- |
| RFC-Version | 0,0,20 |
| Status | Entwurf |
| Erstellt | 16.11.2026 |
| APIs | `vera:sim@1`, `vera:client@1` (vorgeschlagen) |

**Entwurfsstatus.** Engine-Code landet nach RFC-Akzeptanz. Experimente zur Beantwortung des [open questions](#open-questions) gehören außerhalb des Engine-Quellbaums.

## Zusammenfassung <a id="summary"></a>

Mods und Karten können ein Simulationsmodul, `rules.wasm`, und ein UI-Modul, `ui.wasm`, liefern. Die Engine lädt kompilierte Module in eine Sandbox. Simulationsmodule verändern das Gameplay durch Eigenschaften, Variablen, Ereignisse und Aktionen. Clientmodule bauen Schnittstellen zu Knoten auf. Offizielle SDKs zielen auf TypeScript und Rust ab. Andere Sprachen können auf [module ABI](#5a-languages-and-sdks) abzielen. Das [API appendix](0001-wasm-extension-modules-api.md) gibt Funktionssignaturen, feste Layouts und numerische IDs an.

## Ziele <a id="goals"></a>

1. Lassen Sie Modder das Gameplay und die Benutzeroberfläche ändern, ohne die Engine zu modifizieren.
2. Alle Spieler führen dieselben Simulationsmodule mit identischen Ergebnissen auf jeder unterstützten Plattform, einschließlich Browsern, ohne Desyncs aus.
3. Melden Sie Modulfehler vor einem Spiel und verweigern Sie den Start. Deaktivieren Sie während eines Spiels ein fehlerhaftes Modul, erklären Sie den Spielern den Grund und setzen Sie das Spiel fort.
4. Module haben keinen Datei- oder Netzwerkzugriff. Simulationsmodule haben keine Uhr. Die Renderzeit des Clients dient nur der Anzeige. Zählerarbeit nach Betriebsanzahl. Clients können lokal sichtbare Zustands- und erlaubte Variablen lesen. Simulationsmodule wählen aus, was ihre Benachrichtigungen offenlegen.
5. Behalten Sie das Standard-Gameplay bei, wenn weder der Mod noch die Karte Module bereitstellt oder Erweiterungsschlüssel verwendet.
6. Module, die nur von wenigen Objekten oder Typen verwendet werden, dürfen Schlachten mit 20.000 Einheiten nicht verlangsamen.
7. Ein Red Alert 2-Modder kann mit einer Vorlage beginnen und das Ergebnis innerhalb von Minuten im Spiel sehen.

## Nicht-Ziele <a id="non-goals"></a>

- Native Plugins (`.dll`, `.so`) oder alles, was außerhalb der Sandbox geladen wird.
- Quellcode in der Engine. Die Engine analysiert, kompiliert oder interpretiert niemals eine Quellsprache und bettet auch nicht deren Laufzeit ein.
- Offenlegen von Engine-Interna wie Speicherlayouts, nativen Adressen, internen Objektindizes, Speicherslots oder der Grafik-API des Renderers. Objekthandles sind Erstellungsserien (Abschnitt 5).
- Objekttypen während eines Spiels hinzufügen.
- Ersetzen des Lagerabzugssystems. Module erweitern es.
- Bearbeiten des Kartengeländes. Module können keine Überlagerungen wie Wände und Brücken platzieren oder entfernen oder Kacheln wechseln. Lageraktionen, die Erz hinzufügen oder entfernen, bleiben verfügbar.

## Bedingungen <a id="terms"></a>

| Begriff | Bedeutung |
| --- | --- |
| Referenz/Handle | Eine Referenz identifiziert ein Objekt, einen Typ, eine Zelle, einen Wegpunkt oder einen globalen Zustand. Ein Simulationsobjekt-Handle ist eine Erstellungsserie, die niemals wiederverwendet wird. Clientknoten verwenden lokale Seriennummern. Null ist null. |
| Auslöser/Tag | Ein Trigger enthält Ereignisse, Filter und Aktionen. Aktienkarten verknüpfen Auslöser über Tags mit Objekten oder Zellen. Module können sie auch direkt binden. |
| Modultrigger | Ein von einem Modul erstellter Trigger, der über `Vera.Tags` oder `trigger_bind` gebunden ist oder eine Modulaktion oder einen Entscheidungshandler trägt. |
| Sicherer Punkt | Ein Punkt vor einer Berechnung, nach ihrem Abschluss oder nach einem Batch-Commit, an dem die unmittelbaren Aktionen eines Triggers ausgeführt werden können (Abschnitt 5). |
| Rahmen / Renderrahmen | Die Spielzeit wird in Simulationslogikrahmen gemessen. Ein Renderframe ist ein lokaler Anzeigezyklus. Kartenentfernungen verwenden Leptonen, mit 256 Leptonen pro Zelle. |

## Was ein Modder sieht <a id="what-a-modder-sees"></a>

### Dateien <a id="files"></a>

```
Mods/MyMod/
  mod.ini        ; Needs= and other mod.ini keys. No module keys here.
  rulesmd.ini    ; [VeraWasm] API version, budgets and map policy. Binds tags to types.
  rules.wasm     ; Simulation module
  ui.wasm        ; UI module
```

Eine Karte deklariert ihre API- und Modulgrößen in `[VeraWasm]`. Die Abschnitte `[VeraWasmRulesPack]` und `[VeraWasmUIPack]` enthalten komprimierte, Base64-kodierte Daten, aufgeteilt auf nummerierte Zeilen. Das Tool `asset` bettet die Module zum Laden ein, extrahiert sie und validiert sie. Siehe [appendix INI keys](0001-wasm-extension-modules-api.md#ini-keys) für Schlüssel, Standardeinstellungen und Kodierung.

Das Einbetten von Abschnitten hängt nicht von Kommentaren, leeren Abschnitten, der Abschnittsreihenfolge oder der Tastenreihenfolge ab, die Karteneditoren beim Speichern löschen oder neu anordnen. `asset` kann eine von einem Editor gespeicherte Karte erneut einbetten und validieren.

### Binden eines Triggers an einen Typ <a id="binding-a-trigger-to-a-type"></a>

```ini
; The mod's rulesmd.ini
[E1]
Vera.Tags=GIPanicTag     ; Every E1 receives this tag's trigger

[GIPanicTag]
Trigger=GIPanic

[GIPanic]
Event=TakeDamage
Where1=Subject.HealthPercent<30      ; All filter clauses must pass (section 6a)
Where2=Var(Subject,Panicked)=0
Action1=SetVar(Subject,Panicked,1)   ; Immediate atomic action: later damage to this E1 in the same frame fails Where2
Action2=Wasm:giPanic     ; Run giPanic in the mod's rules.wasm (section 2)
Repeat=Repeating         ; A TagRepeat value
```

Jeder E1 führt seine eigene Instanz von `GIPanic` aus (Abschnitt 7). Nur ein E1 unter 30 % Gesundheit mit `Panicked` gleich 0 liefert einen Datensatz. Der Motor filtert Schäden an anderen E1 heraus. Die atomare `SetVar`-Aktion schreibt die Variable, wenn der Trigger ausgelöst wird, sodass jedes E1 nur einen Datensatz liefert. Abschnitt 6a definiert die Syntax. Deklarieren Sie Variablen ohne Modul in `[VeraVars]`. Zuordnen von Triggern, die in FinalAlert2-Aufrufmodulfunktionen durch Aktion 100036 bearbeitet wurden.

### Modulcode <a id="module-code"></a>

Nur das kompilierte Modul erreicht die Engine. Autoren behalten die Quelle und den Compiler in ihrer Toolchain. Beide offiziellen SDKs zeigen unten das gleiche Verhalten. Binden Sie den Typ entweder in INI oder Code. Registrieren Sie mit der oben genannten INI den benannten Rückruf und lassen Sie die Triggererstellung im Code weg.

```ts
// TypeScript (AssemblyScript-compatible)
import { Trigger, Event, Prop, Op, Techno, Mission, Var, VarTarget, ActionDef, Target, Rules,
         TakeDamageEvent, namedAction, onScenarioStart, onFrame, Every } from "@vera20k/sdk";

import { Panicked } from "./generated/vars";

function giPanic(e: TakeDamageEvent): void {
  Techno.setMission(e.victim, Mission.Hunt);   // One host call: set(subject, Mission, Hunt)
}
namedAction("giPanic", giPanic);       // String literal: the SDK extracts it at build time into vera.actions for INI lookup

onScenarioStart((): void => {
  Trigger.on(Event.TakeDamage)
    .bind(Rules.technoType("E1"))                  // One instance per E1 (section 7)
    .where(Prop.HealthPercent, Op.Lt, 30)
    .whereVar(VarTarget.Subject, Panicked, Op.Eq, 0)
    .immediate(ActionDef.setVar(Target.Subject, Panicked, 1))   // Atomic action runs when the trigger fires
    .enqueue(giPanic).done();                              // Calls trigger_create and trigger_bind
});

onFrame(new Every(15), (): void => {
  if (Var.local(3).get() != 0) {    // Red Alert 2 local variable 3
    // ...
  }
});
```

```rust
// Rust SDK
use vera20k_sdk::prelude::*;
use vera20k_sdk as vera;

use generated::vars::PANICKED;

fn gi_panic(e: &TakeDamageEvent) {
    e.victim().set_mission(Mission::Hunt);
}

#[vera::on_scenario_start]
fn start() {
    let panic_action = named_action!("giPanic", gi_panic);
    Trigger::on(Event::TakeDamage)
        .bind(rules::techno_type("E1"))
        .where_prop(Prop::HealthPercent, Op::Lt, 30)    // where is a Rust keyword
        .where_var(VarTarget::Subject, PANICKED, Op::Eq, 0)
        .immediate(ActionDef::set_var(Target::Subject, PANICKED, 1))
        .enqueue(panic_action).done();
}

#[vera::on_frame(every = 15)]
fn check_waves() {
    if Var::local(3).get() != 0 {
        // ...
    }
}
```

Jedes SDK erstellt `rules.wasm` oder `ui.wasm` mit einem Befehl. Aus den Anhangstabellen werden Funktionen wie `Techno.setMission` und `Trigger.on` generiert. Jeder Wrapper führt nur die in [appendix section 3](0001-wasm-extension-modules-api.md#3-sdk-mappings) aufgeführten Host-Aufrufe durch, normalerweise genau einen (Abschnitt 5a). Paketnamen sind Platzhalter.

### Beispiel: Starten Sie eine Atombombe, wenn die erste Einheit feuert <a id="example-launch-a-nuke-when-the-first-unit-fires"></a>

Binden Sie einen `Fire`-Auslöser an die erste Einheit auf der Karte, indem Sie ihn seriell erstellen. Wenn es abgefeuert wird, wirft die Modulaktion eine Atombombe auf die Zielzelle.

```ts
// TypeScript (AssemblyScript-compatible)
import { Trigger, Event, Find, Prop, Op, Category, Action, FireEvent,
         NO_HANDLE, onScenarioStart } from "@vera20k/sdk";

function nukeAtTarget(e: FireEvent): void {
  Action.nukeStrike(e.targetCell, e.house);   // Target cell captured at firing, one action call
}

onScenarioStart((): void => {
  const first = Find.objects()
    .where(Prop.Category, Op.Ne, Category.Building)
    .where(Prop.Category, Op.Ne, Category.Projectile)
    .first();                                    // One find: lowest creation serial, or NO_HANDLE
  if (first != NO_HANDLE) {
    Trigger.on(Event.Fire).bind(first).once().enqueue(nukeAtTarget).done();
  }
});
```

- Ein Datensatz wird nur übermittelt, wenn dieses Gerät feuert. Die Feuerstellen anderer Einheiten überprüfen einmal ihre eigene Flagge und kehren zurück (Abschnitt 15).
- `.once()` löst den Auslöser nur einmal aus. Lassen Sie es weg, um bei jedem Schuss eine Atombombe abzufeuern.
- Die Objektbindung verschwindet mit dem Objekt, sodass der Auslöser nicht mehr feuert, wenn die Einheit stirbt. Der Trigger selbst bleibt in der Trigger-Laufzeit, bis er mit `Trigger.remove` (Abschnitt 7) entfernt wird.
- INI kann kein einzelnes Objekt auswählen. `Vera.Tags` bindet Typen. Wählen Sie einzelne Objekte im Code aus.

## Design <a id="design"></a>

### 1. Zwei Welten <a id="1-two-worlds"></a>

| | Simulation (`rules.wasm`) | Kunde (`ui.wasm`) |
| --- | --- | --- |
| Schnittstelle | `vera:sim@1` | `vera:client@1`, every function prefixed with `client_` |
| Läuft auf | Jede Maschine im Gleichschritt | Nur lokaler Computer |
| Deterministisch | Ja | Nein |
| Kann sich ändern | Gameplay-Status durch seinen Engine-Eigentümer | UI-Knoten, Kamera, Cursor, lokale Einstellungen und Sound |
| Beeinflusst das Gameplay durch | Aktionen, Eigentumsschreibvorgänge, Variablen, Missionen für die Einheiten jedes Hauses und Befehle für Computerhäuser | Standard-Spielerbefehle und -Nachrichten über den Befehlsstrom |
| Motorseite | `sim/` | `ui/`, `render/`, `audio/` |

Es gilt die bestehende Abhängigkeitsregel. `sim/` hängt niemals von `render/`, `ui/`, `audio/` oder `net/` ab. Der Loader lehnt ein Simulationsmodul ab, das `client_*`-Funktionen importiert, und ein Client-Modul, das Simulationsfunktionen importiert.

- Für die Simulation zum Client ist kein Netzwerkverkehr erforderlich. Der Client liest den sichtbaren Status und die Variablen, die seine Sichtbarkeit zulässt. Ein Simulationsmodul verwendet `send_notify`, um die Maschine eines Zielhauses zu benachrichtigen.
- Der Client zur Simulation verwendet nur den Befehlsstream. Standard-Spielerbestellungen durchlaufen die übliche Eingabevalidierung. Nachrichten gelangen wie Spielerbefehle in den Befehlsstrom (Abschnitt 10). Wiedergabeen und Netzwerkspiele beachten beides.

### 2. Modulquellen: Mods und Karten <a id="2-module-sources-mods-and-maps"></a>

Mods und Karten verwenden dieselbe API und dieselben SDKs. Die Engine weist ihnen ihre Berechtigungen zu.

| | Mod | Karte |
| --- | --- | --- |
| Bestellen | Zuerst | Nach dem Mod, folgende INI-Schichtung |
| `on_rules` | Nach `RULESMD.INI`, `LANGRULE.INI` und der Modusebene | Nach der Kartenebene werden die Ergebnisse des Mods angezeigt |
| Betriebsbudget | Deklariert im `[VeraWasm]` des Mods, begrenzt durch die Engine | des Mods erhöht werden |
| Größe | Vorbehaltlich Dateigrößenbeschränkungen | Vorbehaltlich einer Einbettungsbeschränkung |
| Benutzeroberfläche | Kann die Match-Schnittstelle | ersetzen oder neu anordnen Nur Overlay, es sei denn, der Mod gewährt mehr Zugriff |

Der Mod steuert Kartenmodule im Abschnitt `[VeraWasm]` seines `rulesmd.ini`.

```ini
; The mod's rulesmd.ini
[VeraWasm]
Api=1.0              ; API major.minor required by the mod's modules
Budget=200000        ; Mod module budget per frame, capped by the engine
MapBudget=100000     ; Map module budget per frame under this mod
MapWasm=yes          ; no: maps with modules cannot start under this mod
MapUI=overlay        ; overlay, full or no
```

- Diese Schlüssel befinden sich in `rulesmd.ini`, was der Mod-Digest abdeckt. Es schließt `mod.ini` aus. Jeder Spieler im Raum vergleicht somit die gleichen Schlüssel (Abschnitt 11).
- Lesen Sie jedes `[VeraWasm]` aus einer eigenen Datei, ohne Überlagerung. Lesen Sie den Mod-Abschnitt aus dem `rulesmd.ini` des Mods vor den anderen Ebenen und den Kartenabschnitt aus der Karte. Die Karte kann die Schlüssel des Mods nicht ändern. Sein eigenes `[VeraWasm]` enthält nur die Einbettungsschlüssel `Api=` und `StorageId=`.
- Ohne einen ausgewählten Mod sind Kartenmodule mit dem Standardbudget der Engine und der Nur-Overlay-Benutzeroberfläche zulässig.
- Bei den Werten handelt es sich um Vorschau-Standardwerte (Abschnitt 15.4). Siehe [INI key table](0001-wasm-extension-modules-api.md#ini-keys).
- **Dateien, die mit einer Karte verteilt werden, haben nur Kartenberechtigungen.** Dateien, die eine Plattform mit einer Karte verteilt, wie zum Beispiel Kartendateien, die als versteckter Mod installiert sind, haben die Karte als Quelle. Ihre `rules.wasm`, `ui.wasm`, `[VeraWasm]` und Typbindungen können das Budget, die Berechtigungen oder der Befehl eines Mods nicht erhalten. Der Distributor teilt der Engine diese Quelle mit oder lehnt angehängte Dateien ab, die Module enthalten. Kartenmodule werden nur in den Einbettungsabschnitten geliefert.

**Regelebenen.** Wenden Sie `RULESMD.INI`, `LANGRULE.INI`, Modusregeln, `on_rules` des Mods, Kartenregeln und `on_rules` der Karte in dieser Befehl an. Jeder Rückruf sieht die verarbeiteten Regeln der vorherigen Ebenen. Nach dem Schreiben verarbeitet die Engine die Regeln erneut wie nach dem INI-Text. Zugeordnete Typ-IDs bleiben stabil. Spätere Ebenen können Typen mit neuen IDs anhängen. Eine vom `on_rules` des Mods aufgelöste ID bleibt für das Szenario gültig, auch nach dem Speichern und Laden.

**Konfliktregeln**

- **Tag-Bindungen eingeben.** INI `Vera.Tags` nur vom `rulesmd.ini` des Mods lesen. Ignorieren Sie es in Karten und warnen Sie in der Lobby. Karten werden im Code mit `trigger_bind` (Abschnitt 7) gebunden, sodass sie Mod-Bindungen nicht löschen können.
- **Namen.** Ein Modulname in der INI oder dem Trigger eines Mods (`Action=Wasm:name` oder ein Entscheidungshandlername) wird in das Mod-Modul aufgelöst. Ein Name in einer Karte wird zum Kartenmodul aufgelöst. INI kann die andere Quelle mit `Wasm:mod.name` oder `Wasm:map.name` ansprechen. Aktion 100036 in Kartentriggern schreibt `mod.name` oder `map.name` (Abschnitt 6a). Durch Code erstellte Trigger und direkt ausgeführte `Module`-Aktionen können nur die Versandschlüssel ihres eigenen Moduls verwenden. `lookup(ModuleAction, ...)` akzeptiert kein Präfix. Variablennamen (`vera.vars`) werden auch innerhalb ihrer Quelle aufgelöst, sofern sie nicht explizit vorangestellt werden, um die andere Quelle zu erreichen.
- **Nachrichten und Benachrichtigungen.** `client_send_message` erreicht `on_message` im Simulationsmodul derselben Quelle (Mod zu Mod, Karte zu Karte). `send_notify` erreicht jedes Client-Modul auf einem Zielcomputer als `Notify` Client-Ereignis, das die Quelle des sendenden Moduls (Mod oder Map) trägt.
- **Auslöser.** Die Auslöser beider Quellen werden ausgelöst. Das Mod-Modul wird zuerst ausgeführt.
- **Entscheidungsereignisse.** Der Mod erzeugt ein Ergebnis, die Karte überarbeitet es möglicherweise und die Engine wendet den endgültigen Wert an. Jeder Handler erhält den nativen Wert und das vorhergehende Ergebnis, zunächst den nativen Wert. Ein späterer Handler kann ein früheres Veto rückgängig machen. Der Entscheidungsdatensatz verfügt über ein explizit behandeltes Flag. Eine nicht bearbeitete Anfrage gibt das vorhergehende Ergebnis unverändert weiter (Abschnitt 6f).
- **Aktionen, Eigenschaftsschreibvorgänge und Modifikatoren.** Alle durchlaufen in der Ausführungsreihenfolge denselben Besitzer. Modifikator-Ausschlussgruppen sind nach Quelle getrennt. Ein Kartenmodifikator kann einen Mod-Modifikator nicht ersetzen (Abschnitt 6c).
- **Peer-Aufrufe (spätere Phase).** Eine zukünftige Nebenversion ermöglicht es einem Mod möglicherweise, von der Karte aufrufbare Funktionen verfügbar zu machen.

### 3. Laden und Validieren <a id="3-loading-and-validation"></a>

Beim Laden führt die Engine diese Schritte der Reihe nach aus.

1. Dekodieren Sie eingebettete Module und überprüfen Sie die angegebenen Größen.
2. Analysieren Sie das Modul. Akzeptieren Sie nur Importe von `vera:*`-Schnittstellen, deren Hauptversion unterstützt wird und deren Nebenversionsanforderung die Engine erfüllt (Abschnitt 12). Simulationsmodule können nur `vera:sim`-Funktionen importieren, Clientmodule nur `client_`-präfixierte `vera:client`-Funktionen. Weltweite Importe ablehnen. Überprüfen Sie die Importe anhand von `Api=` im Abschnitt `[VeraWasm]` der Quelle, den die Lobby bereits gelesen hat. Der importierte Modulname enthält die Version ([appendix section 1](0001-wasm-extension-modules-api.md#1-simulation-abi)). Lehnen Sie vor dem Kompilieren Module ab, die strukturelle Grenzen in Bezug auf Modulgröße, Funktionsanzahl, einzelne Funktionskörpergröße, Lokale, Importe, Exporte, Typen, Globale, Tabelleneinträge, Segmente und benutzerdefinierte Abschnittseinträge (Abschnitt 15.4) überschreiten, damit die Kartenkompilierung die Lobby nicht aufhalten kann. Überprüfen Sie jeden benutzerdefinierten `vera.*`-Abschnitt anhand von [appendix layout](0001-wasm-extension-modules-api.md#custom-sections), einschließlich seiner führenden Formatversion, ASCII-Namen und dem Fehlen abgeschnittener oder nachfolgender Bytes.
3. Akzeptieren Sie den Wasm-MVP-Kern plus veränderliche Globals, Vorzeichenerweiterung, nicht überfangende Konvertierungen von Gleitkommazahlen in Ganzzahlen, mehrere Rückgabewerte und aus dem Massenspeicher nur `memory.copy` und `memory.fill`. Alles andere ablehnen, einschließlich SIMD, Referenztypen, Garbage Collection, mehrere Speicher, Threads, 64-Bit-Speicher, Ausnahmen, Tail Calls, passive und deklarative Segmente, `memory.init`, `data.drop`, `table.init`, `table.copy` und `elem.drop`. Segmente haben dann keinen Laufzeitstatus und die Funktionstabelle ist nach der Instanziierung unveränderlich, sodass der einzige Instanzstatus, der sich ändert, der Speicher (einschließlich seiner Größe) und veränderbare Globals ist. Ein Modul, das Speicher definiert, muss ihn als `memory` exportieren. Bevor diese Teilmenge erweitert wird, geben Sie an, wie der hinzugefügte Status gespeichert und gehasht wird. Lehnen Sie Module mit einem `start`-Abschnitt ab, sodass bei der Instanziierung kein Modulcode ausgeführt wird. Schreiben Sie den Bytecode unabhängig von Engine-Schaltern neu, um NaN durch das positive kanonische NaN nach jeder Gleitkomma-Arithmetik oder Präzisionskonvertierung zu ersetzen, die ein solches erzeugen kann. `neg`, `abs`, `copysign`, Laden, Speichern und `reinterpret` sind bitweise. Eine Kanonisierung nur an Grenzen reicht nicht aus: `copysign(1, NaN)` verwandelt das nichtdeterministische Vorzeichen einer NaN in eine gewöhnliche Zahl.
4. Instrumentenbedienung und Stack-Dosierung im selben Durchgang, eine reine Funktion, die allen Plattformen gemeinsam ist. Laden Sie jeden Basisblock vollständig auf, bevor er ausgeführt wird, und massieren Sie Speicheroperationen zusätzlich nach Länge. Begrenzen Sie sowohl die Aufruftiefe als auch die gewichteten Stack-Slots (Parameter, lokale Werte, Operanden) deutlich unter dem tatsächlichen Stack-Limit jeder unterstützten Engine, sodass eine tiefe Rekursion beim gleichen Aufruf auf jeder Maschine stoppt. Das Erreichen des Stack-Limits der Engine zuerst ist ein Match-Fehler. Module werden nie erneut eingegeben (Abschnitt 5), wodurch Engine-Stack-Frames zwischen Modulaufrufen begrenzt werden. Das gleiche Umschreiben exportiert die nicht exportierten veränderlichen Globals des Moduls (z. B. einen vom Compiler generierten Stapelzeiger), und die Engine liest und schreibt sie über diese Exporte, um sie zu speichern, zu laden und zu hashen (Abschnitt 4). Ordnen Sie bei der Instanziierung den maximalen Speicher des Moduls zu, sodass `memory.grow` innerhalb des Grenzwerts immer erfolgreich ist. Ein Host, der es nicht zuordnen kann, scheitert beim Laden an der Übereinstimmung (ein Übereinstimmungsfehler, unten).
5. Überprüfen Sie, ob die erforderlichen Lebenszyklusexporte mit den richtigen Signaturen vorhanden sind und dass alle von INI (`Action=Wasm:name`) referenzierten Modulaktionen oder Handlernamen in der Tabelle `vera.actions` des aufgelösten Moduls vorhanden sind.
6. `vera.vars`-Deklarationen validieren. Namen müssen innerhalb eines Moduls eindeutig sein, Bereich und Sichtbarkeit müssen Tabellenwerte sein und die auf Objekte in der Ansicht beschränkte Sichtbarkeit gilt nur für den Bereich einzelner Objekte. Weisen Sie Variablen-IDs in der Ladereihenfolge zu (mod, dann zuordnen) und lösen Sie dann INI-Triggerereignisse, Filterklauseln und atomare Aktionen auf. Melden Sie ungeklärte Namen in der Lobby.
7. Überprüfen Sie die in den `vera.notify`-Abschnitten beider Simulationsmodule deklarierten Benachrichtigungsnamen auf Hash-Kollisionen (Abschnitt 10). Bei einer Kollision innerhalb eines Moduls wird dieses Modul abgelehnt. Bei einer Kollision zwischen Mod- und Map-Namen wird das Map-Modul abgelehnt. Melden Sie beide Namen. Ein Name, der auf −1 (`0xFFFFFFFF`) gehasht wird, lehnt sein deklarierendes Modul ab. Wenn beide Quellen denselben Namen deklarieren, geben Sie ihnen dieselbe ID. Die Quelle des `Notify` Kundenereignisses unterscheidet sie.

**Initialisierung.** Führen Sie die vom SDK generierte Initialisierungsfunktion einmal vor dem ersten Rückruf aus. Überspringen Sie es, wenn Sie einen Speicherstand laden. Durch die Initialisierung werden möglicherweise bis zur aktuellen Regelebene bekannte Namen, Prüftabelleneinträge und Protokollmeldungen aufgelöst. Andere Anrufe geben `Unsupported` zurück. Initialisierung, `on_rules` und `on_scenario_start` erhalten jeweils ein einmaliges Budget, das größer ist als das Rahmenbudget.

**Ausfälle**

| Wann | Ergebnis |
| --- | --- |
| Vor einem Spiel | Zeigen Sie die Ursache in der Lobby. Ein Match mit diesem Modul kann nicht gestartet werden. |
| In `on_rules` | Verweigern Sie den Start und identifizieren Sie das Modul, dessen Regelschreibvorgänge unvollständig sind. |
| Während eines Spiels, einschließlich `on_scenario_start` (Falle, Budget oder Tiefe überschritten, ungültige Argumente, Aufruf in `on_decide` schreiben) | Deaktivieren Sie das Modul auf jeder Maschine im selben Frame. Sagen Sie den Spielern, welches Modul gestoppt wurde und warum. |
| Hostfehler (nicht genügend Speicher für die maximale Zuweisung, interner Wasm-Engine-Fehler) | Als Übereinstimmungsfehler behandeln. Die Engine kann nicht feststellen, dass alle Maschinen im selben Frame ausfallen. Stoppen Sie das Spiel und zeigen Sie eine Meldung wie bei einer Desynchronisierung an. |
| In einem Client-Modul (Budget pro Render-Frame überschritten, Trap) | Stoppen Sie den Anruf, deaktivieren Sie das Modul auf dem lokalen Computer und teilen Sie es dem Player mit. |

Clients verwenden denselben betriebsbasierten Zähler, der auch im Hauptthread eines Browsers funktioniert.

**Simulationsmodul deaktiviert.** Das Spiel wird fortgesetzt.

- Deaktivieren Sie die von ihm erstellten Trigger. Andere Trigger (Map-Trigger oder über `Vera.Tags` gebundene Trigger) überspringen nur die Modulaktionen. Verwerfen Sie die Aktionen und Befehle des Moduls in der Warteschlange (Abschnitt 6g).
- Überspringen Sie das Glied in der Entscheidungskette, einschließlich des fehlgeschlagenen Anrufs. Übergeben Sie das vorhergehende Ergebnis an den nächsten Link und verwenden Sie dabei den nativen Wert für den ersten Link.
- Projektile wechseln auf ihren modulgesteuerten Flugbahnen in eine gerade Linie auf ihre Ziele zu.
- Behalten Sie abgeschlossene Effekte bei, einschließlich Modifikatoren (die normal ablaufen), geschriebene Variablen und Eigenschaften, Regeln, von ihnen erstellte (deaktivierte) Trigger und durch den fehlgeschlagenen Aufruf bereits abgeschlossene Arbeit.
- Der Speicher bleibt an dem Punkt eingefroren, an dem er gestoppt wurde, in Snapshots und im Status-Hash, sodass er beim Speichern und erneuten Verbinden reproduziert wird.

**Fehlermodell.** Normale Spielfehler geben einen Status zurück und lassen das Modul laufen.

| Status | Ursache |
| --- | --- |
| `Gone` | Die Referenz ist 0 oder ihr Objekt existiert nicht mehr. |
| `NotFound` | Es gibt keine Übereinstimmung zwischen einem Namen oder einer ID, einschließlich eines Wegpunkts, der nicht auf der Karte vorhanden ist. |
| `Refused` | Engine-Regeln lehnen eine Aktion ab oder schreiben, z.B. Bauen auf einer besetzten Zelle oder Schreiben einer Eigenschaft, die derzeit nicht beschreibbar ist. Das Ziel einer atomaren Aktion kann auch nicht anwendbar sein, wenn ihr Auslöser ausgeführt wird (Abschnitt 6b). |
| `Unsupported` | Die Funktion ist in diesem Match deaktiviert (z. B. eine Ares-Aktion ohne Ares), die Engine erkennt den Tabelleneintrag nicht oder der Host-Aufruf ist in diesem Kontext nicht verfügbar. |

- Anrufe liefern ihre Ergebnisse sofort zurück. Schreibvorgänge geben einen Status zurück. Fehlbare Lesevorgänge geben einen Status zurück und schreiben den Wert über einen Zeiger im selben Aufruf in den Modulspeicher. Das Lesen des Geldes gibt (0, Ok) für einen Nullsaldo oder (0, Verweigert) für ein nicht autorisiertes Lesen zurück. Das Lesen eines verschwundenen Objekts ergibt einen leeren Wert und Gone, und das Modul fährt fort. Für Batch-Lesevorgänge ist immer noch ein Anruf erforderlich. Unterschriften finden Sie im Anhang.
- Eine von einem Trigger ausgeführte atomare Aktion verfügt über keinen Modulcode, um ihren Status zu empfangen. Melden Sie `Refused`, `Gone` oder `NotFound` im Spiel an, überspringen Sie die Aktion und tun Sie nichts anderes.
- Deaktivieren Sie ein fehlerhaftes Modul für ungültige Argumente (einschließlich ungültiger Aktionsargumente oder Filterklauseln, die von `trigger_create`, Abschnitt 6b erkannt wurden), einen Schreibvorgang in `on_decide` (Abschnitt 6f), einen Trap oder eine Überschreitung des Operations- oder Aufruftiefenlimits.

### 4. Determinismus <a id="4-determinism"></a>

Jede Maschine führt identische Modulbytes aus. Ergebnisse hängen daher nur davon ab, wie die Engine sie ausführt.

- Erzwingen Sie die Zulassungsliste für Wasm-Funktionen. Eine Bytecode-Umschreibung (Abschnitt 3) bestimmt NaNs, Operationsanzahl und Stapelgrenzen, unabhängig vom Motorkraftstoff, den NaN-Schaltern oder der Stapelgröße.
- Backend und Thread sind keine Simulationssemantik. Das gleiche Modul, der gleiche Zustand und die gleiche Eingabe ergeben den gleichen Speicher, die gleichen Globalwerte, die gleiche Operationsanzahl, den gleichen Haltepunkt und die gleiche Host-Aufrufsequenz auf nativen Engines, Browsern, dem Hauptthread und dem Simulations-Worker.
- Stellen Sie keine Uhr, Host-Entropie oder WASI bereit. `random(lo, hi)` bezieht sich auf einen dem Modul gewidmeten Stream, der aus dem Szenario-Seed und dem Modul-Slot (Mod oder Map) abgeleitet ist. Modulzüge verschieben niemals den nativen Stream. Ein Modul, das keine Ziehungen durchführt, lässt die nativen Zufallsergebnisse unverändert. Aktionen, die nativen Code ausführen, greifen auf den nativen Stream zu, wie dieser Code es normalerweise tun würde. Jeder Tabelleneintrag gibt an, ob er aus diesem Stream (`native`) bezieht. Der native Code bestimmt, wie viele Ziehungen durchgeführt werden.
- In `on_decide` schöpft `random` aus einem Substream, der abgeleitet ist von (Szenario-Seed, Modul-Slot, Frame, Ereignisart, Subjekterstellungsserie). Ein abwesendes Subjekt verwendet die Seriennummer 0 und fügt dem Schlüssel das Haus des Ereignisses und `id` hinzu, sodass Produktionsberechtigungen für verschiedene Häuser und Typen separate Unterströme haben. Weitere Anfragen mit demselben Schlüssel im selben Frame setzen diesen Substream fort. Jeder `on_decide`-Aufruf trägt einen Datensatz (Abschnitt 6f), sodass der Host immer weiß, zu welcher Anfrage eine Auslosung gehört. Die Anzahl der Entscheidungsaufrufe ändert nie die Position des Hauptstroms des Moduls.
- **Seed-Ableitung.** Der Modul-Hauptstream, die Entscheidungs-Substreams und die nativen Streams verwenden unterschiedliche Domänen-Tags. Mischen Sie den Tag und jede Komponente einzeln und vollständig, bevor Sie sie auf die Seed-Breite des Streams kürzen. Beim Abschneiden darf das Tag nicht verloren gehen und Streams dürfen nicht durch XOR ihrer Komponenten übereinstimmen.
- Vergleichen Sie Namen (Typ-IDs, Abschnittsnamen, Variablennamen) ohne Berücksichtigung der Groß- und Kleinschreibung, indem Sie ASCII `A` bis `Z` falten, passend zur Gamemd-INI-Verarbeitung. Zeichenfolgen überschreiten in UTF-8 die Grenze.
- Die Last-Zeit-Instrumentierung misst den Betrieb unabhängig vom vom Motor bereitgestellten Kraftstoff. Native und Browser-Engines zählen die gleiche Arbeit und stoppen an der gleichen Stelle. Hostfunktionen berechnen das gleiche Budget für geleistete Arbeit (pro gelesener Eigenschaft, gescanntem oder zurückgegebenem Objekt, überprüfter Zelle). Die Schnittstellendefinition gibt die Kosten jeder Funktion an. Anrufe mit unterschiedlichen Datenmengen werden segmentweise vor der Arbeit berechnet, niemals danach. Die Kosten sind proportional zur tatsächlichen Arbeit der Engine, einschließlich der Klauselbewertung und der durch Paginierung übersprungenen Elemente. Bei einer Suche werden nicht mehr Artikel untersucht, als das verbleibende Budget des Anrufers ausmacht. Wenn dadurch der Scan beendet wird, bevor das Limit pro Anruf (Abschnitt 15.4) erreicht ist, hat der Anruf sein Budget überschritten.
- Messeinheiten, Hostfunktionskosten, Standardbudgets und Limits werden pro API-Hauptversion festgelegt. Ein Modul innerhalb dieser Grenzen funktioniert in späteren Versionen weiterhin.
- Positionen, Geschwindigkeiten und andere Spielwerte überschreiten die Grenze als ganze Zahlen (Leptonen oder rohe Festkommawerte) in `i64`. Brüche und Multiplikatoren verwenden den Rohsimulationsfestpunkt `I16F16` (`SimFixed`). Module können intern Gleitkomma verwenden.
- Modulspeicher und seine Größe, veränderbare globale Werte, Modul-Zufallsströme, ob `on_scenario_start` ausgeführt wurde und ob das Modul deaktiviert ist, sind Simulationsstatus. Machen Sie einen Snapshot und hashen Sie sie (Abschnitt 15). Zufällige Streams, der deaktivierte Status und die gesamte Nutzlast der in der Warteschlange befindlichen Datensätze werden ebenfalls in die Multiplayer-Synchronisierungsprüfung einbezogen. Die Funktionstabelle und Segmente sind unveränderlich (Abschnitt 3), werden aus den Modulbytes neu erstellt und nicht gespeichert. Beim Laden Instanziieren und dann Speicher und Globals aus dem Snapshot überschreiben. Engine-eigene Variablen, Modifikatoren und Bindungen werden ebenfalls gespeichert und gehasht. Speichern Sie nur an einer Frame-Grenze, vor einem Modulaufruf oder einer Entscheidung in diesem Frame, wenn Instrumentierungszähler, Frame-Nutzung, Entscheidungs-Substreams und Kettenzähler ihre Anfangswerte behalten und nicht gespeichert werden müssen. Bei einer zukünftigen Speicherung in der Mitte des Frames müssen diese ebenfalls gespeichert und gehasht werden.
- Rufen Sie niemals Simulationsmodule aus paralleler oder spekulativer Arbeit auf. Ordnen Sie gelieferte Datensätze objektübergreifend nach Erstellungsserie, unabhängig von der Befehl der Engine-Schleife. Geben Sie Entscheidungsanfragen nur dann aus, wenn die Engine Ergebnisse festschreibt, und zwar in deterministischer Engine-Befehl (Abschnitt 5).

### 5. Ausführungsmodell <a id="5-execution-model"></a>

Simulationsmodule exportieren [lifecycle functions](0001-wasm-extension-modules-api.md#12-exports) nach Bedarf. Das SDK ruft Modulaktionen über den Dispatch-Schlüssel des Datensatzes auf. Regelmäßige Rückrufe werden in der Befehl der Registrierung ausgeführt, wenn `frame % N == 0`.

Simulationsmodule werden nur während der Simulation ausgeführt. Benutzeroberfläche, Rendering und Audio lesen festgeschriebene Ergebnisse.

**Modulphase.** Einmal pro Simulationsrahmen, am Ende des Trigger-Schritts: nach der Kartentrigger-Abfrage und vor Shroud-, Teams-, Objekt-Turns-, Fabrik- und Haus-Updates. Es liest alle abgeschlossenen Ergebnisse des vorherigen Frames und die Kartentrigger-Ergebnisse dieses Frames. Seine Schreibvorgänge sind für spätere Schritte und die Synchronisierungsprüfung im selben Frame sichtbar. In der Befehl werden Modifikatorablauf, Batch-Entscheidungen pro Frame, zeitgesteuerte Zustandsumkehrungen, verzögerte Kettenauslöser (unten), Umfragen und Timer ausgeführt. Anschließend besucht es die Module in der Ladereihenfolge, zuerst Mod, dann Map, und ruft `on_message`, die `on_events`-Batches und `on_frame` auf. `on_scenario_start` wird in der ersten Modulphase ausgeführt und sieht daher keine Ereignisse, die durch die Kartentriggerabfrage dieses Frames ausgelöst werden.

Datensätze, die vor den ersten Modulausführungen in die Warteschlange gestellt wurden, werden in diesem Frame übermittelt, einschließlich der Datensätze, die durch die früheren Schritte dieser Phase erstellt wurden. Datensätze, die während der Ausführung eines Moduls erstellt werden, unabhängig davon, zu welchem ​​Modul sie gehören, werden im nächsten Frame übermittelt, ebenso wie Ereignisse, die bei Objektumdrehungen, Fabriken und Hausaktualisierungen ausgelöst werden.

**Zustellung.** Ein gewöhnliches Ereignis (keine Entscheidung) erreicht ein Modul durch einen Auslöser. Jede Modulaktion schreibt einen Datensatz fester Größe mit der Nutzlast des Ereignisses, das den Auslöser ausgelöst hat, in die Warteschlange ihres Moduls. Überprüfen Sie die Filterklauseln, bevor Sie sie in die Warteschlange stellen. Ein fehlgeschlagener Filter schreibt nichts. Liefern Sie in der Warteschlange befindliche Datensätze der Reihe nach, nur in der Modulphase, durch einen oder mehrere `on_events`-Aufrufe. Es gibt kein separates Event-Abonnement.

- Löschen Sie in der Warteschlange befindliche Modulaktionen, wenn das Spiel beendet ist oder ihr Auslöser deaktiviert oder gelöscht wurde, bevor die Lieferung dieses Moduls im Frame beginnt. In diesem Moment werden die Aufzeichnungen festgelegt, um diesen Rahmen zu liefern. Das Deaktivieren oder Löschen eines Triggers während der Übermittlung betrifft nur Datensätze, die für spätere Frames gespeichert sind. Das Ergebnis hängt also nicht davon ab, welche Datensätze einen Stapel gemeinsam nutzen.
- Ein Objekt, das vor der Lieferung gestorben ist, wird als „verschwunden“ angezeigt. Sein Handle kann niemals ein anderes Objekt identifizieren. Ereignisse, deren Subjekt vor der Zustellung verschwinden kann (Tod, tödlicher Schaden, Beschädigung, Quetschung, Detonation), tragen den Ort zum Zeitpunkt des Ereignisses, sodass das Modul ein verschwundenes Subjekt nicht lesen muss, um es wiederherzustellen.
- Wenn das Subjekt eines gebundenen Auslösers bereits verschwunden ist, wenn das Ereignis ausgelöst wird (z. B. ein waffengebundenes `Detonated`, nachdem sein Abfeuerer gestorben ist), behalten Sie das Subjekt-Handle im Datensatz. Es liest sich als verschwunden. Das Auslöserhaus ist das letzte Haus des Subjekts (das Abschusshaus für Projektilereignisse), und die Instanz gehört zu diesem verschwundenen Subjekt.

**Befehl.** Sortieren Sie Datensätze objektübergreifend in einem Batch und lösen Sie das Auslösen nach einem Batch-Commit nach der Betrefferstellungsserie aus. Eine Neuordnung oder Parallelisierung von Engine-Schleifen hat keinen Einfluss auf diese Befehl. Entscheidungsanfragen sind synchron und kommen in deterministischer Commit-Befehl an. Diese Befehl gilt für jede Maschine, kann sich jedoch je nach Motorversion ändern (Abschnitt 6f). Innerhalb eines Objekts werden Prozessaufrufe in der Befehl ausgeführt, in der sie von der Engine ausgelöst werden. Diese Befehl kann auch je nach Engine-Version variieren. Datensätze mit Subjekt 0 (Haus- und Logiktrigger sowie Zelltrigger, deren Ereignis kein Subjekt hat) stehen in der Auslösereihenfolge der Triggerlaufzeit an erster Stelle.

**Festschreibungspunkte, Stapel und parallele Arbeit.** Rufen Sie niemals ein Modul aus parallelem oder spekulativem Code auf. Parallele oder vorberechnete Arbeiten (spekulative Zielauswahl, Wegfindungsgruppen, Verfolgungsbewertung) erzeugen Kandidaten, die der Zug des Objekts anwenden oder verwerfen kann. Eine solche Arbeit löst keine Ereignisse aus und stellt keine Entscheidungsanfragen.

- Lösen Sie Ereignisse bei Ergebnis-Commits aus. Schaden, Schuss und Projektilfortschritt werden in jedem Zug jedes Objekts individuell verursacht. Erhöhen Sie ihre Ereignisse nach jedem Commit.
- Wenn die Engine einen Batch zusammen festschreibt, z. B. Produktionsgenehmigungen für alle Häuser in einem Frame, behandeln Sie den Batch als eine Berechnung. Löst seine VERA-Ereignisauslöser unmittelbar nach dem Commit im selben Frame aus, bevor die nächste Phase beginnt. Entscheiden Sie über seine Entscheidungsereignisse vor dem Commit, jeweils eine Anfrage und einen Link in einer definierten Befehl (Abschnitt 6f).
- Ablauf des Prozessmodifikators seriell nach Ablaufrahmen, außerhalb der parallelen Arbeit (Abschnitt 15).

**Kein Wiedereintritt.** Während ein Modulaufruf auf dem Stapel verbleibt, ruft die Engine dieses Modul nie wieder auf. Durch den Aufruf erreichte Berechnungen überspringen sein Glied in einer Entscheidungskette und verwenden den vorherigen oder nativen Wert. Schaden durch die eigenen Aktionen eines Moduls umgeht daher seine eigenen `TakeDamage`- und `DamageIncoming`-Handler (sein Schild absorbiert keinen Schaden, den es selbst verursacht). Ereignisse aus seinen Aktionen lösen wie gewohnt Auslöser aus und stellen Modulaktionen in die Warteschlange. Andere Module können ausgeführt werden. Beispielsweise kann eine Aktion, die direkt vom Mod-Modul ausgeführt wird, einen Entscheidungshandler des Kartenmoduls erreichen.

**Aktionszeitpunkt**

- Standard- und atomare Aktionen (Abschnitt 6b) werden ausgeführt, wenn der Auslöser ausgelöst wird, genau wie Standardaktionen im Originalspiel, auch wenn der Auslöser eine Modulaktion enthält. Nur Modulaktionen in die Warteschlange stellen. Führen Sie für [Material A, Modul B, atomares C] zuerst A und C und später in diesem Frame B aus. Für eine strikte Befehl implementieren Sie alle Aktionen im Modulcode und verwenden Sie `action` für jede Standardaktion.
- Der Modulcode führt `action`, Eigenschaftsschreibvorgänge, `modify` und `var_set` sofort aus.
- `order` nur Warteschlangen. Der Befehl wird im Befehlsschritt des nächsten Frames ausgeführt (Abschnitt 6g).
- Ein Trigger, der während der Ausführung des Modulcodes ausgelöst wird, führt seine Standard- und Atomaktionen sofort aus. Stellen Sie seine Modulaktionen, einschließlich der Aktionen eines anderen Moduls, für die Modulphase des nächsten Frames in die Warteschlange, um Modulschleifen im selben Frame zu verhindern.

**Sichere Punkte.** Erhöhen Sie jedes neue VERA-Lieferereignis nach einer Berechnung (`TakeDamage` nach der Schadensfestschreibung), vor einer Berechnung (`HouseTransfer` vor der Übertragung) oder unmittelbar nach der Festschreibung einer Charge. Führen Sie zu diesem Zeitpunkt sofort Stock- und Atom-Trigger-Aktionen aus. Überprüfen Sie die Berechnung erneut, nachdem vor einer Berechnung ein Ereignis ausgelöst wurde.

- Brechen Sie nach `HouseTransfer` die Übertragung ab und erhöhen Sie `HouseTransferred` nicht, wenn das Objekt bereits durch eine Aktion entfernt oder sein Haus geändert wurde.
- Erhöhen Sie `FatalDamage` nach der Begehung eines tödlichen Schadens und vor der Todesverarbeitung. Fahren Sie mit dem Tod nur fort, wenn das Objekt noch existiert und der Schaden weiterhin tödlich ist. Möglicherweise wurde es durch eine Aktion behoben oder ein `Unkillable`-Modifikator hinzugefügt.

Lieferereignisse melden, was bereits passiert ist. Eine Modulaktion kann ein natives Ergebnis wie den Tod nicht aufheben. Um einzugreifen, verwenden Sie ein Entscheidungsereignis (Abschnitt 6f), einen Modifikator (`Unkillable`) oder eine Aktien- oder Atomaktion für ein vor der Berechnung ausgelöstes Ereignis (`FatalDamage`, `HouseTransfer`).

**Ketten.** Sofortige Aktionen können innerhalb eines Frames verkettet werden. Schaden erhöht `TakeDamage`, dessen Auslöser durch eine atomare Aktion Schaden verursachen und `TakeDamage` erneut erhöhen kann.

- Wenn eine Kette einen Modulauslöser, ein neues VERA-Ereignis oder eine atomare Aktion umfasst, begrenzen Sie ihre Tiefe, gezählt über den gesamten Aufrufstapel über Module hinweg, und die Anzahl solcher Auslösungen pro Frame, separat gezählt pro Quelle (Mod, Karte). Ein Auslöser, der zwei weitere abfeuert, könnte andernfalls Schüsse mit einer Tiefe von 2^ erzeugen. Die erste Auslösung durch ein Engine-Ereignis oder durch einen Aktionsmodulcode wird direkt ausgeführt, und eine Auslösung, die vom vorherigen Frame verzögert wird, startet Ketten und zählt nicht. Abschnitt 15.4 gibt die Vorschaugrenzen an. Eine Quelle, die ihre Zahl erschöpft, hat keinen Einfluss auf die andere.
- Verschieben Sie einen Auslöser, der einen der beiden Grenzwerte überschreiten würde. Für jede Quelle gibt es eine Obergrenze für ausstehende verzögerte Auslösungen: Überschreiten Sie diese, deaktivieren Sie das Modul und melden Sie es, oder, wenn die Quelle über kein laufendes Modul verfügt, löschen Sie den Überschuss und melden Sie es einmal. Lösen Sie einen verzögerten Trigger mit seiner vollständigen ursprünglichen Nutzlast, einschließlich des eigenen Hauses des Ereignisses, zu Beginn der Modulphase des nächsten Frames aus, bevor Aktionen in der Warteschlange ausgeführt werden. Führen Sie dann Standard- und Atomaktionen aus und fügen Sie Modulaktionen in den Stapel dieses Frames ein. Löschen Sie es, wenn es in der Zwischenzeit deaktiviert oder gelöscht wurde. Überprüfen Sie die Filter erneut und nehmen Sie das aktuelle Haus des Subjekts. Aktionen für ein verschwundenes Subjekt geben `Gone` zurück. Speichern und hashen Sie ausstehende verzögerte Auslöser.
- Ketten, die ausschließlich aus Aktienereignissen und Aktienaktionen bestehen, laufen wie im Originalspiel ab, ohne Verzögerung (Ziel 5).

**Hochfrequente Ereignisse erfordern Bindungen.** Schaden, Schuss, Treffer, Projektildetonation, Zertrümmerung und Befehlsausführung sowie objekt- oder typgebundene Entscheidungsereignisse feuern nur für die entsprechenden Bindungen (Abschnitt 6a). Es gibt kein Abonnement für alle Objekte. Dies ist eine harte Motorgrenze (Abschnitt 15).

**Speichert.** Modulspeicher aus dem Snapshot wiederherstellen. Weder die Initialisierung noch `on_scenario_start` wird erneut ausgeführt. Es gibt kein `on_load`. Referenzen im Modulspeicher identifizieren immer noch dieselben Objekte, da Handles Erstellungsserien sind, die unabhängig von Speicherpositionen sind.

**Budgets.** Jedes Modul erhält ein Betriebsbudget B pro Frame, unabhängig von der Datensatzanzahl des Frames und festgelegt für die langsamste unterstützte Plattform (Abschnitt 15). Bei größeren Gefechten kommen bei gleichem Budget mehr Datensätze an. Verschieben Sie überschüssige Arbeit auf spätere Frames. B ist sowohl der Schwellenwert zum Starten eines Anrufs als auch das Limit eines Anrufs.

- Host-Anrufe für geleistete Arbeit in Rechnung stellen (Abschnitt 4). Abgeleitete Eigenschaften, die durch Filterklauseln und den `ProductionAllowed` Batch pro Frame ausgewertet werden, beziehen sich ebenfalls auf B. Andere Entscheidungen haben ihre eigenen Budgets (unten).
- In der Modulphase startet immer der erste Aufruf von `on_message` oder `on_events` des Rahmens (eine feste maximale Anzahl von Datensätzen innerhalb der Lieferbereichskapazität), sodass `ProductionAllowed` die Auslastung von B die Lieferung nicht aufhalten kann. Starten Sie einen weiteren nur, solange die Auslastung dieses Frames unter B liegt. Andernfalls bleiben sie in der Warteschlange und gehen gemäß den unten aufgeführten Rückstandsregeln als erster zum nächsten Frame über. Rufen Sie `on_frame` bei jedem Frame wie gewohnt auf, auch wenn B aufgebraucht ist. Jeder Aufruf kann bis zu B allein verwenden, **niemals reduziert durch frühere Nutzung im Frame**, sodass der schlechteste Frame unter 3B plus dem Limit eines Entscheidungsaufrufs plus den Entscheidungsbudgets bleibt.
- Entscheidungsaufrufe verfügen über ein eigenes Budget pro Frame, das durch die Modulphasenarbeit nicht verbraucht wird. Ein Rückstand würde andernfalls jedes Kampfveto, beispielsweise einen Schild, für den gesamten Frame deaktivieren. Rufen Sie nur an, solange die Nutzung darunter liegt, mit einem festen Limit pro Anruf. Sobald es aufgebraucht ist, überspringen Sie die Verbindung des Moduls in Entscheidungsketten für den Rest des Rahmens, leiten Sie den vorherigen Wert weiter und melden Sie die übersprungene Zahl in der Kostenüberlagerung. Es gibt zwei Ausnahmen. Eine `ProductionAllowed` Anfrage, die wegen Budgetmangels nicht gestellt wurde, behält ihr letztes zwischengespeichertes Ergebnis, sodass ein Veto nicht mit dem Budget erlischt. `Defeat` hat ein separates Budget. Sobald das aufgebraucht ist, besiegen Sie in diesem Frame kein Haus und fragen Sie im nächsten Frame erneut.
- Verschieben Sie einen Anruf niemals mittendrin. Stoppen Sie einen Anruf und deaktivieren Sie das Modul (Abschnitt 3) nur dann, wenn dieser Anruf allein ein ganzes B verwendet (für Entscheidungen das Limit pro Anruf). Eine frühere Verwendung im Rahmen führt nie dazu, dass ein normaler Anruf zu einem Fehler wird.
- Pro Modul und Frame gelieferte Cap-Datensätze. Halten Sie die durch die Obergrenze oder das Budget zurückgehaltenen Datensätze in Ordnung, speichern und hashen Sie sie und liefern Sie sie zuerst im nächsten Frame aus. Ein kurzer Burst verzögert ein Modul. Wenn der Rückstand eine festgelegte Anzahl von Frames an Datensätzen überschreitet, deaktivieren Sie das Modul und teilen Sie dem Player mit, dass es nicht mithalten kann.
- Abschnitt 15.4 gibt die Werte an.
- Ein Frame ohne `on_frame`, ausstehende Datensätze, Nachrichten oder Entscheidungsanfragen führt zu keinem In-Match-Modulrückruf.

### 5a. Sprachen und SDKs <a id="5a-languages-and-sdks"></a>

Der Modulvertrag ist die Wasm-Schnittstelle der Funktionen und Tabellen im Anhang. Jeder Compiler, der ein Modul erstellt, das die Lastvalidierung besteht, kann darauf abzielen. Die Engine behandelt jedes Modul gleich.

- **Offizielle SDKs: TypeScript und Rust.** Generieren Sie beide aus derselben Schnittstellendefinition und maschinenlesbaren Tabellen (Abschnitt 12) mit identischen Funktionen und sprachgerechten Namen. Versionieren Sie sie zusammen mit der API. Jedes enthält Vorlagen, einen Build-Befehl, einen Überwachungsmodus und Beispiele.
- Das SDK generiert benannte Felder pro Ereignisart und liest Lieferdatensätze vor Ort. Trigger verwenden `.immediate()` für sofortige Aktionen, `.enqueue()` für Rückrufe in der Warteschlange und `.decideSync()` für synchrone Entscheidungen (`decide_sync` in Rust). Sehen Sie sich [SDK mapping](0001-wasm-extension-modules-api.md#3-sdk-mappings) für die Host-Aufrufe an, die von jedem Wrapper durchgeführt werden.

- **TypeScript SDK.** Kompilieren Sie TypeScript im Voraus zu Wasm und halten Sie das Modul klein genug, um es in eine Karte einzubetten. Der vorläufige Compiler ist AssemblyScript, der mit dem SDK an eine exakte Version angeheftet ist, bis ein minimales Kompilierungsexperiment durchgeführt wird (offene Frage 2). Es ist kein vollständiges TypeScript: `tsc` dient Editoren und Typprüfung, AssemblyScript definiert numerische Semantik und synchrone Entscheidungshandler dürfen keine Zuweisungen vornehmen. Die API verwendet die Schnittmenge von TypeScript und AssemblyScript.
  - Kein `any`, andere Gewerkschaften als `T | null`, Rückrufe, die externe Variablen erfassen, oder `try`/`catch`.
  - Übergeben Sie gruppierte Argumente als konstruierte Klassen oder Builder, ohne strukturelle Objekttypen oder Objektliterale.
  - Referenzen sind einfache `i64`-Werte ohne Methoden oder Objektzuordnung pro Referenz. In AssemblyScript würde ein Accessor wie `t.health` ein Objekt pro Referenz erfordern. Namespace-Funktionen nehmen zuerst die Referenz, z.B. `Techno.health(t)` oder `Techno.setMission(t, Mission.Hunt)`.
  - Jede Referenz ist kleiner als 2^53, sodass ein auf einer JavaScript-Engine basierendes SDK sie als Zahl speichern kann.
  - Das SDK stellt Typaliase für `i64`, `i32`, `f32` und Referenzen (`Techno`, `House`, `Node` usw. bereit. Sein `tsconfig` schließt `lib.dom` aus und vermeidet so eine Kollision mit DOM `Node`.
  - Der Code der obersten Ebene wird zur Initialisierungsfunktion (Abschnitt 3).

Dieselbe Quelle kann mit `tsc` typgeprüft und mit AssemblyScript kompiliert werden. Die Beispiele in diesem RFC gelten in beiden Fällen.
- **Rust SDK.** Gedacht für Autoren, die volle Kontrolle und höhere Leistung suchen. Auch die Kompatibilitätstests der Engine nutzen es. Referenzen sind neue Typen und können Methoden wie `techno.health()` haben.
- **Build-Ausgabe.** Die Build-Befehle beider SDKs erzeugen Module, die die Lastprüfungen bestehen. Wenn das TypeScript SDK mit AssemblyScript kompiliert wird, exportiert es Code der obersten Ebene als Initialisierungsfunktion, anstatt einen `start`-Abschnitt auszugeben, gibt keinen standardmäßigen `env.abort`-, `env.trace`- oder `env.seed`-Import aus und schreibt die benutzerdefinierten `vera.*`-Abschnitte nach dem Kompilieren. Wenn ein Rust-Modul die Standardbibliothek verwendet, führt das Rust SDK nach dem Build wasm-opt aus, um die von der vorkompilierten Standardbibliothek eingebrachte Referenztyp-Codierung in eine Codierung auf der Zulassungsliste umzuschreiben. `no_std` Module überspringen diesen Schritt.
- **Andere Mod-Sprachen.** C, C++, Python, .NET (einschließlich C#), Go, Ruby, Elixir, Perl und Zig können alle auf dasselbe ABI abzielen. Jede Toolchain muss ein Wasm-Kernmodul ausgeben, das den Einschränkungen in Abschnitt 3 entspricht, wobei Importe und Exporte mit den Anhangsignaturen übereinstimmen. Community-SDKs können Wrapper aus den Tabellen in Abschnitt 12 generieren. Toolchains, die einen Interpreter oder eine Laufzeit erfordern, müssen diesen in das Modul einbinden und die unten aufgeführten Import- und Größenbeschränkungen erfüllen.
- **Importe.** Module dürfen nur `vera:*`-Schnittstellen importieren. Der Motor bietet kein WASI und das Projekt liefert keine WASI-Unterlegscheiben. Eine Sprache, deren Laufzeit WASI-Uhren, Zufälligkeiten oder Dateien erfordert, ist nur verwendbar, wenn ihre eigene Toolchain diese Importe entfernt.
- **Größe und Funktionen.** Ein Compiler, der auf Wasm GC oder eine andere abgelehnte Funktion (Abschnitt 3) abzielt, erzeugt ein Modul, dessen Validierung fehlschlägt. Dies gilt für einige Kotlin-, Dart- und Java-Toolchains. Eine Toolchain, die eine große Laufzeit oder einen Garbage Collector in jedes Modul bündelt, kann die Grenzen für die Karteneinbettung überschreiten. Autoren wählen die Toolchain.

**Host-Tools.** Eigenständige Tools können Wasmtime mit den folgenden Bindungen einbetten. [Wasmtime embedding documentation](https://docs.wasmtime.dev/lang.html)

| Hostsprache | Wasmtime-Einstiegspunkt |
| --- | --- |
| Rost | `wasmtime` Kiste |
| C | `wasm.h`, `wasi.h`, `wasmtime.h` Header, erstellbar mit CMake |
| C++ | `wasmtime.hh` Kopfzeile |
| Python | `wasmtime` PyPI-Paket |
| .NET | `Wasmtime` NuGet-Paket |
| Geh | `wasmtime-go` |
| Rubin | `wasmtime` gem |
| Elixier | `wasmex` Hex-Paket |
| Perl | `Wasm::Wasmtime` in the `Wasm` CPAN distribution |

### 6. Fünf Konzepte <a id="6-five-concepts"></a>

| Konzept | Funktionen | Anhangtabelle |
| --- | --- | --- |
| Objekte und Eigenschaften | `get`, `get_many`, `set`, `modify`, `unmodify`, `find`, `rules_get`, `rules_set` | [Properties](0001-wasm-extension-modules-api.md#7-properties) |
| Variablen | `var_get`, `var_set`; declarations in `vera.vars` | [Custom sections](0001-wasm-extension-modules-api.md#custom-sections) |
| Ereignisse, einschließlich entscheidbarer Ereignisse | `trigger_create`, `trigger_remove`, `trigger_bind`, `trigger_unbind`; exports `on_events` and `on_decide` | [Event kinds](0001-wasm-extension-modules-api.md#4-event-kinds) |
| Aktionen | `action`, `send_notify`, `order` | [Action kinds](0001-wasm-extension-modules-api.md#5-action-kinds) |
| UI-Knoten (Client) | `client_node_create`, `client_node_remove`, `client_node_find`, `client_set`, `client_set_bytes` | [Client nodes](0001-wasm-extension-modules-api.md#710-client-nodes) |

Die Infrastrukturfunktionen sind `frame`, `random`, `log`, `has_kind`, `lookup` und `name_of`.

- Die Funktionen bilden eine eingefrorene Schnittstelle mit fester Größe. Ereignisarten, Aktionsarten, Eigenschaften, Namensarten, Knotenarten und andere Aufzählungen sind Tabellen. Nebenversionen können Einträge anhängen, bestehende Einträge jedoch niemals ändern oder löschen. Module verwenden `has_kind(table, id)`, um die Verfügbarkeit zu prüfen und auf ältere Engines zurückzugreifen.
- Jede Aktien- oder Atomaktion ruft die vorhandene Implementierung dieser Operation durch die Engine auf. Jeder Immobilienauftrag erfolgt über den jeweiligen Eigentümer.
- Entscheidbare Ereignisse verwenden Spielkonzepte als Namen (`TakeDamage`, `TargetChanged`), sodass ihre Namen die Umgestaltung nativer Funktionen überleben.
- Nutzen Sie Daten für sehr häufige Entscheidungen. Passen Sie die Zielpriorität mit einem Modifikator an `TargetPriorityMultiplier` an und kombinieren Sie ihn mit `TargetChanged`. Eine Reservierungsentscheidung pro Vorkommen erfordert weniger häufige Entscheidungen.

Jede Aktion fordert einen bestehenden Besitzer auf, eine Spieloperation durchzuführen. Module stellen Aktionen für komplexeres Verhalten zusammen.

**Positionen.** Aktionen akzeptieren Zielzellen, Spawnpunkte und Ziele. Objektpositionseigenschaften sind schreibgeschützt. Teleports, Bewegungsaktionen und Bewegungsmissionen ändern die Position. Stufe 4 in Abschnitt 9 ermöglicht die Festlegung einer Projektilposition, vorbehaltlich der Motorklemmen und normaler Kollisionsprüfungen.

### 6a. Auslöser, Ereignisse, Filterklauseln und Aktionen <a id="6a-triggers-events-filter-clauses-and-actions"></a>

Ein Trigger hat mindestens ein Ereignis. Damit es ausgelöst wird, müssen alle Ereignisse eingehalten werden. Für jedes Ereignis können Filter vorhanden sein. Wiedergabesmodi folgen dem Originalspiel. Ein Trigger benötigt eine Aktion oder einen Entscheidungshandler. Ein Trigger mit nur einem Entscheidungshandler darf keine Aktionen haben und muss genau ein entscheidbares Ereignis haben (Abschnitt 6f).

**Abonnements.** Module empfangen Ereignisse ausschließlich über Auslöser aus drei Quellen:

- Der Code verwendet `trigger_create`, um Ereignisse, Filter und Aktionen anzugeben, und `trigger_bind`, um den Auslöser an ein Objekt, einen Typ, eine Waffe, einen Sprengkopf- oder Projektiltyp oder eine Zelle zu binden.
- Mod INI verwendet `Vera.Tags`, um Trigger in einem Tag an einen Typ zu binden (Abschnitt 2).
- Kartentrigger verwenden die Aktionsart 100036 (`Module`) in `[Actions]`, mit Parametertyp 4 und dem Modulaktionsnamen als Parameter 2, z. B. `100036,4,giPanic,0,0,0,0,A`. Der Name wird in das Kartenmodul aufgelöst. `mod.name` und `map.name` wählen die Quelle aus. Mit seinem Präfix sind es maximal 31 Bytes ASCII ohne Kommas, Semikolons oder Leerzeichen. `Wasm:name` gilt nur für benannte Abschnitte, da das Artfeld in `[Actions]` numerisch sein muss.

Auslöser können jederzeit erstellt, entfernt, gebunden oder entbunden werden. Die Eigenschaft `Enabled` aktiviert oder deaktiviert sie.

**Bindungen.** Objektereignisse werden nur für gebundene Objekte ausgelöst:

- Das Objekt selbst hat eine Bindung, sein Typ hat eine (über `Vera.Tags` oder eine Typbindung) oder sein eigenes Tag enthält den Trigger.
- Waffenereignisse (`Fire`, `HitTarget` und `Detonated`) gelten auch für Objekte, die eine gebundene Waffe, einen Sprengkopf oder einen Projektiltyp verwenden. Eine Waffenbindung gilt für jeden Schützen, der diese Waffe verwendet, unabhängig von der Art des Schützen. Der Schütze ist das Subjekt.

  ```ini
  [RedEye2]                   ; a weapon
  Vera.Tags=MissileFiredTag   ; each shooter using RedEye2 raises its Fire trigger
  ```

- Für hochfrequente Ereignisse (Schaden, Feuer, Treffer, Projektildetonation, Zertrümmerung und Befehlsausführung) gibt es kein All-Objects-Abonnement. Wenn alle Objekte benötigt werden, bindet `bindAllTypes` des SDK den Trigger einzeln an jeden Typ, wodurch die Kosten deutlich werden. Die Kostenüberlagerung kennzeichnet diese Bindungen (Abschnitt 13).
- Code kann einen Auslöser nur für Ereignisse, die in [appendix 4.1](0001-wasm-extension-modules-api.md#41-stock-events-061) für die Zellbindung markiert sind, an eine Zellreferenz binden. Eine Zellbindung für andere Ereignisse ist ein ungültiges Argument. Map CellTags behalten ihr Bestandsverhalten.
- Von einem Objekt unabhängige globale Ereignisse (Hausereignisse, Logikereignisse, `Timer`, `SuperWeaponLaunched`) erfordern keine Bindung.
- Ein typgebundener Trigger führt für jedes gebundene Objekt eine separate Instanz aus (Abschnitt 7).

**Ereignisarten.**

- **Zugestellte Ereignisse** treten zu einem bestimmten Zeitpunkt ein, z. B. das Erleiden von Schaden, das Abfeuern oder die Zerstörung. In diesem Moment wird der Abzug ausgelöst. Seine Aktien- und Atomaktionen werden sofort ausgeführt und seine Modulaktionen werden mit der Ereignisnutzlast in die Warteschlange gestellt (Abschnitt 5). Neue von VERA gelieferte Ereignisse werden an sicheren Punkten ausgelöst (Abschnitt 5).
- **Abgefragte Ereignisse** beschreiben einen Zustand, z. B. einen Gesundheitszustand unter einem Schwellenwert, Geld über einem Schwellenwert oder eine Variable, die einem Wert entspricht. Die Engine prüft die Bedingung nativ im Intervall des Triggers, mit einer Untergrenze für den Objektbereich (Abschnitt 15.4). Es wird beim Übergang zu „true“ ausgelöst und kann nicht erneut ausgelöst werden, bis eine Prüfung die Bedingung „false“ feststellt. Objekte werden anhand der Erstellungsserie des Objekts in Frames überprüft, in denen `frame % interval == serial % interval` ist. Bei Hausumfragen wird stattdessen der Haus-Array-Index verwendet. Das übermittelte `Timer`-Ereignis ist nicht gestaffelt und wird einmal pro Zeitraum ausgelöst, gemessen ab dem Erstellungsrahmen des Triggers.
- Gewöhnliche Eigenschaften verwenden `PropertyPoll`. Um `HealthPercent < 30` alle 15 Frames zu testen, stellt das SDK `Trigger.onProperty(Prop.HealthPercent, Op.Lt, 30, 15).bind(E1).enqueue(onLowHealth).done()` bereit. Die Engine liest die Eigenschaft direkt und verfolgt Bedingungsübergänge. Anhang 4.4 listet Ereignisse auf, die zusätzliche Parameter, zusammengesetzte Berechnungen oder Timer-Resets bei Schreibvorgängen erfordern.
- **Entscheidbare Ereignisse** werden in der Ereignistabelle markiert. Ein Trigger mit einem Entscheidungshandler fragt das Modul synchron am Entscheidungspunkt (Abschnitt 6f).
- Jedes Ereignis identifiziert das Objekt, an das es gebunden ist (das Subjekt), sowie alle anderen beteiligten Objekte, beispielsweise einen Angreifer, ein Ziel, ein Transportmittel oder einen Produzenten.
- Datensatzwerte sind Ganzzahlen oder Referenzen. Der Schaden ist wie im Originalspiel eine ganze Zahl. Die Simulations-API hat keine Gleitkommawerte.

**Filterklauseln.** Ein Ereignis akzeptiert bis zu N Klauseln (Abschnitt 15.4) und alle müssen gelten (AND).

- Eine Klausel hat die Form `Subject|Other|House .property operator value` oder `Var(scope,name) operator value`. Die Operatoren sind `=`, `!=`, `<`, `<=`, `>` und `>=`; der Wert ist konstant. `House` ist das Haus des Auslösers: Verwenden Sie das Haus in seiner Definition, wenn es ungleich Null ist, andernfalls der aktuelle Besitzer des Subjekts. Ohne Betreff (globales Ereignis) verwenden Sie das neutrale Haus der Karte (`Neutral`).
- Die Engine prüft Klauseln nativ, bevor sie einen Datensatz in die Warteschlange stellt. Fehlerhafte Ereignisse werden niemals zugestellt. Gewöhnliche Eigentumsklauseln sind im Rahmen des Modulbudgets kostenfrei. Bei der Auswertung abgeleiteter Eigenschaften wie `NearbyEnemyCount` und `TargetInRange` werden die Kosten dem besitzenden Modul in Rechnung gestellt (Abschnitt 5).
- `find` verwendet das gleiche Klausellayout (Abschnitt 6c).
- INI-Beispiele sind `Where1=Subject.HealthPercent<30` und `Where2=Var(Subject,Panicked)=0`. Siehe „INI-Format“ unten.
- Gemeinsame berechnete Bedingungen werden zu abgeleiteten Eigenschaften, wie z. B. `NearbyEnemyCount` und `TargetInRange`. Schreiben Sie andere Bedingungen als `if`-Anweisungen im Code. Implementieren Sie Disjunktion, objektübergreifende Vergleiche und Zählungen im Code.
- Alarmstufe Rot: 2 variable Ereignisse (27, 28, 36, 37) bleiben verfügbar.

**INI-Format.** Mod-Typ-Bindungen verwenden benannte Abschnitte und Map-Trigger verwenden die standardmäßige durch Kommas getrennte Codierung. Keiner ersetzt den anderen. `Vera.Tags` in einer Map wird mit einer Warnung ignoriert und die Map `[Events]` und `[Actions]` akzeptieren keine Filterklauseln.

- Schlüssel, die auch ohne Module funktionieren, beginnen mit `Vera.` und Abschnitte mit `Vera`. `Wasm` gilt nur für Modulrichtlinien, Einbettungen und Aufrufe nach Namen: `[VeraWasm]`, die beiden Paketabschnitte und `Wasm:name`.
- Triggerabschnitte akzeptieren nur die Schlüssel im Anhang. Ein unbekannter Schlüssel, ein wiederholter Schlüssel, sowohl nummerierte als auch nicht nummerierte Formen eines Schlüssels, eine Lücke in der Nummerierung `Event<n>` oder `Action<n>` oder ein nicht auflösbarer Name verweigert die Übereinstimmung und benennt Abschnitt und Schlüssel. Die Nummerierung beginnt bei 1, was einen nicht nummerierten Schlüssel bedeutet.
- Ein Textargument muss das letzte sein und übernimmt den Rest, der Kommas, aber keine Semikolons enthalten darf.
- Eine physikalische Leitung inklusive Schlüssel ist maximal 511 Bytes groß. Ein überlanger VERA-Schlüssel ist ein Fehler und wird niemals abgeschnitten.
- Ohne ein Modul kann ein Mod Variablen in `[VeraVars]` in `rulesmd.ini` deklarieren, z.B. `Panicked=Object,Private,0` (Umfang, Sichtbarkeit, Standard, wie in `vera.vars`). Sie teilen sich eine Tabelle mit den Variablen des Mod-Moduls, zuerst INI in Dateireihenfolge, dann das Modul. Ein doppelter Name verweigert die Übereinstimmung. Maps können mit diesem Abschnitt keine Variablen deklarieren.

Stock-, Atom- und KI-Aktionen werden ausgeführt, wenn der Auslöser ausgelöst wird. Warteschlange für Modulaktionen zur Zustellung. Informationen zu Feldern, Bindungsbereich und Versionsstufen finden Sie unter [binding example](#binding-a-trigger-to-a-type) und [event tables](0001-wasm-extension-modules-api.md#4-event-kinds). Module speichern historische Werte in Variablen oder im Modulspeicher. INI liefert keine Rekorder, Operatoren oder Ausdrücke für historische Werte.

### 6b. Aktionen <a id="6b-actions"></a>

Das [action kind tables](0001-wasm-extension-modules-api.md#5-action-kinds) listet die Aktienaktionen 0..145 (plus 146..149 mit aktiviertem Ares), Atom-, KI- und Modulaktionen nach Nummer auf. Eine Art hat zwei Verwendungszwecke:

- Der Modulcode führt `action(kind, target, params, len)` direkt gegen eine explizite Objekt-, Haus-, Zellen- oder Projektilreferenz aus. Trigger-, Tag- und Team-Referenzen gehen in `other` in die Parameter ein. Aktionen, die Objekte erstellen, geben das Handle des neuen Objekts zurück. Andere Aktionen geben den Wert 0 zurück. Beide geben den Status im selben Aufruf zurück.
- Die Aktionsliste eines Triggers enthält dieselbe Art mit einem Zielselektor und Parametern ([trigger definition](0001-wasm-extension-modules-api.md#fixed-layouts)).

Das direkte Festlegen von Gesundheit, Rang oder Munition erfordert einen Schreibvertrag. Der Code verwendet `set` für die Eigenschaft und ein Trigger codiert denselben Schreibvorgang mit `SetProperty`. Beide laufen über denselben Staatseigentümer. Das SDK kann benannte Eigenschaftssetzer generieren. Inkremente, Schadenszuordnung und zum Zeitpunkt des Auslösens gelöste Argumente haben eine unterschiedliche Gameplay-Semantik und behalten ihre Aktionen bei.

**Atomaktionen** sind augenblickliche Spielvorgänge mit jeweils einem Besitzer: eine Waffe abfeuern, eine Superwaffe abfeuern, Schaden verursachen, töten, entfernen, ein Objekt erstellen, teleportieren, einen Sprengkopf zünden, eine Variable schreiben, eine Eigenschaft ändern oder das Spiel für ein Haus beenden, unter anderem ([appendix 5.3](0001-wasm-extension-modules-api.md#53-atomic-actions)). Der Schaden richtet sich nach den Regeln für Sprengköpfe und Panzerung und ist eine Quelle für Tötungspunkte und Veteranenstatus. Das direkte Setzen von Gesundheit gewährt keine Gutschrift. Das Teleportieren zu einer besetzten Zelle folgt der angegebenen Regel für die Auswahl einer nahegelegenen Zelle oder schlägt fehl.

Auslöseraktionen wählen ihr Ziel mit `ActionTarget` aus:

- `Subject` (Standard): der Betreff des Ereignisses.
- `Other`: das andere Objekt im Ereignis.
- `TagHolder`: das Objekt, das das Tag des Triggers enthält, die Zelle für ein CellTag oder das Objekt, das das Ereignis für einen gebundenen Trigger auslöst.
- `Projectile`: das Projektil im Ereignis.
- `House`: Das Haus in den Parametern, fällt auf das Triggerhaus für 0 zurück.
- `Cell`: die Zelle in den Parametern.

Parameter haben ein festes Layout mit einer ID, zwei kleinen Ganzzahlen, zwei Ganzzahlwerten, einer Zelle, einem Haus, einer Referenz und Text ([action parameters](0001-wasm-extension-modules-api.md#fixed-layouts)). Aktionen, die nur im Code verfügbar sind, z. B. das Erstellen eines Projektils, können zusätzliche Daten variabler Länge enthalten. Aktionen ohne Ziel, wie z. B. `SetTechLevel` und `Log`, ignorieren es.

Geben Sie einen Wegpunkt als [waypoint reference](0001-wasm-extension-modules-api.md#references) an. Bei `trigger_create` löst die Engine es in seine Zelle auf, da sich Wegpunkte nie bewegen. Ein fehlender Wegpunkt ist ein Kartendatenfehler: `trigger_create` gibt `(0, NotFound)` zurück, erstellt keinen Trigger, protokolliert den Fehler und lässt das Modul aktiviert. Bei einem INI-Trigger meldet die Lobby den Fehler beim Laden.

Feste Regeln lösen die verbleibenden Argumente auf:

- Explizite Häuser (ein `House`-Ziel, neuer Besitzer für `SetOwner` oder Besitzer eines erstellten Objekts) stammen aus dem Hausparameter. Ein Nullwert wählt das Triggerhaus in einem Trigger aus (Abschnitt 6a) und ist bei einem Direktaufruf ungültig (Abschnitt 3). Aktienaktionen, die implizit das Auslösehaus verwenden, wie z. B. `LightningStormStrike`, verwenden dasselbe Haus.
- Bei einem Auslöser ist die optionale Schadensquelle, eine Tötung oder eine Detonation (`Kill`, `Damage`, `DetonateWeapon`, `DetonateWarhead`) das andere Objekt des Ereignisses. Bei Abwesenheit läuft die Aktion ohne Quelle ab und gewährt keine Tötungsgutschrift. Direktaufrufe verwenden den Referenzparameter.
- Ein zweites Objekt, auf das reagiert wird (ein Passagier), kommt vom anderen Objekt des Ereignisses in einem Trigger und vom Referenzparameter in einem direkten Aufruf. Wenn es nicht vorhanden ist oder wenn `FireWeapon` keine Zelle, kein anderes Objekt oder aktuelles Ziel zum Anvisieren hat, gibt die Aktion `Gone` zurück und wird übersprungen.
- Die Zelle eines Objekts ist die Zelle, die es einnimmt. Ein `Projectile`-Ziel verwendet die Zelle darunter. Bei den Koordinaten handelt es sich um die Zellenmitte, mit der Ausnahme, dass `Projectile` die Projektilmitte verwendet. Wenn `CreateObject` ein Gebäude anvisiert, verlässt das neue Objekt den ursprünglichen Ausgang der Fabrik ([appendix 5.3](0001-wasm-extension-modules-api.md#53-atomic-actions)).
- [Appendix 5.1](0001-wasm-extension-modules-api.md#51-using-actions) gibt die Ziel- und Feldverwendung pro Aktion und Regeln an, z. B. wie `FireWeapon` zielt.

Validierung:

- `trigger_create` prüft die Parameter jeder Aktion. Eine immer ungültige Zielart (z. B. `Kill` mit Ausrichtung auf `Cell`) oder ein fehlendes Pflichtfeld (die Zelle für `LaunchSuperWeapon`) deaktiviert das Modul (Abschnitt 3). Direkte `action`-Aufrufe führen die gleichen Prüfungen durch.
- Atomare INI-Aktionen werden zur Ladezeit validiert und in der Lobby gemeldet. § 6a regelt deren Schreibweise.
- Ein Ziel, das erst bei der Ausführung als ungeeignet befunden wird (z. B. `Kill` auf einem `TagHolder`, das in eine Zelle aufgelöst wird), ist ein Datenfehler. Die Aktion gibt `Refused` zurück, protokolliert den Status und wird übersprungen. Das Modul bleibt aktiviert.
- Atomare Aktionen werden sofort ausgeführt und können neue Ereignisse auslösen, wodurch Ketten mit demselben Frame möglich sind, vorbehaltlich der Beschränkungen in Abschnitt 5.

### 6c. Objekte, Eigenschaften und Modifikatoren <a id="6c-objects-properties-and-modifiers"></a>

**Referenzen.** Jede Referenz ist ein `i64`: ein Objekt-Handle (Einheit, Gebäude, Projektil, Haus, Team, Auslöser, Tag, Modifikator, Superwaffe oder Client-Knoten), Typreferenz, Zellreferenz, Wegpunktreferenz oder globale Regelreferenz. Das SDK kodiert alle Werte unter 2^53. Null bedeutet „keine“ ([appendix conventions](0001-wasm-extension-modules-api.md#references)).

**Eigenschaften.** `get(ref, prop)` liest eine Eigenschaft, `get_many(refs, n, props, m, out)` liest m Eigenschaften von n Referenzen in einem Aufruf und `set(ref, prop, value)` schreibt eine Eigenschaft. Die Tabellen gruppieren Eigenschaften nach Referenzart (Objekt, Haus, Zelle, Typen und Regeln, Globals, Trigger und Tags, Modifikatoren, Clientknoten). Jeder gibt an:

- Werttyp: Ganzzahl, Boolescher Wert, Festkomma, Aufzählung, Referenz, ID oder Zeichenfolge.
- Schreibzugriff und Timing: jederzeit oder nur in `on_rules`. Schreibvorgänge erfolgen über den derzeitigen Eigentümer der Immobilie. Durch Schreiben von `Owner` wird der Besitz übertragen, und durch Schreiben von `Mission` wird eine Mission wie ein Spielerbefehl in die Warteschlange gestellt.
- Kundensichtbarkeit (Abschnitt 10).
- Ob Modifikatoren gelten.

`get` liest den effektiven Wert, nachdem alle Modifikatoren auf den Basiswert angewendet wurden. String-Eigenschaften geben eine String-ID für `name_of` zurück. Das SDK gibt die Zeichenfolge direkt zurück.

**Abgeleitete Eigenschaften und Ansichtspunkteigenschaften.** Die Engine berechnet Eigenschaften wie `HealthPercent`, `NearbyEnemyCount` und `TargetInRange`. Einige hängen vom Besichtigungshaus ab (`Relation`, `Revealed`, `Buildable`, `Placeable`). Filter verwenden das Triggerhaus, `find` verwendet das `viewpoint` der Abfrage und der Client verwendet den lokalen Player. Die direkte Simulation `get` hat keinen Standpunkt und gibt `Unsupported` zurück. `Placeable` erfordert ebenfalls einen Typ und wird nur in `find` (einschließlich `client_find`) mit `type` der Abfrage ausgewertet. Andere Verwendungen geben `Unsupported` zurück.

**Modifikatoren.** `modify(ref, prop, op, value, frames, source, group)` fügt einer modifizierbaren Eigenschaft eines Objekts oder Hauses einen Modifikator hinzu und gibt dessen Handle zurück. `unmodify(modifier)` entfernt es vorzeitig. SDK-Methoden sind `Modifier.add`, `Modifier.multiply` und `Modifier.override`, zum Beispiel `Modifier.multiply(unit, Prop.SpeedMultiplier, fixed(0.5), 150)`. Jeder ruft einmal `modify` auf. Optionale Quelle und Gruppe kodieren direkt als Ganzzahlen und beide haben standardmäßig den Wert 0.

- Operationen sind Addition (`add`), Festkomma-Multiplikation (`multiply`) und Ersetzung (`override`). `frames` ist die Dauer in Frames, negativ für unbegrenzt. `source` ist das Quellobjekt für Kill Credit und Quellregeln oder 0. `group` ist die Ausschlussgruppe, mit 0 für nicht gruppiert.
- Die Engine besitzt, speichert und hasht Stacking, Ausschlussgruppen und Ablauf.
- **Zusammensetzung.** Sei P der native und Phobos-Wert in dieser Lesephase, A die Summe der Additionen, M die Multiplikatoren in der Handle-Befehl und O die letzte Überschreibung. Eine Multiplikatoreigenschaft ist P × (1 + A) × alle M, eine Mengeneigenschaft ist (P + A) × alle M und mit einem O ist das Ergebnis O. Boolesche Werte, IDs, Aufzählungen, Masken und Farben akzeptieren nur Überschreibungen. Eine Operation, die die Eigenschaft nicht akzeptiert, oder ein negativer Multiplikator für eine Multiplikatoreigenschaft gibt `Refused` zurück. Der Bereich wird zuerst in Phobos-Befehl berechnet, dann mit (1 + A) und jedem M multipliziert, wobei nach jeder Multiplikation gegen Null gekürzt wird, wobei die Additionen zuletzt erfolgen. O ersetzt dort sowohl den Phobos- als auch den Modulbegriff. Phobos-Begriffe, die durch Sprengköpfe gefiltert oder zufallsbasiert sind, bleiben in ihrer eigenen Stufe und werden nicht durch O ersetzt. Klemmen Sie nur Modulbegriffe, niemals P. Mit Ausnahme von Eigenschaften pro Waffe wie Reichweite, Berechnung und Cache-Ergebnissen bei Änderung (Abschnitt 15).
- **Präzision.** Modifikatorbrüche sind Q16.16. Phobos-Effekte behalten ihre doppelten Werte und werden nicht in Modifikatoren umgewandelt. Stufen und Operationsreihenfolge stimmen überein, aber ein Bruch ohne exakte Darstellung kann zu einem um 1 abweichenden Ergebnis runden.
- **Stapelung.** Stapel der Gruppe 0. Eine Gruppe ungleich Null wird durch (Ursprung, Objekt oder Haus, Eigentum, Gruppe) verschlüsselt und durch Hinzufügen wird ihr Mitglied ersetzt. Jedes (Ursprung, Objekt oder Haus, Grundstück) hat eine Schichtobergrenze (Abschnitt 15.4), zu der durch eine Ersetzung nichts hinzugefügt wird. Bei Überschreitung wird `Refused` zurückgegeben und nichts entfernt.
- **Aktualisieren.** `modify` verfügt über keine direkte Aktualisierung. Eine Ersetzung in derselben Gruppe erhält ein neues Handle und übernimmt den neuen Wert, die neue Quelle und die neue Dauer, auch wenn diese kürzer sind, bewegt sich zuletzt und erhöht `ModifierExpire` und dann `ModifierStart`. Aktualisierung nach Quelle, Stapelanzahl und Abklingzeiten gehören zu INI-Verhalten oder Phobos-Effekten und sind keine `modify` Argumente.
- **Dauer.** In Frame F mit `frames = N` hinzugefügt, läuft ein Modifikator zu Beginn der Modulphase von Frame F + N ab. Null zählt als 1 und negativ ist unbestimmt. Das Verlassen der Karte, die Fahrt mit einem Transportmittel oder das Einfrieren führt nicht zu einer Pause. Sie überdauert einen Besitzerwechsel und eine direkte Konvertierung und wird nicht übertragen, wenn das Objekt ersetzt oder entfernt wird.
- **Ursprung.** Gruppenersetzung und `RemoveModifiers` wirken nur innerhalb ihres Ursprungs. `unmodify` entfernt genau das angegebene Handle, unabhängig von seinem Ursprung.
- Modifikatoren sind Objekte mit Eigenschaften (verbleibende Frames, Ziel, Quelle, Gruppe). `ModifierStart`, `ModifierStacks` und `ModifierExpire` melden sie. Ein Hausmodifikator löst diese als globale Ereignisse mit diesem Haus in `house` ([appendix 4.3](0001-wasm-extension-modules-api.md#43-new-delivered-events)) aus.
- Frühere anhaltende Effekte werden zu modifizierbaren Eigenschaften, einschließlich Multiplikatoren, Reichweite, Tarnung, Feuerverbot und Todesverhütung ([appendix 7.2](0001-wasm-extension-modules-api.md#72-modifiable-properties)). In Sonderfällen werden die Angriffsimmunitätsbitmaske `ImmunityFlags`, Überschreibungen von `PrimaryWeapon` und `SecondaryWeapon`, `LaserTrailType`, die Aktion `AttachAnim`, zeitgesteuertes `Convert`, zukünftige Bewegungsaktionen für Würfe und Stöße und `Teleport` verwendet. Transformation, Chronobewegung und Bewegung schließen sich gegenseitig aus. Ihr Besitzer stellt sicher, dass nur einer aktiv ist.
- Text, Zahlen oder Schaltflächen über einem Objekt gehören zu Client-Knoten und sind nicht in Version 1 (Abschnitt 10) enthalten.
- Durch die Aktivierung der Modulfunktion (Abschnitt 14) wird der Modifikatorbesitzer unabhängig von Phobos aktiviert. Nur der Phobos-Schalter ermöglicht das Lesen seiner AttachEffect-INI-Schlüssel (`AttachEffect.*` für Typen, Waffen und Sprengköpfe und `[AttachEffectTypes]`), wodurch das Verhalten des Bestands erhalten bleibt. Der Phobos AttachEffect-Besitzer hält sie zeitlich pro Effektinstanz und setzt sie vor den Modifikatoren in derselben Lesephase zusammen. Sie sind keine Modifikatoren: Sie erscheinen nicht in `find(Modifiers)` und lösen keine Modifikatorereignisse aus. Gemeinsamer Phobos- und Modulmodifikatorcode ist in jedem Build enthalten. Laufzeitschalter geben die jeweiligen Eingänge frei (Abschnitt 14).

**Suchen.** `find(query, len, out, cap)` durchsucht Objekte, Häuser, Zellen, Typen, Teams, Auslöser, Tags, Modifikatoren oder Superwaffen. Es schreibt in einen vom Aufrufer bereitgestellten Puffer, schreibt die geschriebene Anzahl und die Fortsetzungsposition in eine kleine Ergebnisstruktur und gibt den Status zurück.

- Durchsuchen Sie die gesamte Karte, eine Zelle plus Radius oder ein Rechteck. Filtern Sie nach Typ oder Haus und optionalen Klauseln im Trigger-Layout, mit dem Kandidaten `Subject`.
- Die Ergebnisse folgen der Erstellungsserie unabhängig von der Engine-Speicherreihenfolge. Zellen verwenden den Zellindex, Häuser verwenden der Befehl der Hausreihen, Modifikatoren verwenden die Einfügereihenfolge und Typen verwenden die Typ-ID.
- SDK `.first()` übernimmt das erste Match. `.page(buffer, after)` füllt einen vorhandenen Puffer mit einem Host-Aufruf pro Seite. Fahren Sie mit der letzten Sortierposition der vorherigen Seite fort, auch wenn das Objekt gelöscht wurde. Jede Seite liest die Welt zum Zeitpunkt des Aufrufs, sodass neu hinzugefügte Übereinstimmungen nach dem Cursor möglicherweise auf späteren Seiten angezeigt werden.
- Karten- und Zellabfragen verwenden Zellreferenzeigenschaften: Geländetyp, Höhe, Überlagerung, Erz, Passierbarkeit nach Bewegungstyp, offengelegter Zustand, Platzierung und CellTag.
- Frühere Sonden zum Schießen auf das aktuelle Ziel, die Reichweite und Platzierung der Primärwaffe werden zu abgeleiteten oder Sichtpunkteigenschaften: `TargetInRange`, `CanFireAtTarget`, `Placeable`. Untersuchungen nach willkürlichen Waffen und Zielen werden zurückgestellt. Verwenden Sie `find` mit `Placeable=1` und dem Modulcode, um die nächstgelegene gesetzliche Zelle zu finden.

Siehe [property tables](0001-wasm-extension-modules-api.md#7-properties) und [search scopes](0001-wasm-extension-modules-api.md#82-search-scopes-find). Client-Lesevorgänge machen nur das sichtbar, was die eigene Schnittstelle des lokalen Players anzeigen kann (Abschnitt 10).

### 6d. KI <a id="6d-ai"></a>

Computerhäuser behalten ihre KI. Die bestehenden Konzepte umfassen KI:

- **Definitionen** sind INI: Task Forces, Teamskripte, Teamtypen und KI-Trigger (`[TaskForces]`, `[ScriptTypes]`, `[TeamTypes]`, `[AITriggerTypes]`), mit den darin aufgeführten Abschnitten bilden sie das KI-Dokument (`AIMD.INI` plus Karte, mit unveränderter Schichtung). `rules_get` liest sie aus dem zusammengeführten AI-Dokument.
- **Operationen** sind Aktionsarten: ein Team gründen (Aktion 4 auf Lager oder `CreateTeamUnlimited` um die Zählgrenze zu umgehen), ein Team auflösen, Mitglieder hinzufügen oder entfernen und KI-Aktionen 74 bis 79 auf Lager haben.
- **Status** wird als Eigenschaften angezeigt: Teamtyp, Skript, Skriptcursor und Erfolgsflag, AI-Trigger-aktiviertes Flag und der hausweite AI-Trigger-Schalter. Das Schreiben von `Script` oder `Cursor` ändert das Skript eines laufenden Teams oder springt zu einer Zeile.
- **Team-Skriptaktionen** bleiben eine nummerierte Tabelle ([appendix 6.2](0001-wasm-extension-modules-api.md#62-team-script-actions)), die als Daten in `[ScriptTypes]` verwendet wird.

In Version 1 kann `on_rules` das AI-Dokument nicht schreiben: `rules_set` auf diese vier Listenabschnitte oder die Abschnitte, die sie auflisten, gibt `Refused` zurück, anstatt stillschweigend keine Auswirkung zu haben. Definieren Sie AI in `AIMD.INI` oder der Karte. Modulschreibvorgänge werden einer späteren Nebenversion überlassen.

Alle KI-Operationen verwenden den vorhandenen KI-Besitzer. Ein Modul kann auch ein Computerhaus steuern, wie es ein Spieler mit `order` tun würde (Abschnitt 6g). Befehle gehen über den Befehlsinhaber und die native KI läuft neben ihnen weiter.

### 6e. Variablen <a id="6e-variables"></a>

Variablen ersetzen frühere Markierungen durch bereichsbezogene `i64`-Ganzzahlen und explizite Sichtbarkeit.

- **Geltungsbereich:** Global, Haus oder einzelnes Objekt. In `var_get(scope, var)` und `var_set(scope, var, value)` wählt 0 den globalen Bereich aus. Andernfalls geben Sie eine Haus- oder Objektreferenz an. Eine Nichtübereinstimmung mit der Deklaration ist ein ungültiges Argument.
- **Sichtbarkeit:** privat (keine Kunden für eine globale, nur der besitzende Spieler für ein Haus oder Objekt), Verbündete (auch verbündete Spieler), in Sichtweite (nur einzelne Objekte, auch Spieler, die das Objekt gerade sehen) oder öffentlich (jeder).
- **Deklarationen.** Der benutzerdefinierte Abschnitt `vera.vars` Wasm deklariert Name, Bereich, Sichtbarkeit und Standard. Das SDK gibt es zur Erstellungszeit aus der Projektkonfiguration aus. Eine Deklaration generiert Simulations-Lese-/Schreibzugriffe und schreibgeschützte Client-Zugriffsfunktionen. Globale Variablen verwenden `Wave.get()`; Haus- und Objekt-Accessoren nehmen die passende Referenz. Accessoren lösen Match-Local-IDs bei der Initialisierung auf und speichern sie im Cache. Filter und atomare Aktionen akzeptieren generierte Variablennamen. Client-Lesevorgänge prüfen weiterhin die Sichtbarkeit. Dynamische Cross-Origin-Referenzen werden nach Namen aufgelöst. `lookup` gibt eine Variablen-ID für einen Namen zurück. Namen sind in den Modulbytes sichtbar.
- **Lokale und globale Variablen von Red Alert 2** sind feste Ausnahmen: globaler Bereich, privat, Standard 0, Werte 0 oder 1 (jeder Schreibvorgang ungleich Null wird zu 1) und feste IDs ([variable IDs](0001-wasm-extension-modules-api.md#ids)).
- Wie bei Kartenaktionen werden durch das Setzen einer Variablen die Timer der darauf wartenden Trigger zurückgesetzt (Ereignisse 27, 28, 36, 37 und `VariablePoll`).
- Objektbezogene Variablen verschwinden mit ihrem Objekt. Die Engine besitzt alle Variablen, indiziert sie per Referenz in Seitentabellen, speichert sie und hasht sie (Abschnitt 15).
- Filter können Variablen testen (`Var(Subject,Panicked) = 0`), Triggeraktionen können sie mit `SetVar` schreiben und `find` kann mit Variablenklauseln suchen.

**Kampagnen.** Jede Mission ist eine neue Ladung. Modulspeicher, Globale und Tabellen, Zufallsströme, deklarierte Variablen jedes Bereichs, Trigger, Modifikatoren und Datensätze in der Warteschlange beginnen in ihrem Anfangszustand. Nur der Kampagnenübertragungsdatensatz der Engine bleibt bestehen. Module verwenden es über die Variablen-IDs 100..149 (50 Globals von Alarmstufe Rot 2, 0 oder 1). Eine verfasste Serie muss `Globals=Yes` in `[CarryOver]` setzen. Übertragene Werte werden vor `on_scenario_start` zurückgeschrieben und `on_rules` sieht sie nicht. Bei einem Neustart oder erneuten Versuch wird der Datensatz vom Eintritt in die Mission verwendet. Beim Laden wird der gesamte Modulstatus aus dem Speicher wiederhergestellt.

### 6f. Entscheidbare Ereignisse <a id="6f-decidable-events"></a>

Entscheidbare Ereignisse ersetzen die früheren Überschreibungspunkte. Die Ereignistabelle identifiziert, welche Ereignisse entscheidbar sind, und definiert ihre Ergebnisslots. Für `TakeDamage` ist das Ergebnis der endgültige Schaden nach Festlegung von Panzerung und Immunität, für `TargetChanged` das ausgewählte Ziel, für `FatalDamage` der Todesmodus und für `Fire` ein Schussplan. Nur-Entscheidungs-Ereignisse wie `ProductionAllowed` und `CommandAllowed` haben kein geliefertes Formular.

- Ein Trigger mit einem Entscheidungshandler (SDK `.decideSync(fn)`) löst eine Entscheidungsanforderung am Entscheidungspunkt anstelle der Zustellung an einem sicheren Punkt aus. Anforderungen folgen den Bindungsbereichen und Filtern der Ereignistabelle. Globale Ereignisse wie `Defeat` benötigen keine Objektbindung.
- Die Engine ruft `on_decide(ptr, count)` synchron auf. Jeder Entscheidungsdatensatz fester Größe enthält den Ereignisdatensatz, den nativen Wert, das vorherige Ergebnis, den Ergebnisbereich und das behandelte Flag ([fixed layouts](0001-wasm-extension-modules-api.md#fixed-layouts)). Größere Ergebnisse (Abschusspläne, Pfade, Projektilschritte pro Frame) werden in den zugehörigen Ergebnisbereich der Anfrage verschoben.
- Ein Entscheidungspunkt ist der Punkt, an dem die Engine ein Ergebnis festlegt, beispielsweise das Setzen eines Ziels während der Drehung eines Objekts, das Zufügen von Schaden oder das Abfeuern eines Schusses. Aufrufe folgen der deterministischen Engine-Commit-Befehl. Die Engine fragt während der spekulativen oder parallelen Vorberechnung (Zielerfassungsvorschau, Wegfindungsstapel, Verfolgungsbewertung) niemals nach Entscheidungen, deren Antworten möglicherweise verworfen werden.
- In Version 1 ist `count` immer 1. Jede Anfrage und jedes Kettenglied ist ein eigener `on_decide` Aufruf. Der `previous` des nächsten Links, seine Budgetprüfung und sein `random`-Substream folgen aus dem Zustand, den der vorherige Aufruf hinterlassen hat. Wenn die Engine an einem Punkt einen Batch festschreibt (z. B. `ProductionAllowed`), ordnen Sie die Anfragen nach der Seriennummer des Subjekts, dann nach dem Hausarray-Index, dann `id` und schreiben Sie fest, nachdem über jede Anfrage entschieden wurde. Mehrere Entscheidungsauslöser eines Moduls bilden Verknüpfungen in der Erstellungsreihenfolge. Der Lieferbereich muss einen Datensatz und seinen Ergebnisbereich enthalten, dessen Größe pro Ereignisart festgelegt ist (Abschnitt 15.4). Wenn später Batch-Entscheidungen erforderlich sind, fügen Sie diese als neuen Export hinzu, ohne `on_decide` zu ändern.
- Handler dürfen nur [imports](0001-wasm-extension-modules-api.md#11-imports) mit der Markierung `decide` verwenden. Durch den Aufruf einer Schreibfunktion wird das Modul deaktiviert.
- Ein Handler kann den Status im Modulspeicher behalten. Aufrufe erfolgen nur an Commit-Punkten in deterministischer Befehl, sodass auf jeder Maschine ein identischer Status vorliegt. Der Handler `random` bezieht sich auf einen abgeleiteten Unterstrom (Abschnitt 4), sodass die Anzahl der Entscheidungsaufrufe den RNG des Hauptmoduls nicht vorrückt.
- Abschnitt 2 definiert die Mod/Map-Verkettung. Abschnitt 5 definiert Wiedereintrittsfreiheit und Budgets.
- Lokale oder häufige Leser, einschließlich der Seitenleiste und der KI, lesen zwischengespeicherte Ergebnisse. Beispielsweise wird `ProductionAllowed` einmal pro Frame für jedes Haus und jeden gebundenen Typ festgelegt und das Ergebnis wird in der Seitenleiste angezeigt.

Version 1 friert drei entscheidbare Ereignisse ein: `TakeDamage` (endgültiger Schaden beglichen), `ProductionQueued` (ob eingereiht werden soll) und `Defeat` (Veto-Triebwerksausfall). Wenn `ProductionQueued` für ein Computerhaus abgelehnt wird, löscht die Engine ihre Auswahl in dieser Produktionskategorie und wählt erneut.

- **Vorschau, nicht eingefroren in Version 1:** `ProductionAllowed` (ausdrückbar mit `AllowType`) und `CommandAllowed` (muss zuerst Computer-KI-Missionen abdecken).
- **Schilde:** Vorschau fügt `DamageIncoming` (Schaden am Empfangseingang, wobei der Schildschaden von der Engine anhand der vom Auslöser deklarierten Panzerung berechnet wird) und die modifizierbare Eigenschaft `TargetArmor` (Panzerung für das Zielen und die Feuererlaubnis) hinzu. `TakeDamage` fragt nur, wenn der Schaden über 0 liegt, daher kann es keinen Schild mit seiner eigenen Panzerung implementieren. Beide frieren in Version 1 erst ein, nachdem die folgenden Fälle bestanden wurden. Phobos-kompatible Schilde bleiben in der Engine und Module müssen sie nicht Punkt für Punkt reproduzieren.
- **Später:** Entscheidungsformen von `TargetChanged`, `Fire` und `FatalDamage` sowie `Launch` und `ProjectileFrame`. Modulsonde mit `has_kind`.

**Shield-Akzeptanz.** Schreiben Sie einen minimalen Shield und einen Überladungs-Shield mit dem öffentlichen SDK (Abstand 0, Multiplikator 1):

| Fall | Erwartet |
| --- | --- |
| Hülle 0 %, Schildpanzerung 100 %, Schild 200, eingehende 50 und 100 | Schild verliert 50 und 100, Gesundheit bleibt unverändert (nicht mindestens 1) |
| Schild 30, Hülle 50 %, Schildpanzerung 100 %, Eintreffen 100 | Schild 0, Gesundheit verliert 35 |
| Schild 20, Hülle 100 %, Schildpanzerung 50 %, Eintreffen 100 | Schild 0, Gesundheit verliert 60 |
| Negativer Eingang, Schild nicht voll | Schild erholt sich, Gesundheit unverändert |
| Ignorieren-Verteidigung, Eiserner Vorhang, Immunität | Nicht gefragt, einheimische Siedlung |
| Falloff-, Cap- oder Rüstungsmultiplikator | `value2` entspricht dem Wert des Motorschadenskernels |
| Direktfeuerwaffe, Wanne 0 %, Schildpanzerung 100 % | Zielt und feuert, während man abgeschirmt ist, stoppt nach der Pause (ein Frame zu spät ist erlaubt) |
| Mehrere Treffer im Frame, Selbstschaden, Entscheidungsbudget aufgebraucht | Wie in Abschnitt 5, auf jeder Maschine identisch |
| Gespeichert bei Überladung oder einem Treffer vor der Pause | Das Fortfahren liefert den vollständigen Hash eines kontinuierlichen Laufs (Abschnitt 15.1) |
| Kein Modul | Zustands-Hash ist in jedem Frame mit dem Bestand identisch |

### 6g. Hausordnungen <a id="6g-house-orders"></a>

`order(house, ptr, len)` lässt ein Simulationsmodul ein Computerhaus so steuern, wie ein Spieler sein eigenes Haus steuert. Es benötigt das `Order`-Layout und [command table](0001-wasm-extension-modules-api.md#83-enums), dass Client-Module an `client_send_order` (Abschnitt 10) übergeben werden und Einheitenbestellungen, Produktion, Gebäudeplatzierung, Sammelpunkte, Reparatur, Verkauf und Superwaffen abdecken.

Eine Aktion führt eine Operation direkt aus. Mit einem Befehl wird das Haus dazu aufgefordert, zu tun, was der Spieler tun kann, und zwar auf Kosten und Schecks des Spielers. `CreateObject` stellt eine Einheit kostenlos her, während eine `QueueProduction`-Befehl dafür bezahlt und auf eine Fabrik wartet.

- **Häuser.** `house` muss ein Haus sein, das kein Spieler kontrolliert ((`IsHuman` ist 0 und kein Kampagnenspieler kontrolliert es), das nicht besiegt ist. Andernfalls gibt `order` `Refused` zurück. Das Haus eines Spielers nimmt nur Befehle von diesem Spieler entgegen, einschließlich des Kundenmoduls des Spielers. Dies beschränkt nur `order`: Ein `Mission` Schreiben oder die `SetMission` Aktion gibt jedem Objekt, einschließlich eines Spielers, eine Mission durch sein eigenes Haus, wie es ein Klick seines Spielers tun würde. Eine Null- oder Nicht-Hausreferenz ist ein ungültiges Argument (Abschnitt 3).
- **Timing.** Die Engine stellt der Befehl in die Warteschlange. Ein in Frame F erteilter Befehl wird in Frame F + 1 ausgeführt, in dem Schritt, der empfangene Spielerbefehle ausführt, wo auch immer die Modulphase liegt. Der Befehlsschritt folgt den Objektrunden, sodass Einheiten von den Objektrunden des Rahmens F + 2 aus auf ihn einwirken. Dieser Schritt führt zuerst die Spielerbefehle des Rahmens aus, dann der Befehle des Mod-Moduls und dann die des Kartenmoduls, jeweils in der Befehl der Erteilung. Bei Befehle gibt es keine Netzwerkbefehlsverzögerung. Jede Maschine gibt sie im Gleichschritt aus, und auch die native KI, die neben ihnen läuft, hat keine Verzögerung.
- **Zulassung.** Der Befehlsschritt akzeptiert nativ Befehle nur für Häuser, die ein Spieler kontrolliert. Es nimmt auch Modulbestellungen für Computerhäuser entgegen. Stock Play sendet niemals einen Befehl an ein Computerhaus, daher bleibt Stock Play unverändert.
- **Validierung.** Bei der Ausführung durchläuft ein Befehl die gleichen Prüfungen wie der identische Befehl des Spielers des Hauses, gegenüber dem Staat zu diesem Zeitpunkt, wie z. B. Einheitenbesitz, Voraussetzungen und Gebäudeplatzierung. Einheiten, die Spielerbefehle ignorieren (`IgnoreOrders`), ignorieren auch Modulbefehle. Einheiten, die weg sind oder nicht mehr zum Haus gehören, fallen aus dem Orden. Ein fehlgeschlagener Befehl hat für einen Spieler keinerlei Auswirkungen. Die Produktion verbraucht Credits und Bauzeit wie für einen Spieler. Zum Zeitpunkt der Ausgabe überprüft `order` nur das Haus, der Befehlstabelle (Ziel- und Wertarten, jeder Einheiteneintrag ein Objekthandle, eine Einheitenliste nur dort, wo die Tabelle eine auflistet) und das Limit pro Frame. Ein Verstoß gibt `Refused` zurück und stellt nichts in die Warteschlange. Ein unbekannter Befehl gibt `Unsupported` zurück.
- **Ergebnisse.** Ein ausgeführter Befehl löst die gleichen Ereignisse und Entscheidungen aus wie der identische Spielerbefehl, einschließlich `Commanded`, `CommandAllowed`, `ProductionQueued` und `ProductionCancelled`. `order` führt während des Aufrufs nichts aus und löst keine Ereignisse aus. Das Modul sieht das Ergebnis anhand von Eigenschaften, Suchen und Ereignissen in späteren Frames.
- **Kosten und Limits.** Berechnen Sie jeden Anruf pro Befehl und pro Einheiteneingabe. Cap-Befehle und Einheiteneingaben pro Modul und Frame (Abschnitt 15.4).
- **Speichert, wiederholt und stellt erneut eine Verbindung her.** Befehle gelangen niemals in den Netzwerkbefehlsstrom. Speichern und hashen Sie Befehle, die auf den nächsten Frame warten. Durch Wiedergabeen und das erneute Verbinden von Spielern werden die Module neu simuliert, die dieselben Befehle erneut erteilen, sodass Wiedergabeen sie nicht aufzeichnen müssen.
- **Native KI.** In Version 1 läuft die native KI des Hauses weiter (Abschnitt 6d). Es kann sein, dass dieselben Einheiten neu zugewiesen werden oder andere Produktionen in die Warteschlange gestellt werden, und Module können das Haus nicht übernehmen. Module können es mit `AiTriggersActive`, `AutoBaseBuilding` und der Ablehnung von `ProductionQueued` eingrenzen. Eine vollständige Übernahme ist ein Kandidat für die Zeit nach dem Einfrieren (siehe „Mögliche zukünftige Richtungen“).
- **Deaktiviertes Modul.** Verwerfen Sie die in der Warteschlange befindlichen Befehle (Abschnitt 3).

Das SDK erstellt Aufträge mit den Buildern, die `Client.order` verwendet ([appendix section 3](0001-wasm-extension-modules-api.md#3-sdk-mappings)).

### 7. Laufzeit-Trigger und Tags <a id="7-runtime-triggers-and-tags"></a>

Module erstellen Trigger nach demselben Modell wie Karten:

```ts
// TypeScript (AssemblyScript-compatible). convoy is the transport handle to watch.
const americans = Rules.country("Americans");
if (americans != NO_HANDLE) {
  const house = Find.houses().country(americans).first();
  if (house != NO_HANDLE) {
    const t = Trigger.on(Event.Killed).house(house).bind(convoy).enqueue(onConvoyLost).done();
    if (t != NO_HANDLE) Trigger.setEnabled(t, false);   // Pause; write true to resume.
  }
}

Trigger.on(Event.CrossesHorizontalLine) // Cell event marked for cell binding in appendix 4.1.
  .bind(Cell.at(40, 52))                // Cell binding.
  .enqueue(onLineCrossed).done();

Trigger.on(Event.TakeDamage).bind(Rules.technoType("E1")).enqueue(giPanic).done();   // Like Vera.Tags=: each E1 runs its own instance.
```

- Neu erstellte Trigger verbinden Map-Trigger in der vorhandenen Trigger-Laufzeitliste. Sie verfügen über deterministische IDs, die von den Karten-IDs getrennt sind, und die Trigger-Laufzeit speichert und hasht sie.
- Bindungen (`Vera.Tags` in INI, `trigger_bind` im Code) sind separate Abonnements und lassen den Objekt-Tag-Slot verfügbar. Vorplatzierte Kartenobjekte behalten ihre Tags und erhalten auch gebundene Trigger. Eine im Code erstellte Typbindung gilt sofort für jedes Objekt dieses Typs und ist sowohl für Mod- als auch für Map-Module verfügbar.
- Ein Objekt hat ein Tag und ein Tag kann mehrere Trigger verknüpfen. Tags unterstützen die Kompatibilität mit Alarmstufe Rot 2. Kartenauslöser werden über Tags angehängt. Die `Tag`-Eigenschaft eines Objekts ist lesbar und kann auf ein anderes vorhandenes Tag gesetzt werden, wobei das alte Tag wie im Original ersetzt wird. Module verwenden Objektbindungen und können keine Tags erstellen. Mehrere Tags an einem Objekt würden einen separaten VERA RFC erfordern.
- Ein Objekt mit einer Bindung oder einem Tag, das einen Modul-Trigger oder einen Trigger für ein neues VERA-Ereignis enthält, erhält ein eigenes Flag. Ereignissites lösen dann diese Ereignisse für das Objekt aus, auch wenn sein Typ keine Bindungen aufweist (Abschnitt 15).
- Jedes gebundene Objekt führt seine eigene Instanz eines gebundenen Triggers aus. Der Wiedergabesstatus gilt pro Objekt, sodass ein einmaliger Auslöser einmal pro Objekt ausgelöst wird. Typbindungen teilen sich eine Triggerdefinition. Der Status pro Objekt wird nur zugewiesen, wenn er vom Standard abweicht, beispielsweise nachdem ein einmaliger Trigger ausgelöst wurde (Abschnitt 15). Das Deaktivieren oder Entfernen eines Triggers wirkt sich auf jede Instanz aus. Wenn das Haus der Definition 0 ist, ist das auslösende Haus zum Zeitpunkt des Schießens der Eigentümer des Subjekts. Der Tag-Inhaber ist das Objekt, das das Ereignis auslöst.
- Durch das Entfernen eines Objekts werden seine Bindungen gelöscht. Der Auslöser bleibt erhalten und kann mit `trigger_remove` entfernt werden. `trigger_unbind` entfernt Bindungen vorzeitig. Beim Entfernen von Objekten, Tags und Triggern wird die vorhandene Trigger-Laufzeitbereinigung verwendet, um Links zu trennen.
- Zahlen: Ereignis- und Aktionstabellen sind unabhängig und enthalten beide Bestands- und Ares-Zahlen (Ereignisse 0..88, Aktionen 0..149). Unter 100000 gibt es nur Bedeutungen, die Stock oder andere Erweiterungen bereits haben. Neue VERA-Typen werden in 100000..199999 zugewiesen, und eine zugewiesene Nummer ändert sich nie und wird nie wiederverwendet. In Version 1 akzeptieren Bestandskartenauslöser nur die Aktion 100036 (`Module`) aus diesem Bereich. Eine andere Aktion in diesem Bereich in `[Actions]` oder ein beliebiges Ereignis daraus in `[Events]` verweigert die Übereinstimmung und benennt den Auslöser, da Stock ein unbekanntes Ereignis als wahr behandelt. Karten mit Modulaktionen, die auf `VeraMinVersion` festgelegt sind.

### 8. Regeln ändern <a id="8-changing-rules"></a>

| Wann | Was kann sich ändern | Mechanismus |
| --- | --- | --- |
| `on_rules` | Beliebiger Regelschlüssel, neue Typen (keine AI-Definitionen, Abschnitt 6d) | `rules_set(section, key, value)` nimmt INI-Text und nutzt native INI-Reader, Klammern und Nachbearbeitung. Im Lobby-Hash enthalten. |
| Während eines Spiels, nach Typ | Nichts in Version 1 | `rules_set` und `set` geben bei Typ- oder globalen Regelverweisen `Refused` zurück. Verwenden Sie Eigenschaften, Aktionen und Modifikatoren für objektspezifische Änderungen. |
| Während eines Spiels, nach Objekt | Gesundheit, Besitzer, Mission, Rang, Munition, Variablen und veränderbare Eigenschaften wie Multiplikatoren | Vorhandene Eigentümer pro Objekt durch `set`, `modify` oder Aktionen (Abschnitt 6c). |

- `rules_get(section, key, out, cap)` liest die Rohzeichenfolge, außer während der Modulinitialisierung. Gemeinsame Schlüssel verfügen auch über typisierte Eigenschaften für Typ- und globale Regelreferenzen ([appendix 7.7](0001-wasm-extension-modules-api.md#77-types-and-rules)), die den analysierten Wert angeben, den die Engine tatsächlich verwendet. Auf Schlüssel, die die Engine niemals liest, kann nur über `rules_get` bei zusammengeführtem Text zugegriffen werden. Während `on_rules` sieht `get` Werte, die vor der aktuellen Ebene verarbeitet wurden. Schreibvorgänge in diesem Aufruf werden nach der Layer-Verarbeitung für `get` sichtbar. Ein `set` für eine Typreferenz entspricht dem Aufruf von `rules_set` mit dem INI-Text des Werts.
- Eine spätere Nebenversion kann spielinterne Änderungen Schlüssel für Schlüssel öffnen. Jeder Schlüssel muss zunächst alle seine Leser auflisten und angeben, was mit vorhandenen Objekten, fliegenden Projektilen, laufender Produktion und Timern passiert und welche Caches ungültig gemacht werden sollen. Werte gehen in ein Overlay, das die Simulation besitzt, speichert, hasht und wiederholt, und jeder Leser sieht neue Werte nur an Frame-Grenzen.
- Während eines Spiels können keine neuen Typen hinzugefügt werden.
- Wenn Ares oder Phobos aktiviert ist, sehen Module ihre Regelschlüssel und können sie in `on_rules` ändern. Sie sind während eines Spiels ebenfalls schreibgeschützt.

### 9. Beispiel: Flugbahnen von Projektilen <a id="9-example-projectile-trajectories"></a>

Alle vier Stufen laufen in `rules.wasm`, weil sie bestimmen, was getroffen wird. `ui.wasm` kann visuelle Effekte wie Spuren und Beleuchtung hinzufügen.

| Stufe | Mechanismus | Kosten |
| --- | --- | --- |
| 1 | Vorhandene Schlüssel in `on_rules` (`Arcing`, `ROT`, `Vertical` und Phobos `Trajectory` festlegen, sofern aktiviert) | Keine Kosten im Spiel |
| 2 | Waffenabschuss oder Projektildetonation löst zusätzliche Projektile, Spaltungen am Detonationspunkt oder Ketten aus | Pro Ereignis, nur für gebundene Typen |
| 3 | Entscheidbar `Launch` gibt einen Pfad zurück (Anhang `PathSpec`: Bézier, Parabel, Spirale oder Wegpunkte). Der Motor bewegt das Projektil mithilfe eines festen Punkts entlang. | Eine Entscheidung pro Projektil |
| 4 | Pro Frame entscheidbare `ProjectileFrame` Läufe in der eigenen Projektilvorschubreihenfolge der Engine, bevor sich jedes gebundene Projektil bewegt. Der Handler liest Geschwindigkeit (`VX`, `VY`, `VZ`) und Position, liefert dann neue Geschwindigkeits-, Positions- oder Moduldaten oder fordert Detonation im Ergebnisbereich an (Anhang `ProjectileStep`). | Ein Aufruf pro gebundenem Projektil pro Frame |

- Die Stufen 3 und 4 werden zurückgestellt. Sie fügen nur Ereignisarten hinzu und erfordern keine neuen Exporte.
- Der Modulpfad ersetzt den Schritt „Kandidatenposition berechnen“ der nativen Weiterentwicklung (Homing oder native Trajektorie). Davor laufen Warteanimationen, verlorene Ziele und Bildsicherungen wie gewohnt ab, und ein von ihnen beendetes Projektil wird in diesem Bild nicht gefragt. Danach werden wie gewohnt und in der richtigen Befehl die normalen Flugbahnprüfungen (Boden, Brücke, Mauer, Gebäude, Verlassen der Karte), Reichweite, Feuersturmwände, gemeinsame Kollisionsprüfung, Annäherungszünder und Detonation durchgeführt. Ein normal zielsuchendes Projektil auf einem Modulpfad erhält ebenfalls die normalen Flugbahnprüfungen. Kollisionen, Schäden und Sprengköpfe bleiben bei ihren Besitzern.
- Der Motor begrenzt die Ausgangsgeschwindigkeit und die Verschiebung pro Frame (Abschnitt 15.4). Eine angegebene Position ist der Kandidat, andernfalls aktuelle Position plus Geschwindigkeit. Das Anfordern einer Detonation ist ein Schlag gegen den Kandidaten, aber das Verlassen der Karte hat Vorrang: Das Projektil wird entfernt, ohne zu detonieren, wie es von Natur aus der Fall ist. Kollision überprüft nur den Kandidatenpunkt, nicht das Segment dazu.
- Jedes Projektil verfügt über 16 Byte gespeicherter und gehashter Moduldaten (`Data0` bei Byte 0..7 und `Data1` bei 8..15, jeweils ein Little-Endian `i64`). Entscheidungsbearbeiter können `set` nicht aufrufen. `ProjectileFrame` schreibt Moduldaten über `ProjectileStep` zurück und behält dabei den schreibgeschützten Handlervertrag bei.
- Um am Detonationspunkt zu teilen, verwenden Sie die Koordinaten im `Detonated`-Datensatz ([appendix 4.3](0001-wasm-extension-modules-api.md#43-new-delivered-events)). Die Modulaktion verwendet `CreateProjectile` mit absoluten Startkoordinaten in `ProjectileSpec`, um dort neue Projektile zu spawnen. Das ursprüngliche Projektil in der Aufzeichnung ist bereits verschwunden.

**Salven.** Hängen Sie eine Modulaktion an das Ereignis `Fire` der Waffe an und verwenden Sie `CreateProjectile` für jedes zusätzliche Projektil mit eigenem Typ, eigenen Moduldaten und Startversatz. Eindeutige benutzerdefinierte Pfade erfordern das zukünftige Ereignis `Launch`. Bis dahin folgt jeder seiner natürlichen Flugbahn in Richtung seines eigenen Ziels. Die Aktion liest den Schützen, das Ziel und das native Projektil aus dem Ereignis (SDK-Felder `shooter`, `target`, `projectile`). Der native Schuss wird während der Einheitenaktualisierung gestartet, während Modulschüsse in der Modulphase gestartet werden. Sie liegen genau einen Vormarsch zurück und starten von der Position des Schützen zu diesem Zeitpunkt.

**Decidable `Fire`** vermeidet diese Verzögerung. Das Ergebnis ist ein Schussplan: eine Liste der im Ergebnisbereich zu spawnenden Projektile, jeweils mit Typ, Waffe, Ziel, Moduldaten und Startoffset (Anhang `ProjectileSpec`). Der Ergebnisslot enthält die Anzahl der Einträge.

- Die Engine erzeugt die aufgelisteten Projektile in dem Moment, in dem der native Schuss abgefeuert würde, und lässt das native Projektil weg. Ein gehandhabter leerer Plan löst nichts aus. Bei einer unbehandelten Entscheidung bleibt das vorherige Ergebnis erhalten, beginnend mit dem nativen Schuss am ersten Link.
- Alle anderen nativen Feuereffekte treten normal auf: Feuerrate-Timer, Munitionsverbrauch und -nachladen, Salvenzähler, Sound, Mündungsanimation, Rückstoß und feuerbezogenes Enttarnen oder Enthüllen.
- Geplante Projektile lösen `ProjectileIncoming` und das `AttackedBy` des Ziels aus, wie es bei einheimischen Projektilen der Fall ist. Das übermittelte Ereignis `Fire` tritt immer noch auf, wenn `projectile` gleich 0 ist.
- Entscheiden sowohl Mod als auch Map über die Aufnahme, erhält die Map den Plan des Mods und darf diesen behalten, bearbeiten oder ersetzen.

### 10. Client-Module <a id="10-client-modules"></a>

Nach dem Erstellen des UI-Baums und dem Lesen des INI-Layouts ruft die Engine die Startfunktion des Clients auf. Jeder Render-Frame liefert Ereignisse, bevor die Render-Funktion aufgerufen wird. Siehe [client exports](0001-wasm-extension-modules-api.md#22-exports).

**UI-Baum.** Die Engine besitzt die Knoten, legt sie an und zeichnet sie. Module finden Knoten anhand des Teilenamens im aktiven Layout (dem Abschnittsnamen ohne Layout-Präfix, d. h. dem Namen in `Parts=`), erstellen oder entfernen Knoten und aktualisieren Eigenschaften. Die Engine stapelt Änderungen pro Renderframe.

**Knotenbesitz.** Jeder Knoten zeichnet seine Quelle auf: Engine- und Mod-INI-Layout, Mod-Modul, Karten-INI-Layout oder Kartenmodul.

- Das Mod-Client-Modul kann jeden Knoten lesen, schreiben und entfernen, um die Match-Benutzeroberfläche zu ersetzen oder neu anzuordnen.
- Mit `MapUI=overlay` kann das Karten-Client-Modul jeden Knoten finden und lesen, aber nur die Knoten der Karte schreiben und entfernen. Andere Schreib- und Löschvorgänge geben `Refused` zurück. Seine neuen Knoten der obersten Ebene werden über der Match-Benutzeroberfläche im Overlay angezeigt.
- `MapUI=full` erteilt dem Kartenmodul die gleichen Berechtigungen wie dem Mod-Modul. `MapUI=no` überspringt das Laden von `ui.wasm` der Karte und zeigt einen Lobby-Hinweis an.

Die Autoren liefern zwei Teile:

- **Statische Layouts** verwenden INI ohne Vorkompilierung und eine vollständig statische Benutzeroberfläche erfordert kein Modul. Mods verwenden [`veraui.ini`](../interface-layout.md) mit den vorhandenen Standort-, Seitenauswahl-, Spieler-Overlay- und Vergleichsregeln. Module dürfen nicht davon ausgehen, dass ein Teil existiert. Eine Karte schreibt `[VeraUI]` (`Parts=` listet Teile der obersten Ebene auf) und `[VeraUI.<part>]` (Schlüssel wie für hinzugefügte `veraui.ini` Teile) in ihre eigene Datei. Es ist für alle Seiten gleich, fügt nur Teile hinzu, die der Karte gehören, und fügt Teile der obersten Ebene in die Überlagerung ein. `MapUI=no` ignoriert diese Abschnitte. `MapUI=full` erweitert nur die Kartenmodulberechtigungen und lässt nicht zu, dass Karten-INI das Mod-Layout ersetzt. Spielerlayouts verändern keine Kartenteile.
  - Beide fügen die Typen `Image`, `Bar` und `List` hinzu. Ein `Button` kann nur `Label` oder `Art` ohne `Command` haben (wodurch nur `Click` erzeugt wird). `Text` kann `Label` anstelle von `Value` verwenden. Zeilen und Spalten werden in Version 1 nicht verschachtelt.
  - Bei der Suche nach Namen wird zuerst die eigene Quelle des Moduls durchsucht, dann Engine, Mod und Map, wobei die erste innerhalb einer Gruppe erstellte verwendet wird.
- **Dynamisches Verhalten** verwendet Modulcode, um Knoten nach Namen zu finden und zu aktualisieren oder neue Knoten zu erstellen.

Siehe [client nodes](0001-wasm-extension-modules-api.md#710-client-nodes) für INI-Knotenarten, Layoutschlüssel und beschreibbare Eigenschaften. TypeScript-Module können intern Bibliotheken im React- oder JSX-Stil verwenden.

**Andere Client-Funktionen.**

- Version 1 verfügt über keine Anzeige pro Objekt (`Decoration`) oder Kartenmarkierungen (`MapMarker`), die späteren Nebenversionen überlassen bleiben. Gameplay-Eigenschaften wie Cloaking gehören zu den Simulationsmodulen.
- Lokale Aktionen (`client_action`) spielen Töne und EVA-Stimmen ab, bewegen die Kamera, wählen lokal aus, blinken ein Objekt, zeigen eine Nachricht an oder registrieren einen Hotkey. Kamera-, Cursor- und lokale Einstellungen sind ebenfalls kundeneigene Referenzen. `Camera.cell()` liest die Kamerazelle und `Camera.jumpTo(cell)` springt zu einer Zelle. Lepton-Präzisionskamera-Schreibvorgänge werden für später aufgehoben. Die lokalen Einstellungen der Version 1 sind die schreibgeschützten Einstellungen `Viewer` und `IsSpectator`. Module können keine anderen Player-Einstellungen lesen oder schreiben.
- Klicks auf anklickbare Knoten erreichen die Karte nicht. Kartenklicks erreichen das Modul als `MapClick` Client-Ereignisse und normalerweise auch das Spiel. Wenn Sie `CaptureMapClick` des Cursors auf 1 setzen, werden Kartenklicks ausschließlich an das Modul gesendet. Spiel-Hotkeys haben Vorrang vor widersprüchlichen Modul-Hotkeys. Der Client kann die Bildschirmposition des Cursors und die Zelle darunter ablesen (Anhang 7.10).
- Einheitenauswahl und Tastenklicks sind Client-Ereignisse. Um das Spiel zu ändern, senden Sie eine Nachricht an `on_message` des Simulationsmoduls, um den Mehrspielermodus und die Wiedergabeen konsistent zu halten.
- Client-Module können über `client_send_order` Standard-Spielerbefehle (Bewegen, Angreifen, Bereitstellen, Bauen usw.) erteilen. Die Engine validiert diese wie alle Spielereingaben. Simulationsmodule verwenden dieselbe Befehlstabelle für Computerhäuser (Abschnitt 6g) und geben den Einheiten jedes Hauses Missionen (`SetMission`). Nachrichten enthalten benutzerdefinierte Logik.
- Auf Bilder, Animationen und Modelle wird unabhängig vom Dateiformat namentlich verwiesen, sodass zukünftige Asset-Formate (ein separater RFC) ohne API-Änderungen möglich sind.
- `client_log` schreibt auf die In-Game-Konsole.
- Vom Spieler installierte UI-Module werden zurückgestellt. Der Mod oder Raum kann sie verbieten.

**Kartentext.** Version 1 fügt kein Übersetzungsformat für Karten hinzu und verwendet CSF in den mit der Karte verteilten Dateien: eine Sprache pro Karte, gemäß den bestehenden CSF-Regeln (`ra2md.csf` ersetzt die gesamte Tabelle, additive Tabellen erfordern Ares). Eine eigenständige Kartendatei kann keine Zeichenfolgentabelle enthalten und verwendet vorhandene CSF-Einträge oder Literaltext. Die Simulation übergibt nur Beschriftungen und sucht niemals nach CSF oder Übersetzungen, sodass die Sprachdateien der Spieler keinen Einfluss auf die Simulationsergebnisse haben.

**Speicher.** Jeder Mod und jede Karte verfügt über einen eigenen kontingentbegrenzten lokalen Schlüssel-/Wertspeicher für Einstellungen, Erfolge und Fortschritte, die nur lokal angezeigt werden (es handelt sich nicht um eine Kampagnenübertragung, es wird kein Rollback mit Ergebnissen, Neustarts oder Ladevorgängen durchgeführt, und Abschnitt 6e deckt den missionsübergreifenden Status ab), (`client_storage_read`, `client_storage_write`).

- Der Store eines Mods wird durch seinen `[Mod] Name` verschlüsselt. Der Speicher einer Karte wird durch ihre Speicher-ID (`[VeraWasm] StorageId=`, standardmäßig durch den Kartendateinamen) gekennzeichnet. Bearbeitete Karten behalten den Speicher, wenn die ID gleich bleibt.
- Ein Karten-Client-Modul nutzt den Speicher der Karte auch unter einem Mod. Eine heruntergeladene Karte kann keine Mod-Daten lesen oder ändern.
- Nur Clientmodule greifen auf den Speicher zu. Daten, die eine Übereinstimmung beeinflussen, gelangen per Nachricht in die Simulation und werden Teil des Befehlsstroms.
- Schlüssel sind 1 bis 64 ASCII-Bytes. Ein einzelner Wert ist maximal 16 KiB groß. Jeder Mod oder jede Map erhält höchstens 256 Schlüssel und insgesamt 256 KiB, einschließlich Schlüssel und Werte. Ein Schreibvorgang mit Überschreitung des Grenzwerts gibt `Refused` zurück und lässt den Speicher unverändert. Durch das Schreiben eines Werts der Länge Null wird der Schlüssel gelöscht. Die Beschränkungen werden je nach API-Hauptversion festgelegt (Abschnitt 12).

**Benachrichtigungen** gelangen vom Simulationsmodul zu den Clients.

- Lösen Sie einen Namen einmal in eine ID auf. Für Benachrichtigungsnamen gibt `lookup` den 32-Bit-FNV-1a-Hash des UTF-8-Namens nach ASCII-Kleinbuchstaben zurück (nur `A` bis `Z` falten). Dies ist bei jeder Maschine und auf beiden Seiten identisch. Ein Namens-Hashing auf −1 wird zum Zeitpunkt des Ladens abgelehnt (Abschnitt 3, Schritt 7).
- Simulationsmodule deklarieren die von ihnen gesendeten Benachrichtigungsnamen. Zur Erstellungszeit schreibt das SDK die konfigurierte Liste des Modulprojekts in den benutzerdefinierten `vera.notify` Wasm-Abschnitt (die Konfiguration ist SDK-Dokumentation, außerhalb der Engine-API). Clientmodule deklarieren keine Namen. Ein deklarierter Name darf keinen Client-Empfänger haben.
- `lookup` gibt `(−1, NotFound)` für einen Namen zurück, den das Simulationsmodul nicht deklariert hat, oder auf dem Client für einen Namen, für den kein Simulationsmodul in dieser Übereinstimmung deklariert wurde. Die Engine behält die Tabelle der deklarierten Namen bei, sodass ein Client keinen nicht deklarierten Namen per Hash zuordnen kann. Kollisionsprüfungen beim Laden (Abschnitt 3, Schritt 7) stellen sicher, dass jeder deklarierte Name eine ID hat.
- `send_notify(to, id, ptr, len)` spricht den Kunden des Spielers von Haus `to` an. Zero zielt auf jeden Observer-Client ab. Jedes Client-Modul empfängt dort ein `Notify`-Ereignis mit ID, Daten und sendendem Modul-Ursprung. Wiedergabeszuschauer erhalten die Benachrichtigungen für die Perspektive ihres gewählten Spielers oder Beobachters. Die Benachrichtigungsgröße und die Anzahl pro Frame sind begrenzt (Abschnitt 15.4). Ein Überschuss ergibt `Refused` von `send_notify`.
- Nachrichten von Observer-Clients werden abgelehnt.

**Client liest** (`client_get`, `client_get_many`, `client_find`, `client_var_get`) zeigt nur das an, was die Benutzeroberfläche des lokalen Players anzeigen kann. Benachrichtigungen enthalten weitere Informationen. Die Eigenschaftentabellen geben den Zugriff in ihrer Clientspalte an.

- Das Haus und die Objekte des Spielers (einschließlich Superwaffen) enthalten Einträge mit den Markierungen „Alle“, „Eigene“ und „Gesehen“. Mit „sim“ und „team“ gekennzeichnete Eigenschaften sowie Modifikatorobjekte dienen nur der Simulation.
- Andere Häuser, darunter auch Verbündete, geben nur öffentliche Informationen preis (Name, Land, Seite, Allianzen, besiegte und menschliche Flaggen). Geld, Macht, Gebäude, Produktion, Technologielevel, Superwaffen und Statistiken werden ausgeblendet.
- Derzeit sichtbare Objekte im Besitz anderer Häuser geben Auskunft über Typ, Position, Besitzer, Zustand sowie sichtbare Tönung und Laserspuren. Passagiere, Ziel, Mission, Rang, Munition, Modifikatoren und die wahre getarnte Identität werden verborgen. Ein getarnter Feind ist sein offensichtlicher Typ und Besitzer.
- Es gibt keine Objekte unter dem Leichentuch und unsichtbare Fremdkörper unter dem Nebel. Die Engine behält keine zuletzt gesehene Kopie. Getarnte Feinde sind nicht vorhanden, sofern sie nicht entdeckt werden. Der Typ und die Höhe des Zellengeländes sind öffentlich, da die Kartendatei selbst öffentlich ist. Wegpunktnummern sind öffentlich. Andere Zelleigenschaften folgen den Sicht-, Betrachtungspunkt- oder Simulationseinschränkungen in Anhang 7.6.
- Variablen folgen ihrer Sichtbarkeit (Abschnitt 6e). Trigger und Tags dienen nur der Simulation. Aussichtspunktgrundstücke nutzen nur das Haus des lokalen Spielers.
- Beobachtermodule sehen die zulässige Ansicht des Beobachters, möglicherweise die gesamte Karte, wenn der Raum dies zulässt. Beobachter haben kein Haus. Eigene Hausanfragen haben nur dann eine Antwort, wenn der Raum dem Betrachter die Informationen zu diesem Haus anzeigt.
- Client-Schreibvorgänge sind auf kundeneigene Knoten, Kamera, Cursor und lokale Einstellungen beschränkt. Clients können den Simulationsstatus nicht schreiben, die Simulation liest niemals den Clientstatus und Clients haben keinen direkten Kanal untereinander.

**Kommunikation.** Die Bereitstellung der Simulation an den Kunden erfolgt lokal. Clients lesen sichtbare Zustände und Variablen und die Simulation sendet Benachrichtigungen mit `send_notify`. Der Client-zu-Simulations-Datenverkehr verwendet ausschließlich den Befehlsstream:

- `client_send_message(ptr, len)` fügt eine Nachricht in den Befehlsstream ein. Nach der Befehlsverzögerung erreicht es das `on_message` des Simulationsmoduls mit demselben Ursprung auf jedem Computer im selben Frame.
- `client_send_order(ptr, len)` sendet eine Standard-Spielerbestellung.
- Beide Eingaben sind nicht vertrauenswürdig. Die Simulation validiert Inhalte. Der Motor versorgt den Sender und Module können ihn nicht fälschen. Größe und Rate sind begrenzt (Abschnitt 15.4). Wiedergabeen zeichnen beides auf.

Ein kompletter Roundtrip: Der Spieler klickt auf eine Schaltfläche, die Benutzeroberfläche sendet eine Nachricht, die Simulation validiert sie und schreibt eine Hausvariable, und die Benutzeroberfläche liest die Variable, um die Schaltfläche zu aktualisieren.

```ts
// ui.wasm — TypeScript (AssemblyScript-compatible)
import { ReinforcementsBought } from "./generated/vars";
const BUY_MESSAGE = new Uint8Array(1);           // Message type 1: purchase.
BUY_MESSAGE[0] = 1;
let buy: Node = 0;

onStart((): void => {
  buy = Ui.find("BuyReinforcements");            // A button from veraui.ini.
  Node.setClickable(buy, true);
});
onClientEvent(ClientEvent.Click, (e: ClickEvent): void => {
  if (e.node == buy) Client.sendMessage(BUY_MESSAGE);   // client_send_message
});
onRender((dt: f32, alpha: f32): void => {
  const me = Client.viewer();                                   // NO_HANDLE for observers.
  if (me == NO_HANDLE) { Node.setVisible(buy, false); return; } // Observers have no house. Scope 0 (global) is invalid for a house variable.
  Node.setVisible(buy, ReinforcementsBought.get(me) == 0);      // client_var_get permits private variables of the player's own house.
});
```

```ts
// rules.wasm — TypeScript (AssemblyScript-compatible)
import { ReinforcementsBought } from "./generated/vars";
const HTNK = Rules.technoType("HTNK");

onMessage((sender: House, data: Uint8Array): void => {
  if (data.length != 1 || data[0] != 1) return;                         // Validate all untrusted message contents.
  if (HTNK == NO_HANDLE) return;
  if (ReinforcementsBought.get(sender) != 0 || House.money(sender) < 2000) return;
  const tank = Action.createObject(Waypoint.cell(3), HTNK, sender);     // Occupied cell: NO_HANDLE (Refused).
  if (tank == NO_HANDLE) return;                                        // Charge only on successful creation.
  Action.addMoney(sender, -2000);
  ReinforcementsBought.set(sender, 1);                                  // Visible on the client's next read.
});
```

### 11. Mehrspieler <a id="11-multiplayer"></a>

- Eingebettete Module bewegen sich mit der Karte. Mod-Module werden in die Prüfung vorhandener Mod-Dateien einbezogen.
- Die Lobby vergleicht Modul-Hashes und erforderliche API-Versionen und liest jedes `[VeraWasm] Api=`, bevor Module geladen werden. Eine Karte oder Mod, die eine API benötigt, die im Spiel des Raums nicht verfügbar ist, kann nicht ausgewählt werden. Offline wird eine inkompatible Speicherung oder Wiedergabe abgelehnt. Jede Ablehnung identifiziert die erforderliche Version.
- Mod-`[VeraWasm]`-Schlüssel befinden sich in `rulesmd.ini` und sind im Mod-Digest enthalten, den jeder Spieler vergleicht. In `mod.ini` gehen keine Modulschlüssel ein, was im Digest ausgeschlossen ist.
- Die Engine liefert den fälschungssicheren Absender jeder Nachricht. Nachrichtengröße und Anzahl pro Frame sind begrenzt.
- Nur der Zielspieler oder Beobachter erhalten eine Benachrichtigung. Der Autor ist für seine Bytes verantwortlich, die die Engine nicht filtern kann.
- Im Mehrspielermodus werden nur Befehle ausgetauscht. Durch das erneute Verbinden von Spielern wird das gesamte Spiel von Anfang an neu simuliert, einschließlich der Module. Modulnachrichten sind Befehle und erfordern keine zusätzliche Übertragung. Die Modularbeit pro Frame verlangsamt auch das Aufholen. Benachrichtigungen werden ausgesetzt und Clientmodule werden während der Aufholphase nicht ausgeführt. Anschließend erhalten sie ein `client_on_start`.
- Speichert und spielt die aufgezeichnete Spielversion, Modul-Hashes und API-Version ab. Eine Nichtübereinstimmung mit dem installierten Mod oder der installierten Karte lehnt das Speichern oder Wiederholen ab und identifiziert die Module. Ältere Versionen lehnen Speicherungen und Wiedergaben neuerer Versionen mit einer Meldung ab.
- Räume erfordern für alle Spieler die gleiche Spielversion. Räume mit gemischter Version können nicht gestartet werden.
- Offline können ältere Vormodulversionen eine Modulzuordnung ohne ihre Module ausführen. Sie ignorieren `[VeraWasm*]` Abschnitte und Modul-Trigger-Aktionen bewirken nichts. Bereits veröffentlichte Builds können nicht geändert werden, es handelt sich also um eine dokumentierte Legacy-Einschränkung. Für nachfolgende Builds fügt die Veröffentlichung unmittelbar vor der Modulunterstützung einen Kartenschlüssel `[Basic] VeraMinVersion=` (Name vorläufig) hinzu, der Karten, die eine neuere Version erfordern, mit einer Namensmeldung ablehnt. Modulzuordnungen legen diesen Schlüssel fest.
- Aktualisieren Sie [Networking](../Networking.md), um veröffentlichte Spiele, Räume mit gemischten Versionen und Rollbacks abzudecken.

### 12. Versionen und ABI <a id="12-versions-and-abi"></a>

- Eine WIT-Syntax-Schnittstellendefinition und maschinenlesbare Tabellen (Ereignisarten, Aktionsarten, Eigenschaften, Namensarten, Knotenarten und andere Aufzählungen) sind die einzige API-Quelle. Projektgeneratoren erstellen Rust- und TypeScript-SDK-Wrapper, Referenzdokumente und Kompatibilitätsprüfungen. Andere Bindungen verwenden dieselben Tabellen. WIT beschreibt die Schnittstelle. Module verwenden nicht das kanonische ABI des Komponentenmodells.
- Die Binärschnittstelle ist ein Kernmodul-ABI: Kern-Wasm-Importe und -Exporte, `i64` Referenzen und Werte, `i32` IDs, Zeiger plus Länge für Zeichenfolgen, Bytes und Puffer sowie vom Host in Modulpuffer geschriebene Stapelergebnisse. Host-Importe geben höchstens einen Wert zurück: Ein Aufruf, der einen Wert liefert, gibt seinen Status zurück und der Host schreibt den Wert über Out-Zeiger in den Modulspeicher, da stabiles Rust und AssemblyScript keine Funktionen mit mehreren Werten importieren können. Module können intern weiterhin mehrere Rückgabewerte verwenden (Abschnitt 3). Anhangsignaturen geben Werte, Status und Paginierungspositionen an.
- Importe und Exporte für beide Schnittstellen ([appendix 1](0001-wasm-extension-modules-api.md#1-simulation-abi) und [appendix 2](0001-wasm-extension-modules-api.md#2-client-abi)) einfrieren. Ereignisarten, Aktionsarten, Eigenschaften, Namensarten, Suchbereiche, Knotenarten, Clientereignis- und Aktionsarten sowie alle anderen Aufzählungen sind reine Anhängetabellen, die in Nebenversionen erweitert wurden. `has_kind` ermöglicht den Rückgriff auf ältere Engines, bei denen ein Eintrag fehlt.
- Eine zukünftige Hauptversion könnte einen Komponentenmodell-Adapter über dem Kern-ABI legen. Bestehende Module verwenden unverändert weiterhin die Kern-ABI.
- Versionierte Pakete sind `vera:sim@1` und `vera:client@1`. Versionsnummern bestehen aus Haupt- und Nebenkomponenten. Neue Hauptversionen sind nicht kompatibel und jede veröffentlichte Hauptversion bleibt über einen Adapter dauerhaft verfügbar. Kleinere Veröffentlichungen sind additiv. Importe deklarieren das erforderliche Hauptfach und das erforderliche Nebenfach über den Modulnamen `vera:sim@<major>.<minor>` oder `vera:client@<major>.<minor>`. Die Karte oder Mod deklariert dieselbe Version in `[VeraWasm] Api=`. Beide Schnittstellen teilen sich eine Version und ein gemeinsames Release, sodass ein `Api=` beides abdeckt. Die Lobby prüft das Spiel jedes Spielers. Die Ladezeitvalidierung prüft Importe dagegen (Abschnitt 3).
- Instabile Schnittstellen sind unter `vera:unstable/*` verfügbar, erfordern eine ausdrückliche Zustimmung und können ohne Vorankündigung geändert werden. Diese und `0.x` Vorschauen liegen außerhalb der Garantie für veröffentlichte Versionen. Sie haben keinen permanenten Adapter und Module, die sie verwenden, laufen nur auf der Version, für die sie erstellt wurden.
- Jede veröffentlichte Version bleibt verfügbar. Ein dünner Adapter umschließt die aktuelle Implementierung für ältere Module. Es wird ihnen niemals ein undefinierter Wert übergeben. Es unterdrückt Ereignisse, die in ihrer Tabelle fehlen, verbirgt neuere Eigenschaften und ordnet neuere Status- oder Enum-Werte den in ihrer Version definierten Werten zu, entsprechend den Zuordnungen in der Schnittstellendefinition.
- CI erstellt und führt Kompatibilitätsfälle für jede veröffentlichte Version aus Rust SDK-Quellen im Repository aus. Es werden keine Wasm-Binärdateien festgeschrieben. Mit jeder Veröffentlichung werden Fälle hinzugefügt.
- Messeinheiten, Hostfunktionskosten, Standardbudgets und Limits werden pro Hauptversion festgelegt (Abschnitt 4).
- Funktionen und Einträge können mit Autorenwarnungen veraltet sein. Sie werden niemals aus einer veröffentlichten Version entfernt.
- Freigegebene Funktionen, Eigenschaften und Tabelleneinträge behalten ihre Einheiten und Bedeutung. Änderungen erfordern einen neuen Eintrag oder eine neue Version.
- `vera.actions`, `vera.notify`, `vera.vars` und `vera.delivery` (Liefergebietsangabe) verwenden beginnend mit einer Formatversion [fixed custom section layouts](0001-wasm-extension-modules-api.md#custom-sections). Namen sind UTF-8, beschränkt auf ASCII, wobei die Groß-/Kleinschreibung nur bei ASCII erfolgt.
- Modulaktionen und Entscheidungshandler verwenden vom Modul ausgewählte 32-Bit-Dispatch-Schlüssel in Triggerdefinitionen. Ereignisdatensätze enthalten den Schlüssel und die vom SDK generierten `on_events`- und `on_decide`-Versanddaten darauf. Handler benötigen keine einzelnen Wasm-Exporte. `vera.actions` ordnet Namen Schlüsseln zu. Nur Handler, auf die über INI oder Maps verwiesen wird, benötigen Namen. Schlüssel sind lokal für das Modul. Ursprungsübergreifende Namen werden nur in INI aufgelöst (Abschnitt 2).

### 13. Werkzeuge <a id="13-tooling"></a>

| Brauchen | Bereitstellung |
| --- | --- |
| Erste Schritte | TypeScript- und Rust-Vorlagen für `rules.wasm` und `ui.wasm`; ein Beispiel-Mod pro Sprache |
| Größe | Kleine Release-Builds im SDK, Größenhinweise pro Sprache, Beschränkungen für die Karteneinbettung |
| Karten | `asset` Befehle zum Einbetten, Extrahieren und Validieren von Modulen |
| Iteration | Der SDK-Überwachungsmodus wird beim Speichern neu erstellt. Im Offline-Entwicklermodus überwacht und lädt das Spiel `.wasm`-Dateien neu und setzt dabei den Modulstatus zurück. |
| Fehler | Zeigen Sie den fehlgeschlagenen Export und den Fehler im Spiel an. Das SDK übergibt Fehlerdetails und Quellort an die Engine. Wenn ein Modul Debug-Informationen enthält, zeigt der Stack-Trace eines Traps die Quelldatei und -zeile an. |
| Debuggen | Im Entwicklermodus (nur offline, Desktop): Wasm-Core-Dumps auf Trap; Haltepunkte, Single-Stepping, Überprüfen lokaler Variablen und des Aufrufstapels sowie Beobachten von Schreibvorgängen in den Modulspeicher; Sampling-Profile pro Funktion, geschrieben als Dateien, die Firefox Profiler öffnet. Die Debug-Instrumentierung ändert die Anzahl der Vorgänge nicht. |
| Kosten | Overlay pro Modul und Frame: Operationen und Engine-Arbeit in ihrem Namen (Umfragen, Hashing), Auslöserlieferungen, Entscheidungsanfragen und -überspringungen, Rückstand in der Warteschlange und verwendeter Speicher (`memory.size`). Warnung bei `bindAllTypes` Triggern. |
| Dokumentation | Referenz generiert aus der Schnittstelle und Tabellen, aufgabenbasierte Tutorials |
| Karteneditor | FinalAlert2-Datendateieinträge für neue Ereignisse und Aktionen |
| Testen | Führen Sie Modulzuordnungen kopflos aus und bestätigen Sie die Ergebnisse mit dem vorhandenen Headless-Szenario-Runner |

### 14. Projektvertrag <a id="14-project-contract"></a>

- Unterstützung für Erweiterungsmodule ist in jedem Build enthalten. Es unterscheidet sich von den Browser-Build-Funktionen `wasm`, `wasm-net` und `wasm-threads`. Aktivieren Sie es zur Laufzeit, wenn ein Mod oder eine Map ein Modul bereitstellt oder einen beliebigen Erweiterungsschlüssel verwendet (`Vera.Tags`, Filter, atomare INI-Aktionen, `[VeraWasm]`). Schieben Sie das Gameplay niemals hinter ein Build-Feature. Durch das Aktivieren von Modulen wird der Modifikatorbesitzer aktiviert (Abschnitt 6c).
- Wählen Sie die Wasm-Laufzeit pro Plattform, hinter Plattform-Build-Funktionen, wie im Projektvertrag zulässig. Desktop verwendet eine native Engine. Browser verwendet vorläufig einen eingebetteten Interpreter (offene Frage 1). Die Simulation greift über dieselbe Schnittstelle darauf zu, sodass `vera20k-core` und `sim/` für Browser erstellbar bleiben.
- Jeder Modulaufruf greift über seinen vorhandenen Eigentümer auf den Status zu. Eigenschaften, Modifikatoren und Variablen haben jeweils einen Eigentümer. Die API führt keinen konkurrierenden Zustand ein.
- Dokumentieren Sie die Funktion für Modder unter `docs/`. Update `docs/modding.md`, das Mods derzeit als Daten beschreibt und besagt, dass VERA20k ihre Programme nicht ausführt. Erklären Sie, dass Module in einer Sandbox ohne Datei- oder Netzwerkzugriff ausgeführt werden und Simulationsmodule auch keinen Taktzugriff haben. Das Mods-Menü und die Map-Liste müssen Mods und Maps identifizieren, die Module enthalten.
- Melden Sie Modulfehler sowohl im Spiel als auch in Protokollen.

### 15. Leistung <a id="15-performance"></a>

Verwenden Sie 20.000 Einheiten und 30 Häuser als Leistungsbasislinie ([simulation thread budget](../sim-thread.md)). Hot Paths verwenden IDs oder Referenzen, die während der Initialisierung zwischengespeichert werden. Reservieren Sie Namen für die Initialisierung und seltene Regeländerungen. Batch-Lesevorgänge, Paginierung und Ereigniszustellung nutzen Modulpuffer. Suchen belegen keinen Speicher und sortieren Kostenskalen mit Ergebnissen. Schreiben Sie Projektildaten pro Frame direkt in Modulergebnisbereiche. Das SDK liest Ereignisse vor Ort, ohne Wrapper pro Objekt oder pro Ereignis zuzuweisen.

#### 15.1 Umsetzungsvoraussetzungen <a id="151-implementation-requirements"></a>

Überprüfen Sie jedes der folgenden Punkte als Akzeptanzkriterium für die Implementierung.

1. **Kein Modulaufwand bei Abwesenheit.** Jeder Veranstaltungsort und jeder Entscheidungspunkt überprüft zuerst eine Flagge. Wenn es gelöscht ist, wird keine Nutzlast erstellt und kein weiterer Modulcode ausgeführt. Jedes gebundene Objekt und jedes Objekt, das ein Tag mit einem Modultrigger erhält, setzt sein eigenes Flag (Abschnitt 7). Behalten Sie diese Flags in einer Seitenspalte im Entitätsspeicher, damit die Prüfung das Objekt nicht lädt. Typ-, Waffen-, Sprengkopf- und Projektiltyp-Bindungsflaggen leben in veränderlichen Simulationstabellen. Regeldaten sind während eines Abgleichs schreibgeschützt, während sich Typbindungen ändern können.
2. **Effektive Werte bei Änderung zwischenspeichern.** Durch das Hinzufügen, Entfernen oder Ablaufen eines Modifikators wird die betroffene effektive Eigenschaft neu berechnet und auf der Entität zwischengespeichert. Hot-Loops (Bewegung, Schussberechtigung und Zielwertung) lesen nur diesen Cache, ohne Seitentabellensuche oder Modifikatorzusammensetzung. Eine unveränderte Eigenschaft liest ihren Basiswert. Speichern Sie absolute Ablaufrahmen und Bucket-Modifikatoren nach Ablauf. Die Kosten pro Frame skalieren nur mit Modifikatoren, die in diesem Frame ablaufen. Leiten Sie `Remaining` vom Ablauf ab. Dies entspricht vorhandenen Engine-Multiplikatorebenen.
3. **Verwenden Sie Phobos-Lesestufen, Operationsreihenfolge und Rundung für äquivalente Modifikatoren** (Abschnitt 6c), mit Q16.16-Präzision. Gemeinsamer Code ist in jedem Build enthalten. Laufzeitschalter aktivieren Phobos-Tasten oder Modulmodifikatoren unabhängig voneinander. Keine Build-Funktion grenzt sie ein (Abschnitt 14).
4. **Entscheiden Sie nur beim Commit.** Rufen Sie entscheidbare Ereignisse synchron in der Commit-Befehl der deterministischen Engine auf. Spekulative oder parallele Vorberechnungen (Zielerfassungsvorschauen, Wegfindungsstapel, Verfolgungsbewertung) können ihre Ergebnisse verwerfen und geben niemals Aufrufe aus. `count` ist immer 1 (Abschnitt 6f). Ausgelieferte Ereignisse treten ebenfalls bei Ergebnis-Commits auf und niemals während der spekulativen Berechnung (Abschnitt 5).
5. **Zufälligkeit des Entscheidungshandlers** verwendet einen von der Anfrage abgeleiteten Unterstrom (Schlüssel in Abschnitt 4), sodass die Anzahl der Entscheidungsaufrufe niemals den Hauptstrom des Moduls ändert (Abschnitt 4). Ein Handler kann seinen eigenen Modulspeicher schreiben, da Aufrufe beim Festschreiben in deterministischer Befehl erfolgen.
6. **`ProjectileFrame`** (zukünftige Stufe) läuft in der Projektilvorschubschleife des Motors in der Befehl des Motors, kurz bevor sich das Projektil bewegt (Abschnitt 9). Eine gesonderte Vorförderungsphase gibt es nicht.
7. **Modulspeicher-Hashing.** Hasht nur den bisher gewachsenen Speicher (`memory.size`). Durch die Seiten rotieren, 1/15 jedes Frames hashen und mit zwischengespeicherten Digests von anderen Seiten kombinieren. Die Seitenanzahl geht in den Digest ein, und neue Seiten erhalten den Digest 0, bis sie an die Reihe kommen, anstatt in dem Frame, in dem sie erscheinen, zusammengehasht zu werden, sodass es keine Spitze gibt. Der Digest funktioniert mit Wörtern und bleibt bei der Speichergrenze innerhalb des Ziels von Abschnitt 15.4.
   - Der **rotierende Hash** dient zur Überprüfung der Multiplayer-Synchronisierung und zur regelmäßigen Aufzeichnung von Status-Hashes während eines Spiels. Es garantiert nur, dass ein Seitenunterschied, der bis zum nächsten Umblättern dieser Seite bestehen bleibt, innerhalb von 15 Frames nach dem Schreiben sichtbar wird, mit Ausnahme von Digest-Kollisionen. Ein Unterschied, der zwischen Schecks erscheint und verschwindet, einschließlich eines mit der eigenen Periode der Rotation, wird möglicherweise nie gesehen.
   - Der **vollständige Hash** wird bei Bedarf berechnet. Es liest den gesamten aktuellen Modulspeicher erneut, ohne zwischengespeicherte Digests zu verwenden oder zu aktualisieren, und deckt ansonsten ab, was der Status-Hash abdeckt. Speicher-/Ladeäquivalenz, plattformübergreifende Konsistenz und Wiedergabeendpunktprüfungen müssen es verwenden. Um den ersten divergenten Frame zu lokalisieren, wiederholen Sie ihn auf jedem Computer und berechnen Sie ihn für jeden Frame.
   - **Speichert** Speichermodulbytes, Seitenanzahl, Seiten ungleich Null in aufsteigender Seitenreihenfolge (verkettet, DEFLATE-Ebene 1), Globals und die rotierenden Digests. Überprüfen Sie beim Laden zunächst die Seitenanzahl und die dekomprimierte Länge anhand der Grenzwerte. Rotierende Digests führen nur nach dem Laden Online-Überprüfungen durch, die einer kontinuierlichen Ausführung entsprechen, und sind kein Beweis dafür, dass der Speicher korrekt wiederhergestellt wurde. Speichern Sie den zusammengeführten Regeltext nicht erneut mit Modulen.
8. **Präsentations-Snapshots schließen den Modulstatus aus.** Kopien pro Frame zum Zeichnen schließen Modulinstanzen, linearen Speicher und Globals aus.
9. **Sparse-Instanzen und Seitentabellen.** Speichern Sie Variablen, Modifikatoren, Bindungen und Moduldaten pro Projektil in referenzindizierten Seitentabellen und Typbindungen in typindizierten Tabellen. Nur für Objekte und Typen zuweisen, die sie verwenden. Ordnen Sie den Triggerstatus pro Objekt nur dann zu, wenn er vom Standard abweicht (Abschnitt 7). Speichern und hashen Sie diese Tabellen. Aktualisieren Sie ihren Beitrag zur Synchronisierungsprüfung jedes Frames bei Schreibvorgängen inkrementell, ohne bei jedem Frame alle Einträge zu scannen.

10. **Engine-Arbeit im Namen von Modulen ist begrenzt.** Umfragen prüfen, ob sie fällig sind, bevor Inhaber erfasst werden, und Inhaber von Typbindungen kommen nicht aus dem Scannen jedes Objekts in jedem Frame. Bei der Suche werden Haus-, Typ- und Flächenindizes verwendet. Das Hinzufügen und Entfernen von Warteschlangeneinträgen, Bindungen und Modifikatoren wächst nie quadratisch mit den Gesamtzahlen. Diese Arbeit wird entweder dem Modul in Rechnung gestellt oder hat eine Obergrenze pro Frame, unabhängig von der Objektanzahl, und die Kostenüberlagerung zeigt dies.

#### 15.2 Harte Grenzen für Module <a id="152-hard-limits-on-modules"></a>

Hierbei handelt es sich um vorgeschlagene Standardwerte mit Werten in Abschnitt 15.4, die pro API-Major (Abschnitt 12) festgelegt werden, sobald Messungen sie bestätigen (offene Frage 7).

- **Betriebsbudget pro Frame.** Jedes Modul erhält ein Budget pro Frame, unabhängig von der Datensatzanzahl. Die langsamste Maschine stellt die Gleichschrittgeschwindigkeit ein, die Messung verlangsamt den Modulcode und Browser verwenden einen Interpreter. Bestimmen Sie das Budget für die langsamste unterstützte Plattform: Der Vorschlag sieht dort etwa 2 ms für den Betrieb vor. Verschieben Sie überschüssige Arbeit auf den nächsten Frame und lassen Sie die Datensätze in der Warteschlange (Abschnitt 5). Deaktivieren und melden Sie ein Modul, das die Rückstandsobergrenze nicht einhalten kann.
- **Speichergrenzen.** Kartenmodule: 16 MiB. Mod-Module: 32 MiB. In Version 1 nicht konfigurierbar. Die Engine weist dies bei der Instanziierung zu (Abschnitt 3).
- **Ereignisse durch Bindungsbereich auslösen.** Hochfrequente Ereignisse und entscheidbare Ereignisse, die auf Objekte oder Typen beschränkt sind, werden nur für entsprechende Bindungen ausgelöst. Globale Entscheidungen folgen der Ereignistabelle (Abschnitte 5 und 6a). Die Kostenüberlagerung warnt auf `bindAllTypes` (Abschnitt 13).
- **Abgeleitete Eigenschaften in Rechnung stellen.** Das besitzende Modul für die Auswertung abgeleiteter Eigenschaften wie `NearbyEnemyCount` und `TargetInRange` in einem Filter in Rechnung stellen (Abschnitt 6a). Die Immobilientabellen kennzeichnen kostspielige abgeleitete Immobilien.

Vorausgesetzt, dass für jeden Host-Aufruf im Voraus Arbeit geleistet wird und die Engine-Arbeit in seinem Namen begrenzt ist (15.1 Punkt 10), fällt ein schlecht geschriebenes Modul ins Hintertreffen oder wird deaktiviert, wenn ein einzelner Aufruf sein Limit überschreitet oder sein Rückstand überläuft. Es kann das Spiel nicht anhalten oder desynchronisieren.

#### 15.3 SDK-Standardwerte <a id="153-sdk-defaults"></a>

SDKs und Vorlagen ermöglichen eine Staffelung der regelmäßigen Arbeiten nach Objekt oder Haus. Verwenden Sie ein `get_many` für mehrere Objekte oder Eigenschaften. Verwenden Sie Filter für Bedingungen, die vor dem Einreihen in die Warteschlange überprüft werden können. Flächeneffekte nutzen langlebige Modifikatoren, die beim Eintritt hinzugefügt und beim Verlassen entfernt werden.

#### 15.4 Vorschauwerte <a id="154-preview-values"></a>

Dabei handelt es sich um Vorschau-Standardwerte, nicht um eingefrorene Werte. Mit „Messen“ gekennzeichnete Werte frieren bei Version 1 erst nach den Messungen in den offenen Fragen 7 und 17 ein.

| Artikel | Wert | Basis |
| --- | --- | --- |
| Rahmenbudget B | Mod 200.000. Standardmäßig 100.000 zuordnen, bis zu 200.000 vom Mod festgelegt. Ein konfigurierter Wert unter 20.000 lehnt die Übereinstimmung ab. | Maßnahme: Hostkosten zunächst kalibrieren |
| Entscheidungsbudget | B/2 pro Frame, höchstens 20.000 pro Anruf. `Defeat` separat B/4 pro Rahmen. | Messen |
| Einmalige Budgets | `vera_init`, `on_rules` und `on_scenario_start` jeweils 5.000.000. Höchstens 16.384 Schreibvorgänge pro `on_rules` Schicht. | Messen |
| Erinnerung | Karte 16 MiB, Mod 32 MiB | Maßnahme: Seitendigests ≤ 0,5 ms pro Frame am Limit |
| Modulgröße (dekomprimiert) | Mod 8 MiB. Ordnen Sie 2 MiB pro Modul zu. | Das Limit für die Kartenübertragung beträgt 8 MiB |
| Ladezeitform | 20.000 Funktionen. 1 MiB-Körper. 1.024 Einheimische pro Veranstaltung. 256 verschiedene Importe. 1.024 Exporte. 1.024 veränderliche Globale. 65.536 Tabelleneinträge. 10.000 Typen. 10.000 von jeder Segmentart. Jeweils 4.096 Einträge in `vera.actions` und `vera.vars`. | Messen Sie die schlechteste Kompilierungszeit |
| Aufrufstapel | 512 Level, 16.384 gewichtete Slots | Messen Sie die Stapel-Hochwassermarken pro Plattform |
| Lieferung | Maximal 16 pro Anruf im Liefergebiet. 2.048 pro Frame. Rückstand 32.768, Warteschlange 34.816. | Messen Sie Rekorde pro Frame im Kampf |
| Suche | Untersuchen Sie pro Anruf höchstens 16.384 Elemente und nicht mehr als die Hälfte des Budgets des anrufenden Rückrufs (mindestens eines) und geben Sie ein `next` ungleich Null zurück, wenn es nicht erledigt ist, auch wenn nichts übereinstimmt. Schlüssel, die keinen Gegenstand enthalten, wie z. B. Zellen außerhalb der Karte, werden ebenfalls aufgeladen und begrenzt. `.first()` folgt `next`. | Begrenzt die Arbeit eines Host-Aufrufs. Das Budget begrenzt den Rückruf immer noch, sodass Suchvorgänge, die länger als B sind, vom Modul über Frames hinweg ausgelagert werden. |
| Filterklauseln | 16 pro Ereignis und pro Abfrage | Jeweils 16 Byte im Layout |
| Auslöser | 1.024 pro Modul, einschließlich 16 Objektabfrageereignissen. 65.536 Bindungen. 16 Ereignisse und 32 Aktionen pro Trigger, 1.024 Bytes pro Aktionstext. | Messen |
| Abfrageintervall | Objektbereichsabfragen und `Timer` ≥ 15 Frames, global ≥ 1 Frame | Messen |
| Ketten | Tiefe 8. 1.024 pro Quelle und Bild. 4.096 ausstehend. | Maßnahme (offene Frage 17) |
| Modifikatoren | 64 Ebenen pro (Ursprung, Objekt, Eigenschaft). 65.536 pro Herkunft. | Speicher messen |
| Variablen | 262.144 nicht standardmäßige Werte pro Modul | Speichern und Hashing messen |
| Befehle | 256 und 4.096 Einheitseinträge pro Rahmen, 1.024 Einträge pro Befehl | Messen Sie den Befehlsschritt |
| Protokoll | 64 Zeilen pro Frame, 256 Bytes pro Zeile | Überschuss wird verworfen |
| Benachrichtigungen | 256 Bytes, 256 pro Frame | Maßnahme in Phase 2 |
| Nachrichten | 96 Byte. 2 pro Spieler, pro Quelle und Frame und 16 in allen 15 Frames. | Maßnahme in Phase 2 |
| Kunde | 100.000 Operationen und 1.024 Ereignisse pro Renderframe | Maßnahme in Phase 2 |
| Ergebnisbereiche | `Fire` 768 Bytes, `Launch` 416 Bytes, `ProjectileFrame` 56 Bytes, andere 0 | Aus Anhang-Layouts |
| Projektile | Obergrenzen für Geschwindigkeit und Verschiebung pro Frame | festlegen |

## Verfahren <a id="process"></a>

1. **Entwurf.** Dieses Dokument öffentlich diskutieren. Jede Revision erhöht die RFC-Version und aktualisiert das [revision history](#revision-history).
2. **Offene Fragen lösen.** Beantworten Sie die folgenden Fragen mit Wegwerfexperimenten und integrieren Sie hier Schlussfolgerungen.
3. **Akzeptanz.** Die Entwicklung beginnt, nachdem der Betreuer eine Version als akzeptiert markiert.
4. **Vorschau.** Geben Sie die API als `0.x` frei. Breaking Changes sind erlaubt und werden protokolliert. Vorschauen unterliegen nicht der Garantie für veröffentlichte Versionen (Absatz 12). Implementieren Sie mindestens eine echte Mission oder einen echten Spielmodus neu und laden Sie externe Modder ein, es auszuprobieren.
5. **Stabilisierung.** Freeze-Funktionen in `vera:sim@1` und `vera:client@1`. Tabellen enthalten nur Einträge, die im Anhang mit `v1` gekennzeichnet sind. Jeder muss implementiert sein, sich in jedem Build und auf jeder unterstützten Plattform gleich verhalten, wahrheitsgemäß von `has_kind` gemeldet werden und einen Kompatibilitätsfall haben. Andernfalls markieren Sie es als `later` für eine Nebenversion. Frieren Sie `DamageIncoming` und `TargetArmor` erst ein, nachdem die Abschirmungsfälle in Abschnitt 6f bestanden wurden. Kompatibilitätsfälle zu CI hinzufügen.
6. **Wachstum.** Jeder Stapel neuer Tabelleneinträge (Ereignisarten, Aktionsarten, Eigenschaften) oder neuer Funktionen erhält einen kleinen Folge-RFC und eine neue Nebenversion.

Geplanter Auftrag nach Annahme:

| Phase | Geltungsbereich |
| --- | --- |
| 1 | `rules.wasm`: Standard- und neue Ereignisse und Aktionen, Filter, Eigenschaften und Modifikatoren, Variablen, Suche, AI-Aktionen und -Eigenschaften, Typ-Tag-Bindungen, Objektbindungen und Trigger-Aktionen, die ersten drei entscheidbaren Ereignisse und die Vorschau-Shield-Ereignisse (Abschnitt 6f), Karteneinbettung, `asset` Befehle, TypeScript- und Rust-SDKs und -Vorlagen |
| 2 | `ui.wasm`: UI-Baum mit INI-Layout, Knotenarten und -eigenschaften, Client-Ereignissen, Sichtbarkeitsfilterung, Nachrichten und Benachrichtigungen |
| 3 | Eine echte Mission mit Modulen neu implementieren, mit externen Moddern testen und Version 1 einfrieren |
| Später | Zusätzliche individuell entscheidbare Ereignisse, Modultrajektorien (`Launch`, `ProjectileFrame`), Peer-Aufrufe, Player-UI-Module |

## Gestaltungsspielraum <a id="design-scope"></a>

Verwenden Sie Wasm-Kernmodule und versionierte Funktionstabellen. Simulationsmodule können den vollständigen Zustand lesen. Kunden lesen entsprechend der lokalen Sichtbarkeit, und die kundenübergreifende Kommunikation erfolgt über die Simulation. Gewöhnliche Ereignisse werden gebündelt. Synchrone Entscheidungen können Modulspeicher schreiben und Entscheidungs-RNG-Unterströme verwenden. Behalten Sie datengesteuerte Trigger, Phobos-Trajektorien und AttachEffect bei.

## Mögliche zukünftige Richtungen <a id="possible-future-directions"></a>

Außerhalb von Version 1. Jedes Element erhält einen Folge-RFC oder eine neue Nebenversion.

- Zusätzlich gelieferte Ereignisse: `Built` (`other` Builder), `Idle` (Mission beendet, ohne dass eine Mission in der Warteschlange war), `MoveFailed` und `Arrived` (`cell` Ziel), `Stunned` und `Unstunned` (`other` Quelle), `Promoted` (`value` neuer Rang), `Cloaked` und `Decloaked`, `Spotted` und `Lost` (`house` die das Objekt aus den Augen verloren oder verloren haben), `AmmoChanged` (`value` alt, `value2` neu), `MissionChanged` (`value` Mission), `HouseDefeated`, `PlayerLeft` und `StorageFull` (`house`), `MotionEnded` (`value` Grund).
- Moduldefinierte benutzerdefinierte Missionen, die pro Frame ausgeführt werden.
- Bringen Sie der KI bei, von Mods eingeführte Mechaniken zu nutzen.
- Mehrere Tags für ein Objekt.
- Ein Modifikator für die Suche nach Zielen unter Verbündeten.
- Hausübernahme (der erste Kandidat nach dem Einfrieren): Ein Mod-Modul übernimmt alle Entscheidungen auf Hausebene eines Computerhauses, das ein Computerhaus bleibt. Die Einheiten führen ihre eigenen Angriffs-, Vergeltungs- und Ernteaktionen durch. Der Anspruch wird gespeichert und gehasht, und die native KI wird fortgesetzt, wenn das Modul ihn stoppt oder freigibt. Die Auswahl des Controllers pro Sitzplatz in der Lobby ist ein separater RFC.
- Änderungen der Spielregeln je nach Typ (Abschnitt 8), modulgeschriebenen KI-Definitionen (Abschnitt 6d) und mehrsprachigem Kartentext.
- UI-Tree-Datenbindung (Binden einer Knoteneigenschaft an eine öffentliche Variable) und ein Client-Hook zum Umschreiben von Befehlen.
- Modultrajektorien (`Launch`, `ProjectileFrame`), Bewegungsaktionen, Peer-Anrufe und vom Spieler installierte UI-Module (siehe geplante Phasen oben).

## Offene Fragen <a id="open-questions"></a>

Die Nummern der Fragen bleiben unverändert, sodass frühere Diskussionen weiterhin gelöst werden können. **Entschieden**: Die Antwort steht im Haupttext. **Zur Messung**: Es gibt eine vorläufige Antwort, die bei Version 1 erst nach dem aufgeführten Experiment einfriert.

1. **Browser (zum Messen).** Betten Sie vorläufig den reinen Rust-Interpreter wasmi 2.x ein und führen Sie denselben instrumentierten Bytecode wie native Builds (Abschnitte 3 und 4) aus, ohne dessen Fuel-, NaN- oder Stack-Limits zur Definition von Ergebnissen zu verwenden. Instanzen und Speicher befinden sich im Engine-Speicher, sodass ein Frame zwischen dem Hauptthread und dem Simulations-Worker verschoben werden kann. Experiment: Führen Sie rechenintensive und hostaufrufintensive Module aus, die jeweils B in einem Aufruf ausgeben, in drei Browsern und auf dem langsamsten unterstützten Gerät. Ein p95 von höchstens 2 ms erledigt das Problem. Andernfalls messen Sie die Browser-Engine als Backend, das auch Instanzen lösen muss, die keine Worker überqueren, den Host-Zugriff auf den Modulspeicher, das Abfangen von Traps und den bitweisen Zugriff auf Globals.
2. **TypeScript-Compiler (zur Messung).** Vorläufig AssemblyScript (Abschnitt 5a). Experiment: Kompilieren Sie Äquivalente von `tutorial-bounty` und `decide-damage`, wobei letzterer jeden Frame zuweist, bestehen Sie Lastprüfungen und führen Sie 9.000 Frames aus, wobei Sie zwischendurch speichern und laden. Gleiche volle Hashes, begrenzter Speicher und keine Budgetüberschreitung lösen das Problem. Wenn nur die Garbage Collection überläuft, wechseln Sie zur Laufzeit `minimal`. Andernfalls messen Sie WARPO und liefern Sie ansonsten nur das Rust SDK in Version 1 aus.
3. **Messung (zum Messen).** Die Regeln werden festgelegt (Abschnitte 3, 4 und 15): gemeinsame Instrumentierung, NaN-Kanonisierung pro Vorgang und wortbasierte Seitenauszüge. Experiment: Messen Sie die Basisblockmessung, die Stapelmessung und die NaN-Kanonisierung separat für native und Browser-Builds sowie einen Kandidaten-Digest (z. B. XXH32) auf wasm32 über 53 Seiten und für einen vollständigen Hash. Die Ergebnisse passen nur Budgets und Limits an.
4. **INI-Format (bestimmt).** Mods verwenden benannte Abschnitte und `Vera.Tags`. Karten verwenden die Stock-Trigger-Kodierung und Aktion 100036 (Abschnitt 6a).
5. **Ereignis- und Aktionsnummern (festgelegt).** Jede Tabelle verwendet 100000..199999 (Abschnitt 7 und Anhang).
6. **FinalAlert2 (zur Messung).** Die Quellen von FA2 v2.0, FA2sp, FA2sp-HDM und World-Altering Editor enthalten alle unbekannte, nicht leere Abschnitte. Experiment: Speichern Sie Karten, indem Sie kleine Module mit 512 KiB und 3 MiB jeweils zweimal mit Standard-FA2 1.02 einbetten, und vergleichen Sie extrahierte Module und sparen Sie Zeiten. Identischer Inhalt erledigt die Sache. Wenn es abgeschnitten ist, kürzen Sie die Zeilen oder verringern Sie die Kartenbeschränkung. Wenn Abschnitte gelöscht werden, müssen sie nach der Bearbeitung eingebettet werden.
7. **Grenzwerte (zum Messen).** Abschnitt 15.4 enthält Vorschauwerte. Bei der experimentellen 0.0.15-Implementierung, nativ auf einem Apple M4 mit 20.000 Einheiten, wurde die Durchsuchung aller Objekte bis zum Ablauf von 200.000 Vorgängen mit 2,34 ms mit einer Klausel und 10,05 ms mit acht gemessen. Die Skalierung kürzerer Messungen auf 200.000 Vorgänge ergibt etwa 12 µs für reine Berechnungen (gemessen bei 168.071 Vorgängen) und 160 µs für Eigenschaftslesevorgänge (gemessen bei 139.815). Bis die Hostkosten durch Arbeit kalibriert sind, bedeuten 200.000 Vorgänge nicht 2 ms. Byteweise Seitenauszüge von 32 MiB dauern etwa 2,25 ms pro Frame und 16 typgebundene Objektabfragen etwa 4,7 ms pro Frame, ohne Berechnung (15,1 Punkte 7 und 10). Experiment: Benennen Sie die langsamste unterstützte Maschine, kalibrieren Sie jede Klasse von Host-Aufrufen, bis die Einheitspreise innerhalb von 2× übereinstimmen und die Ausgabe von B einen p95 von höchstens 2 ms hat, dann überprüfen Sie den schlechtesten Frame, die schlechtesten Datensätze, die schlechteste Kompilierungszeit und alle Beispielmodule bei 20.000 Einheiten und 30 Häusern.
8. **Frame-Phasen (entschieden).** Die Modulphase befindet sich am Ende des Trigger-Schritts (Abschnitt 5). Eine Modultrajektorie ersetzt den Schritt „Kandidatenposition berechnen“ (Abschnitt 9).
9. **Größe speichern (beschlossen).** Seiten ungleich Null verketten, mit DEFLATE Stufe 1 komprimieren und den Regeltext nicht erneut speichern (Abschnitt 15.1). Ein typisches Modul ist deutlich unter 1 MiB groß. Der schlimmste Fall ist nur durch das Speicherlimit begrenzt, sodass 1 MiB nicht versprochen wird.
10. **Erste entscheidbare Ereignisse (entschieden).** `TakeDamage`, `ProductionQueued` und `Defeat` (Abschnitt 6f).
11. **Zulassungsliste (entschlossen).** Leer in Version 1: Keine Änderungen der In-Match-Regeln nach Typ (Abschnitt 8).
12. **Inventar der Version 1 (beschlossen).** Siehe Anhang Abschnitt 9 und die Stufenspalten, mit dem Einfrierschwellenwert in Prozessschritt 5.
13. **Modifikatorstapelung (beschlossen).** Siehe Abschnitt 6c. Phobos AttachEffect behält seine Instanzen und Timer und wird nicht auf Modifikatoren abgebildet.
14. **UI-Layout und Knotenarten (entschlossen).** Mods verwenden `veraui.ini`, ordnet `[VeraUI]` Abschnitte zu (Abschnitt 10 und Anhang 7.10).
15. **Kartentext (beschlossen).** Verwenden Sie CSF in Dateien, die mit der Karte verteilt werden, eine Sprache pro Karte, ohne neues Format (Abschnitt 10).
16. **Kampagnen (beschlossen).** Jede Mission beginnt neu und nur Globals im Bestandsübertragungsdatensatz bleiben bestehen (Abschnitt 6e).
17. **Kettengrenzen (zum Messen).** Über die Grenzen hinaus verschieben, pro Quelle zählen, mit Werten in Abschnitt 15.4. Experiment: Messen Sie die High-Water-Marken des nativen Stacks bei Tiefe 8 auf jeder Plattform (Windows-Debugging zuerst), die höchstens der Hälfte des verfügbaren Stacks entsprechen darf. 1.024 verkettete Schüsse dürfen höchstens 2 ms und ein Frame mit 5.120 Schüssen höchstens 15 ms dauern, andernfalls senken Sie die Grenzwerte.
18. **Hauskontrolle (beschlossen).** Nicht in Version 1. `order` teilt das Haus mit nativer KI (Abschnitt 6g). Die Übernahme ist ein Kandidat für die Zeit nach dem Einfrieren.

## Revisionshistorie <a id="revision-history"></a>

- **0.0.20** (23.11.2026): Angegeben, wo Gameplay-Effekte aufgelistet sind, dass Missionen (`Mission` schreibt, `SetMission`) die Einheiten eines beliebigen Hauses erreichen, einschließlich eines Spielers; nur `order` ist auf Computerhäuser beschränkt. Der Text las sich so, als ob Module die Einheiten eines Spielers nicht befehligen könnten.
- **0.0.19** (23.11.2026): Der erste Ereignis-Batch eines Frames startet immer. `ProductionAllowed` bezieht sich auf B, sodass ein Modul, das die Produktion jedes Frames verweigert, andernfalls überhaupt keine Ereignisse empfangen könnte, bis es durch seinen Rückstand gestoppt wird. Die Grenze des schlechtesten Frames erhält das Limit eines Entscheidungsaufrufs.
- **0.0.18** (22.11.2026): Die Größe einer Suchseite wurde ebenfalls an das Budget des Anrufers angepasst. Mit zwei Klauseln kostet eine Seite mit 16.384 Elementen mehr als das Budget eines gesamten Rückrufs, sodass das in 0.0.17 beschriebene Paging niemals beginnen könnte. Schlüssel ohne Gegenstand werden berechnet und mit einer Obergrenze versehen.
- **0.0.17** (22.11.2026): Offene Frage 7 korrigiert: Die Suchzahl von 4,6 ms in 0.0.16 wurde aus 42.442 Vorgängen extrapoliert und als Messwert dargestellt. Die direkte Messung ergibt 2,34 ms mit einer Klausel und 10,05 ms mit acht, und die Berechnungs- und Eigenschaftsablesungszahlen werden jetzt als Extrapolationen bezeichnet. Die Suchpaginierung wurde mit dem Scan-Limit pro Aufruf in Einklang gebracht: `next` ist ungleich Null, wenn ein Scan nicht abgeschlossen ist, `.first()` folgt ihm und ein Scan übersteigt nie das Budget des Anrufers.
- **0.0.16** (22.11.2026): Beantwortung der 18 offenen Fragen (12 entschieden, 6 zur Messung mit vorläufigen Antworten). Aus externer Überprüfung: eine Anfrage pro Entscheidungsaufruf und vollständige Substream-Schlüssel; Massenspeicher auf `memory.copy` und `memory.fill` mit exportiertem Speicher reduziert; rotierender Hash, getrennt von einem On-Demand-Voll-Hash; `TakeDamage` wird als beglichener Schaden angegeben, mit Vorschau `DamageIncoming` und `TargetArmor`. Aus Leistungsmessungen: Ein verbrauchtes Budget verschiebt oder überspringt ein fehlerfreies Modul, anstatt es zu deaktivieren, Hostkosten werden im Voraus im Verhältnis zur Arbeit berechnet und die Engine-Arbeit für Module ist begrenzt. Die Zahlen beginnen jetzt bei 100000, `Wasm.Tags` wird zu `Vera.Tags`, Dateien, die mit einer Karte verteilt werden, haben nur Kartenberechtigungen und zufällige Stream-Seeds trennen ihre Domänen.
- **0.0.15** (21.11.2026): Host-Importe geben einen Status zurück und schreiben Werte über Out-Zeiger, da stabiles Rust und AssemblyScript keine mehrwertigen Funktionen importieren können; Der Frame gibt seinen Wert direkt zurück.
- **0.0.14** (19.11.2026): `order` (Abschnitt 6g) hinzugefügt, wodurch Simulationsmodule Computerhäuser über die gemeinsame Befehlstabelle und der Befehle `Scatter`, `TogglePrimaryFactory` und `Enter` steuern können. Offene Frage 18 zur Hauskontrolle hinzugefügt.
- **0.0.13** (18.11.2026): Ausgerichtete Trigger, Abfragerückgabewerte, Standardereignisfelder und Client-Sichtbarkeit. Bindungsbeispiele und Ladezeit-Validierungsreihenfolge korrigiert.
- **0.0.12** (18.11.2026): Optimierte Anhangtabellenspalten und konsolidierte gemeinsame Regeln und Ausnahmen.
- **0.0.11** (18.11.2026): Konsolidierte wiederholte Beispiele und Schnittstellenbeschreibungen. Zentralisierte Signaturen, Layouts, Nummern und Versionsstufen im Anhang.
- **0.0.10** (18.11.2026): Explizite Paginierung und Haussuche nach Land hinzugefügt. Zurückgegebene Werte und Status im selben Host-Aufruf, generierte Variablenzugriffsfunktionen aus Deklarationen, einheitliche Client-Zellensprünge als Kameraaktion und benannte Modifikatormethoden nach Operation.
- **0.0.9** (18.11.2026): Konsolidierte äquivalente Eigenschaftsschreibvorgänge und einheitliche Eigenschaftsabfrage. Das SDK stellt benannte Felder pro Ereignis bereit und unterscheidet im Trigger-Builder sofortige Aktionen, Rückrufe in der Warteschlange und synchrone Entscheidungen.
- **0.0.8** (18.11.2026): Die Sprachanforderungen zum Schreiben von Mod-Modulen wurden abgeschlossen und neun Host-Sprachbindungen zum Einbetten von Wasmtime in Tools aufgelistet.
- **0.0.7** (17.11.2026): Die API wurde auf fünf Konzepte (Objekte und Eigenschaften, Variablen, Ereignisse, Aktionen, UI-Knoten) und eingefrorene Funktionen (23 Simulationsimporte, 7 Exporte; 21 Clientimporte, 4 Exporte) reduziert. Ereignisse, Aktionen und Eigenschaften wurden zu Nur-Anhänge-Tabellen. Einschränkungen wurden zu Filterklauseln, Markierungen wurden zu Bereichsvariablen mit Sichtbarkeit, dauerhafte Effekte wurden zu Eigenschaftsmodifikatoren, Abfragen wurden zu `get`, `get_many` und `find` und Überschreibungspunkte wurden durch `on_decide` zu synchronen entscheidbaren Ereignissen. KI-Funktionen wurden zu Aktionen und Eigenschaften. Trigger wurden zum einzigen Abonnementmechanismus und erhielten Objektbindungen. Clients verwenden Knoten, Client-Ereignisse und `client_*` Funktionen. Client-Nachrichten erreichen nur das Simulationsmodul mit demselben Ursprung. SDK-Wrapper werden aus Tabellen generiert. Wegfall der Echtzeitbereitstellung, separater Einschränkungen und einer Funktion-pro-Operation-Schnittstelle.
- **0.0.6** (16.11.2026): Leistungsregeln hinzugefügt (Abschnitt 15), pro Modul pro Frame gestapelte Modulaktionen, Lager- und Atomaktionen beim Auslösen des Auslösers, Erstellungsserien als Handles und Sortierschlüssel, sichere Punkte, Stapelabschnitte, Nichtwiedereintritt und Kettengrenzen. Definierte atomare Aktionsziele und -fehler, Fehlerstatus, Benachrichtigungs-IDs, Clientabfragen, die auf den für den Spieler sichtbaren UI-Status beschränkt sind, und die in WIT beschriebene Kernmodul-ABI. Der Text wurde neu organisiert, Implementierungshinweise und Vorschlagsverlauf wurden aus dem RFC entfernt, der Anhang diente nur noch als Referenz und die englische Ausgabe wurde bis zur Fertigstellung entfernt.
- **0.0.5** (16.11.2026): Anhangvorschläge zu Überschreibungsverkettung, numerischen Markierungen und Hausmarkierungen, Abfragereihenfolge, Schaden versus Gesundheit, Sonden, zusätzlichen Kandidatenereignissen, Fehlermodell, benannten Benachrichtigungen und Festkommaformat behoben. Willkürliche Anfragen aus der Hausperspektive und direkte Kunden-zu-Kunden-Kommunikation werden abgelehnt.
- **0.0.4** (16.11.2026): Anhang zum API-Katalog hinzugefügt.
- **0.0.3** (16.11.2026): Befehl hinzugefügt, Status bleibt nach Deaktivierung eines Moduls erhalten, dedizierter Modul-RNG, Speichern, Wiederholen und erneutes Verbinden, Kundenbefehle und -speicherung, Abfragen, KI-Teams, spawnende Projektile und `Override.Fire`.
- **0.0.2** (16.11.2026): Einschränkungen und abgefragte Ereignisse, atomare Aktionen, dauerhafte Effekte und Markierungen, API-Granularitätsprinzipien und ein UI-Baum mit INI-Layouts hinzugefügt.
- **0.0.1** (16.11.2026): Erster Entwurf.
