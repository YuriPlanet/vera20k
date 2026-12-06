---
layout: default
title: "RFC 0001: Wasm-Erweiterungsmodule"
lang: de
---

# RFC 0001: Wasm-Erweiterungsmodule

[English](0001-wasm-extension-modules.md)

| | |
| --- | --- |
| RFC-Version | 0.3.0 |
| Status | Vorschau: umgesetzt, nicht eingefroren |
| Erstellt | 16.11.2026 |
| APIs | `vera:sim@1.0`, `vera:client@1.0` (Vorschau) |

**Umsetzungsstand.** Version 0.1.0 beschreibt die Engine so, wie sie umgesetzt ist: Phase 1 (`rules.wasm`, die Steuerpunkte eingeschlossen) und Phase 2 (`ui.wasm`, Clientmodule) sind in der Engine, zusammen mit dem Rust-SDK und dem [TypeScript-SDK](../../en/wasm-modules/ts-sdk.md). Wo die Engine von früheren Entwürfen abweicht, folgt dieser Text der Engine. Design, das noch nicht umgesetzt ist, bleibt im Text und ist mit „in 0.1.0 nicht umgesetzt“ markiert oder trägt im Anhang die Stufe `later`. Die API ist eine `0.x`-Vorschau (Verfahrensschritt 4): Nummern, Grenzen und Layouts dürfen sich noch ändern, bevor Version 1 einfriert.

## Zusammenfassung <a id="summary"></a>

Mods und Karten können ein Simulationsmodul, `rules.wasm`, und ein UI-Modul, `ui.wasm`, mitliefern. Die Engine lädt kompilierte Module in eine Sandbox. Simulationsmodule ändern das Gameplay über Eigenschaften, Variablen, Ereignisse und Aktionen. Clientmodule bauen Oberflächen aus Knoten. Offizielle SDKs zielen auf TypeScript und Rust: Das Rust-SDK erscheint mit 0.1.0, das TypeScript-SDK ist in Arbeit. Andere Sprachen können die [Modul-ABI](#5a-languages-and-sdks) anzielen. Der [API-Anhang](0001-wasm-extension-modules-api.md) legt Funktionssignaturen, feste Layouts und numerische IDs fest. Ein Modul kann eigene Mechaniken als INI-Namen für Modder registrieren, die keinen Code schreiben (Abschnitt 6h), und für ein Computerhaus oder den lokalen Spieler spielen (Abschnitt 6i).

## Ziele <a id="goals"></a>

1. Modder ändern Gameplay und Oberfläche, ohne die Engine zu verändern.
2. Alle Spieler führen dieselben Simulationsmodule mit identischen Ergebnissen auf jeder unterstützten Plattform aus, Browser eingeschlossen, ohne Desyncs.
3. Modulfehler werden vor einem Match gemeldet, und der Start wird verweigert. Während eines Matches wird ein fehlerhaftes Modul deaktiviert, den Spielern der Grund erklärt und das Match fortgesetzt.
4. Module haben keinen Datei- oder Netzzugriff. Simulationsmodule haben keine Uhr. Die Renderzeit des Clients dient nur der Anzeige. Arbeit wird nach Operationszahl gemessen. Clients lesen lokal sichtbaren Zustand und erlaubte Variablen. Simulationsmodule entscheiden, was ihre Benachrichtigungen offenlegen.
5. Das Standard-Gameplay bleibt erhalten, wenn weder Mod noch Karte Module liefern oder Erweiterungsschlüssel verwenden.
6. Module, die nur wenige Objekte oder Typen nutzen, bremsen Schlachten mit 20.000 Einheiten nicht aus.
7. Ein Red-Alert-2-Modder startet aus einer Vorlage und sieht das Ergebnis in Minuten im Spiel.

## Nicht-Ziele <a id="non-goals"></a>

- Native Plugins (`.dll`, `.so`) oder irgendetwas, das außerhalb der Sandbox geladen wird.
- Quellcode in der Engine. Die Engine parst, kompiliert oder interpretiert niemals eine Quellsprache und bettet deren Laufzeit nicht ein.
- Offenlegen von Engine-Interna wie Speicherlayouts, nativen Adressen, internen Objektindizes, Speicherplätzen oder der Grafik-API des Renderers. Objekt-Handles sind Erzeugungsseriennummern (Abschnitt 5).
- Anlegen neuer Objekttypen während eines Matches.
- Ersetzen des Standard-Triggersystems. Module erweitern es.
- Bearbeiten des Kartengeländes. Module können keine Overlays wie Mauern und Brücken setzen oder entfernen und keine Kacheln ändern. Standardaktionen, die Erz hinzufügen oder entfernen, bleiben verfügbar.

## Bedingungen <a id="terms"></a>

| Begriff | Bedeutung |
| --- | --- |
| Referenz / Handle | Eine Referenz benennt ein Objekt, einen Typ, eine Zelle, einen Wegpunkt oder globalen Zustand. Ein Simulations-Objekt-Handle ist eine Erzeugungsseriennummer, die nie wiederverwendet wird. Clientknoten nutzen lokale Seriennummern. Null ist null. |
| Trigger / Tag | Ein Trigger enthält Ereignisse, Filter und Aktionen. Standardkarten hängen Trigger über Tags an Objekte oder Zellen. Module können sie auch direkt binden. |
| Modul-Trigger | Ein Trigger, den ein Modul erzeugt hat, der über `Wasm.Tags` oder `trigger_bind` gebunden ist oder einen Modulaktions- oder Entscheidungs-Handler trägt. |
| Sicherer Punkt | Ein Punkt vor einer Berechnung, nach ihrem Abschluss oder nachdem ein Stapel übernommen wurde, an dem die unmittelbaren Aktionen eines Triggers laufen dürfen (Abschnitt 5). |
| Frame / Render-Frame | Spielzeit wird in Simulationslogik-Frames gemessen. Ein Render-Frame ist ein lokaler Anzeigezyklus. Kartenabstände nutzen Leptons, mit 256 Leptons pro Zelle. |

## Was ein Modder sieht <a id="what-a-modder-sees"></a>

### Dateien <a id="files"></a>

```
Mods/MyMod/
  mod.ini        ; Needs= und andere mod.ini-Schlüssel. Keine Modulschlüssel hier.
  rulesmd.ini    ; [VeraWasm] API-Version, Budgets und Kartenrichtlinie. Bindet Tags an Typen.
  rules.wasm     ; Simulationsmodul
  ui.wasm        ; UI-Modul
```

Eine Karte deklariert ihre API und Modulgrößen in `[VeraWasm]`. Die Abschnitte `[VeraWasmRulesPack]` und `[VeraWasmUIPack]` enthalten komprimierte, base64-kodierte Daten, auf mehrere numerierte Zeilen verteilt. Das Werkzeug `asset` bettet Module für das Laden ein, extrahiert und prüft sie. Schlüssel, Standardwerte und Kodierung stehen im [Anhang zu den INI-Schlüsseln](0001-wasm-extension-modules-api.md#ini-keys).

Einbettende Abschnitte hängen nicht von Kommentaren, leeren Abschnitten, Abschnitts- oder Schlüsselreihenfolge ab, die Karten-Editoren beim Speichern verwerfen oder umstellen. `asset` kann eine von einem Editor gespeicherte Karte erneut einbetten und prüfen.

### Einen Trigger an einen Typ binden <a id="binding-a-trigger-to-a-type"></a>

```ini
; Die rulesmd.ini des Mods
[E1]
Wasm.Tags=GIPanicTag     ; Jeder E1 erhält den Trigger dieses Tags

[GIPanicTag]
Trigger=GIPanic

[GIPanic]
Event=TakeDamage
Where1=Subject.HealthPercent<30      ; Alle Filterklauseln müssen passen (Abschnitt 6a)
Where2=Var(Subject,Panicked)=0
Action1=SetVar(Subject,Panicked,1)   ; Unmittelbare atomare Aktion: weiterer Schaden an diesem E1 im selben Frame scheitert an Where2
Action2=Wasm:giPanic     ; Führt giPanic in der rules.wasm des Mods aus (Abschnitt 2)
Repeat=Repeating         ; Ein TagRepeat-Wert
```

Jeder E1 führt seine eigene Instanz von `GIPanic` aus (Abschnitt 7). Nur ein E1 unter 30 % Gesundheit mit `Panicked` gleich 0 liefert einen Datensatz. Die Engine filtert Schaden an anderen E1s heraus. Die atomare Aktion `SetVar` schreibt die Variable, wenn der Trigger feuert, daher liefert jeder E1 genau einen Datensatz. Abschnitt 6a definiert die Syntax. Ohne Modul deklariert man Variablen in `[VeraVars]` (in 0.1.0 nicht umgesetzt: Variablen deklariert ein Modul über `vera.vars`). In FinalAlert2 bearbeitete Kartentrigger rufen Modulfunktionen über Aktion 1036 auf (in 0.1.0 nicht umgesetzt).

### Modulcode <a id="module-code"></a>

Nur das kompilierte Modul erreicht die Engine. Autoren behalten Quelle und Compiler in ihrer Toolchain. Beide offiziellen SDKs drücken das folgende Verhalten aus: Das Rust-Beispiel nutzt das SDK 0.1.0, die TypeScript-Skizzen zeigen das Design. Baubare Beispiele stehen im [TypeScript-Simulationstutorial](../../en/wasm-modules/ts-tutorial.md) und im [Client-Tutorial](../../en/wasm-modules/ts-ui-tutorial.md). Den Typ bindet man entweder in INI oder im Code. Mit der obigen INI registriert man den benannten Rückruf und lässt die Triggererzeugung im Code weg.

```ts
// TypeScript-Designskizze
import { Trigger, Event, Prop, Op, Techno, Mission, Var, VarTarget, ActionDef, Target, Rules,
         TakeDamageEvent, namedAction, onScenarioStart, onFrame, Every } from "@vera20k/sdk";

import { Panicked } from "./generated/vars";

function giPanic(e: TakeDamageEvent): void {
  Techno.setMission(e.victim, Mission.Hunt);   // Ein Host-Aufruf: set(subject, Mission, Hunt)
}
namedAction("giPanic", giPanic);       // String-Literal: Das SDK zieht ihn beim Bauen nach vera.actions für die INI-Suche

onScenarioStart((): void => {
  Trigger.on(Event.TakeDamage)
    .bind(Rules.technoType("E1"))                  // Eine Instanz pro E1 (Abschnitt 7)
    .where(Prop.HealthPercent, Op.Lt, 30)
    .whereVar(VarTarget.Subject, Panicked, Op.Eq, 0)
    .immediate(ActionDef.setVar(Target.Subject, Panicked, 1))   // Atomare Aktion läuft, wenn der Trigger feuert
    .enqueue(giPanic).done();                              // Ruft trigger_create und trigger_bind auf
});

onFrame(new Every(15), (): void => {
  if (Var.local(3).get() != 0) {    // Lokale Variable 3 von Red Alert 2
    // ...
  }
});
```

```rust
// Rust-SDK (vera20k-sdk, no_std)
#![no_std]
use vera20k_sdk::prelude::*;

vera20k_sdk::vars! {
    static PANICKED: ObjectVar = ("Panicked", Private, 0);   // vera.vars
}
vera20k_sdk::named_actions! { GI_PANIC = "giPanic" => 1 }    // vera.actions: INI kann Wasm:giPanic aufrufen

fn gi_panic(e: TakeDamageEvent) {
    let victim = e.victim();
    if PANICKED.get(victim) == Ok(0) {         // where_var des SDK prüft nur globale Variablen
        let _ = PANICKED.set(victim, 1);
        let _ = victim.set_mission(Mission::Hunt);
    }
}

fn start() {
    let Ok(e1) = TypeRef::techno_type("E1") else { return };
    let _ = Trigger::on(Event::TAKE_DAMAGE)
        .bind(e1)                                       // Eine Instanz pro E1 (Abschnitt 7)
        .where_prop(Prop::HealthPercent, Op::Lt, 30)    // where ist ein Rust-Schlüsselwort
        .enqueue(GI_PANIC)
        .done();                                        // Ruft trigger_create und trigger_bind auf
}

fn check_waves() {
    if Var::local(3).get() != 0 {    // Lokale Variable 3 von Red Alert 2
        // ...
    }
}

vera20k_sdk::on_scenario_start!(start);
vera20k_sdk::on_frame!(every = 15, check_waves);   // Ein on_frame! pro Modul
vera20k_sdk::on_events!(GI_PANIC => gi_panic);     // Verteilt on_events-Datensätze nach Schlüssel
```

Jedes SDK baut `rules.wasm` oder `ui.wasm` mit einem Befehl (das Rust-SDK: `cargo build --release` für das wasm32-Ziel mit den erlaubten Features). Funktionen wie `Techno.setMission` und `Trigger.on` sollen aus den Tabellen des Anhangs erzeugt werden. In 0.1.0 ist das Rust-SDK von Hand geschrieben, und ein Engine-Test prüft seine Eigenschaftskonstanten gegen die Eigenschaftstabelle der Engine (Abschnitt 12). Jeder Wrapper macht nur die in [Anhang Abschnitt 3](0001-wasm-extension-modules-api.md#3-sdk-mappings) gelisteten Host-Aufrufe, meist genau einen (Abschnitt 5a). Das Crate des Rust-SDK ist `vera20k-sdk`. Das TypeScript-Paket ist `@vera20k/sdk` und liegt im [wasm-sdk](https://github.com/YuriPlanet/wasm-sdk)-Repository unter `typescript`.

### Beispiel: Eine Atombombe starten, wenn die erste Einheit feuert <a id="example-launch-a-nuke-when-the-first-unit-fires"></a>

Binde einen `Fire`-Trigger über die Erzeugungsseriennummer an die erste Einheit auf der Karte. Feuert sie, setzt die Modulaktion eine Atombombe auf ihre Zielzelle.

```ts
// TypeScript-Designskizze
import { Trigger, Event, Find, Prop, Op, Category, Action, FireEvent,
         NO_HANDLE, onScenarioStart } from "@vera20k/sdk";

function nukeAtTarget(e: FireEvent): void {
  Action.nukeStrike(e.targetCell, e.house);   // Zielzelle beim Feuern erfasst, ein Aktionsaufruf
}

onScenarioStart((): void => {
  const first = Find.objects()
    .where(Prop.Category, Op.Ne, Category.Building)
    .where(Prop.Category, Op.Ne, Category.Projectile)
    .first();                                    // Ein find: kleinste Erzeugungsseriennummer oder NO_HANDLE
  if (first != NO_HANDLE) {
    Trigger.on(Event.Fire).bind(first).once().enqueue(nukeAtTarget).done();
  }
});
```

- Ein Datensatz wird nur geliefert, wenn diese Einheit feuert. Die Feuerseiten anderer Einheiten prüfen ihr eigenes Flag einmal und kehren zurück (Abschnitt 15).
- `.once()` feuert den Trigger nur einmal. Ohne den Aufruf startet jeder Schuss eine Atombombe.
- Die Objektbindung verschwindet mit dem Objekt, daher hört der Trigger zu feuern auf, wenn die Einheit stirbt. Der Trigger selbst bleibt in der Trigger-Laufzeit, bis `Trigger.remove` ihn entfernt (Abschnitt 7).
- INI kann kein einzelnes Objekt auswählen. `Wasm.Tags` bindet Typen. Einzelne Objekte wählt man im Code.

## Design <a id="design"></a>

### 1. Zwei Welten <a id="1-two-worlds"></a>

| | Simulation (`rules.wasm`) | Client (`ui.wasm`) |
| --- | --- | --- |
| Schnittstelle | `vera:sim@1` | `vera:client@1`, jede Funktion mit Präfix `client_` |
| Läuft auf | Jeder Maschine im Gleichschritt | Nur der lokalen Maschine |
| Deterministisch | Ja | Nein |
| Darf ändern | Gameplay-Zustand über seinen Engine-Eigentümer | UI-Knoten, Kamera, Cursor, lokale Einstellungen und Sound |
| Beeinflusst Gameplay über | Aktionen, Eigenschaftsschreibvorgänge, Variablen, Missionen für Einheiten jedes Hauses, Befehle für Computerhäuser und das Beanspruchen der Domänen eines Computerhauses (Abschnitt 6i) | Standard-Spielerbefehle und Nachrichten über den Befehlsstrom, einschließlich des Spielens für den lokalen Spieler (Abschnitt 6i) |
| Engine-Seite | `sim/` | `ui/`, `render/`, `audio/` |

Die bestehende Abhängigkeitsregel gilt. `sim/` hängt nie von `render/`, `ui/`, `audio/` oder `net/` ab. Der Loader weist ein Simulationsmodul zurück, das `client_*`-Funktionen importiert, und ein Clientmodul, das Simulationsfunktionen importiert.

- Von der Simulation zum Client braucht es keinen Netzverkehr. Der Client liest sichtbaren Zustand und Variablen, die seine Sichtbarkeit erlaubt. Ein Simulationsmodul nutzt `send_notify`, um die Maschine eines Zielhauses zu benachrichtigen.
- Vom Client zur Simulation gibt es nur den Befehlsstrom. Standard-Spielerbefehle durchlaufen die übliche Eingabeprüfung. Nachrichten gelangen wie Spielerbefehle in den Befehlsstrom (Abschnitt 10). Replays und Netzpartien sehen beides.

### 2. Modulquellen: Mods und Karten <a id="2-module-sources-mods-and-maps"></a>

Mods und Karten nutzen dieselbe API und dieselben SDKs. Die Engine vergibt ihre Rechte.

| | Mod | Karte |
| --- | --- | --- |
| Reihenfolge | Zuerst | Nach dem Mod, gemäß der INI-Schichtung |
| `on_rules` | Nach `RULESMD.INI`, `LANGRULE.INI` und der Modus-Schicht | Nach der Kartenschicht, sieht die Ergebnisse des Mods |
| Operationsbudget | In `[VeraWasm]` des Mods deklariert, von der Engine gedeckelt | Standardmäßig kleiner, vom `[VeraWasm]` des Mods anhebbar |
| Größe | Unterliegt Dateigrößenlimits | Unterliegt einem Einbettungslimit |
| UI | Kann die Match-Oberfläche ersetzen oder umbauen | Nur Overlay, solange der Mod nicht mehr Zugriff gewährt |

Der Mod steuert Kartenmodule im Abschnitt `[VeraWasm]` seiner `rulesmd.ini`.

```ini
; Die rulesmd.ini des Mods
[VeraWasm]
Api=1.0              ; Von den Modulen des Mods benötigte API major.minor
Budget=200000        ; Budget des Moduls pro Frame, von der Engine gedeckelt
MapBudget=100000     ; Budget des Kartenmoduls pro Frame unter diesem Mod
MapWasm=yes          ; no: Karten mit Modulen können unter diesem Mod nicht starten
MapUI=overlay        ; overlay, full oder no
```

- Diese Schlüssel stehen in `rulesmd.ini`, die der Mod-Digest abdeckt. Er schließt `mod.ini` aus. Jeder Spieler im Raum vergleicht damit dieselben Schlüssel (Abschnitt 11).
- Jeder `[VeraWasm]` wird aus seiner eigenen Datei gelesen, ohne Schichtung. Der Mod-Abschnitt wird aus der `rulesmd.ini` des Mods vor den anderen Schichten gelesen, der Kartenabschnitt aus der Karte. Die Karte kann die Schlüssel des Mods nicht ändern. Ihr eigener `[VeraWasm]` enthält nur Einbettungsschlüssel, `Api=` und `StorageId=`.
- Ohne ausgewählten Mod sind Kartenmodule mit dem Standardbudget der Engine und reiner Overlay-UI erlaubt.
- Werte sind Vorschau-Standardwerte (Abschnitt 15.4). Siehe die [INI-Schlüsseltabelle](0001-wasm-extension-modules-api.md#ini-keys).
- **Mit einer Karte verteilte Dateien haben nur Kartenrechte.** Dateien, die eine Plattform mit einer Karte verteilt, etwa als versteckter Mod installierte Kartendateien, haben die Karte als Quelle. Ihre `rules.wasm`, `ui.wasm`, `[VeraWasm]` und Typbindungen erlangen weder Budget noch Rechte oder Reihenfolge eines Mods. Der Verteiler teilt der Engine diese Quelle mit oder weist angehängte Dateien mit Modulen zurück. Kartenmodule kommen nur in den einbettenden Abschnitten mit.

**Regelschichten.** Wende `RULESMD.INI`, `LANGRULE.INI`, Modusregeln, `on_rules` des Mods, Kartenregeln und `on_rules` der Karte in dieser Reihenfolge an. Jeder Rückruf sieht die verarbeiteten Regeln der vorangehenden Schichten. Nachdem er geschrieben hat, verarbeitet die Engine die Regeln erneut, wie nach INI-Text. Zugewiesene Typ-IDs bleiben stabil. Spätere Schichten dürfen Typen mit neuen IDs anhängen. Eine von `on_rules` des Mods aufgelöste ID bleibt für das Szenario gültig, auch nach Speichern und Laden.

**Konfliktregeln**

- **Typ-Tag-Bindungen.** Lies INI-`Wasm.Tags` nur aus der `rulesmd.ini` des Mods. Ignoriere es in Karten und teile es den Spielern mit (in 0.1.0 ein Hinweis beim Matchstart, da die Lobby keine Kartenregeln liest). Karten binden im Code mit `trigger_bind` (Abschnitt 7), können Mod-Bindungen also nicht löschen.
- **Namen.** Ein Modulname in der INI oder einem Trigger eines Mods (`Action=Wasm:name` oder der Name eines Entscheidungs-Handlers) löst zum Mod-Modul auf. Ein Name in einer Karte löst zum Kartenmodul auf. Die INI kann die andere Quelle mit `Wasm:mod.name` oder `Wasm:map.name` adressieren. Aktion 1036 in Kartentriggern schreibt `mod.name` oder `map.name` (Abschnitt 6a; in 0.1.0 nicht umgesetzt). In 0.1.0 müssen alle `Wasm:`-Aktionen eines INI-Triggers ein Modul adressieren. Code-erzeugte Trigger und direkt ausgeführte `Module`-Aktionen können nur die Dispatch-Schlüssel ihres eigenen Moduls nutzen. `lookup(ModuleAction, ...)` akzeptiert kein Präfix. Auch Variablennamen (`vera.vars`) lösen innerhalb ihrer Quelle auf, solange kein Präfix ausdrücklich die andere Quelle erreicht. Schlüssel, Registrierungen und mit `ini_register` registrierte Modulereignisnamen unterscheiden sich: Jeder ist pro Art im Match eindeutig, Mods und Karten teilen einen Namensraum, und es wird kein Präfix genutzt (Abschnitt 6h).
- **Nachrichten und Benachrichtigungen.** `client_send_message` erreicht `on_message` im Simulationsmodul derselben Quelle (Mod zu Mod, Karte zu Karte). `send_notify` erreicht jedes Clientmodul auf einer Zielmaschine als Client-Ereignis `Notify`, das die Quelle des sendenden Moduls trägt (Mod oder Karte).
- **Trigger.** Trigger beider Quellen feuern. Das Mod-Modul läuft zuerst.
- **Entscheidungsereignisse.** Der Mod erzeugt ein Ergebnis, die Karte darf es überarbeiten, und die Engine wendet den endgültigen Wert an. Jeder Handler erhält den nativen Wert und das vorangehende Ergebnis, anfangs den nativen Wert. Ein späterer Handler kann ein früheres Veto umkehren. Der Entscheidungsdatensatz hat ein ausdrückliches Behandelt-Flag. Eine unbehandelte Anfrage reicht das vorangehende Ergebnis unverändert durch (Abschnitt 6f).
- **Aktionen, Eigenschaftsschreibvorgänge und Modifikatoren.** Alle laufen in Ausführungsreihenfolge durch denselben Eigentümer. Ausschlussgruppen von Modifikatoren sind je Quelle getrennt. Ein Kartenmodifikator kann einen Mod-Modifikator nicht verdrängen (Abschnitt 6c).
- **Peer-Aufrufe (spätere Phase).** Eine künftige Minor-Version kann einen Mod Funktionen offenlegen lassen, die die Karte aufrufen darf.

### 3. Laden und Validieren <a id="3-loading-and-validation"></a>

Beim Laden führt die Engine diese Schritte in Reihenfolge aus.

1. Eingebettete Module dekodieren und die deklarierten Größen prüfen.
2. Das Modul parsen. Nur Importe aus `vera:*`-Schnittstellen akzeptieren, deren Major-Version unterstützt wird und deren Minor-Anforderung die Engine erfüllt (Abschnitt 12). Simulationsmodule dürfen nur `vera:sim`-Funktionen importieren, Clientmodule nur `client_`-präfigierte `vera:client`-Funktionen. Importe über die Welten hinweg zurückweisen. Die Importe gegen `Api=` im `[VeraWasm]` der Quelle prüfen, den die Lobby bereits gelesen hat. Der importierte Modulname enthält die Version ([Anhang Abschnitt 1](0001-wasm-extension-modules-api.md#1-simulation-abi)). Vor dem Kompilieren Module zurückweisen, die strukturelle Grenzen für Modulgröße, Funktionszahl, Größe einzelner Funktionskörper, Lokale, Importe, Exporte, Typen, Globals, Tabelleneinträge, Segmente und Einträge benutzerdefinierter Abschnitte überschreiten (Abschnitt 15.4), damit die Kartenkompilierung die Lobby nicht blockiert. Jeden `vera.*`-Abschnitt gegen das [Anhangslayout](0001-wasm-extension-modules-api.md#custom-sections) prüfen, einschließlich führender Formatversion, ASCII-Namen und Abwesenheit abgeschnittener oder überzähliger Bytes. In 0.1.0 sind die einzigen Importmodule `vera:sim@1.0` und `vera:client@1.0`, exakt abgeglichen, und jeder Import muss eine Funktion dieser Schnittstelle sein. Das `Api=` einer Karte muss Major 1 und Minor 0 oder niedriger nennen. Das `Api=` des Mods wird gelesen, aber noch nicht gegen die Importe seiner Module geprüft. Von den strukturellen Grenzen prüft 0.1.0 Modulgröße, Funktionszahl, Funktionskörpergröße und die Eintragszahlen von `vera.vars` und `vera.notify`. Die übrigen sind in 0.1.0 nicht umgesetzt.
3. Den Wasm-MVP-Kern plus veränderliche Globals, Vorzeichenerweiterung, nicht fallende Float-zu-Integer-Konvertierungen, mehrere Rückgabewerte und aus Bulk Memory nur `memory.copy` und `memory.fill` akzeptieren. Alles andere zurückweisen, einschließlich SIMD, Referenztypen, Garbage Collection, mehrerer Speicher, Threads, 64-Bit-Speicher, Exceptions, Tail Calls, passiver und deklarativer Segmente, `memory.init`, `data.drop`, `table.init`, `table.copy` und `elem.drop`. Segmente haben dann keinen Laufzeitzustand, und die Funktionstabelle ist nach der Instanziierung unveränderlich; der einzige sich ändernde Instanzzustand sind Speicher (samt Größe) und veränderliche Globals. Ein Modul, das Speicher definiert, muss ihn als `memory` exportieren. Bevor diese Teilmenge erweitert wird, ist festzulegen, wie der zusätzliche Zustand gespeichert und gehasht wird. Die Bulk-Memory-Beschränkung ist in 0.1.0 nicht umgesetzt: Der Validator akzeptiert den gesamten Bulk-Memory-Vorschlag (passive Segmente, `memory.init`, `data.drop`, `table.init`, `table.copy`, `elem.drop`) und rechnet jeden nach Länge ab wie `memory.copy`, speichert und hasht aber weder Segment- noch Tabellenzustand. Module sollten nur `memory.copy` und `memory.fill` nutzen, bis die Prüfung verengt ist. Module mit einem `start`-Abschnitt zurückweisen, damit die Instanziierung keinen Modulcode ausführt. Den Bytecode umschreiben, unabhängig von Engine-Schaltern, um NaN nach jeder Gleitkomma-Arithmetik oder Präzisionskonvertierung, die eines erzeugen kann, durch das positive kanonische NaN zu ersetzen. `neg`, `abs`, `copysign`, Ladevorgänge, Speichervorgänge und `reinterpret` sind bitweise. Nur an Grenzen zu kanonisieren genügt nicht: `copysign(1, NaN)` macht aus dem nichtdeterministischen Vorzeichen eines NaN eine gewöhnliche Zahl.
4. Operations- und Stack-Messung im selben Durchgang instrumentieren, eine reine Funktion, die alle Plattformen teilen. Jeden Basisblock vollständig vor seiner Ausführung berechnen, eine Operation pro ursprünglicher Instruktion, und Bulk-Memory-Operationen zusätzlich nach Länge (eine Operation pro 8 Bytes). Gewichtete Stack-Slots deutlich unter dem echten Stack-Limit jeder unterstützten Engine begrenzen, damit tiefe Rekursion auf jeder Maschine beim selben Aufruf stoppt. In 0.1.0 wiegt jeder Aufruf 4 Slots plus seine Parameter und deklarierten Lokale (der Operandenstack wird nicht gewogen), und ein Aufrufstack hält höchstens 8.192 Slots, was auch die Tiefe begrenzt (höchstens 2.048 Aufrufe). Zuerst das Stack-Limit der Engine zu erreichen ist ein Match-Fehler. Module werden nie erneut betreten (Abschnitt 5), was Engine-Stackframes zwischen Modulaufrufen begrenzt. Dieselbe Umschreibung exportiert die nicht exportierten veränderlichen Globals des Moduls (etwa einen compilererzeugten Stackzeiger), und die Engine liest und schreibt sie über diese Exporte, um zu speichern, zu laden und zu hashen (Abschnitt 4). Die Umschreibung senkt das deklarierte Speichermaximum auf das Speicherlimit des Moduls (Abschnitt 15.2), damit `memory.grow` über das Limit hinaus bei jeder Engine an derselben Größe scheitert. Ein Speicher, dessen Anfangsgröße das Limit übersteigt, wird zurückgewiesen. Das Maximum bei der Instanziierung zu reservieren, damit ein Host, der es nicht bereitstellen kann, das Match beim Laden scheitern lässt, ist in 0.1.0 nicht umgesetzt.
5. Prüfen, dass die erforderlichen Lebenszyklus-Exporte mit den richtigen Signaturen existieren und dass jeder von der INI referenzierte Modulaktions- oder Handler-Name (`Action=Wasm:name`) in der `vera.actions`-Tabelle des aufgelösten Moduls existiert.
6. `vera.vars`-Deklarationen validieren. Namen müssen innerhalb eines Moduls eindeutig sein, Scope und Sichtbarkeit müssen Tabellenwerte sein, und eine auf Objekte in Sicht beschränkte Sichtbarkeit gilt nur für den Einzelobjekt-Scope. Variablen-IDs in Ladereihenfolge vergeben (Mod, dann Karte), dann INI-Triggerereignisse, Filterklauseln und atomare Aktionen auflösen. Nicht aufgelöste Namen in der Lobby melden.
7. Die in beiden `vera.notify`-Abschnitten der Simulationsmodule deklarierten Benachrichtigungsnamen auf Hash-Kollisionen prüfen (Abschnitt 10). Eine Kollision innerhalb eines Moduls weist dieses Modul zurück. Eine Kollision zwischen Mod- und Kartennamen weist das Kartenmodul zurück. Beide Namen melden. Ein Name, der zu −1 (`0xFFFFFFFF`) hasht, weist sein deklarierendes Modul zurück. Deklarieren beide Quellen denselben Namen, erhalten sie dieselbe ID. Die Quelle im Client-Ereignis `Notify` unterscheidet sie.

**Initialisierung.** Die vom SDK erzeugte Initialisierungsfunktion einmal vor dem ersten Rückruf ausführen. Beim Laden eines Spielstands überspringen. Die Initialisierung darf Namen auflösen, die bis zur aktuellen Regelschicht bekannt sind, Tabelleneinträge abfragen, Meldungen protokollieren und INI-Namen mit `ini_register` registrieren (Abschnitt 6h). Andere Aufrufe geben `Unsupported` zurück (in 0.1.0 schreibt `random` dort 0 und gibt `Ok`). Initialisierung, `on_rules` und `on_scenario_start` erhalten je ein einmaliges Budget größer als das Frame-Budget. Ein Modul, das `on_rules` exportiert, führt seine Initialisierung in seiner Regelschicht aus. Ein Modul ohne `on_rules` führt sie aus, wenn die Module des Szenarios installiert werden, nachdem die Variablen jedes Moduls deklariert sind.

**Fehler**

| Wann | Ergebnis |
| --- | --- |
| Vor einem Match | Ursache in der Lobby zeigen. Ein Match mit diesem Modul kann nicht starten. |
| In `on_rules` | Start verweigern und das Modul benennen, dessen Regel-Schreibvorgänge unvollständig sind. |
| Während eines Matches, auch in `on_scenario_start` (Trap, Budget- oder Tiefenüberschreitung, ungültige Argumente, Schreibaufruf in `on_decide`) | Das Modul auf jeder Maschine im selben Frame deaktivieren. Den Spielern sagen, welches Modul stoppte und warum. |
| Host-Fehler (zu wenig Speicher für die maximale Reservierung, interner Wasm-Engine-Fehler) | Als Match-Fehler behandeln. Die Engine kann nicht feststellen, dass alle Maschinen im selben Frame scheitern. Das Match stoppen und eine Meldung zeigen wie bei einem Desync. |
| In einem Clientmodul (Budget pro Render-Frame überschritten, Trap) | Den Aufruf stoppen, das Modul auf der lokalen Maschine deaktivieren und seinem Spieler Bescheid geben. |

Clients nutzen dieselbe operationsbasierte Messung, die auch auf dem Hauptthread eines Browsers funktioniert.

**Deaktiviertes Simulationsmodul.** Das Match läuft weiter.

- Die von ihm erzeugten Trigger deaktivieren. Andere Trigger (Kartentrigger oder über `Wasm.Tags` gebundene) überspringen nur seine Modulaktionen. Seine eingereihten Modulaktionen und Befehle verwerfen (Abschnitt 6g).
- Sein Glied in der Entscheidungskette überspringen, einschließlich des fehlgeschlagenen Aufrufs. Das vorangehende Ergebnis an das nächste Glied weitergeben, für das erste Glied den nativen Wert.
- Projektile auf seinen modulgesteuerten Flugbahnen wechseln auf eine Gerade zu ihren Zielen.
- Abgeschlossene Wirkungen erhalten, einschließlich Modifikatoren (die normal auslaufen), geschriebener Variablen und Eigenschaften, Regeln, der von ihm erzeugten (deaktivierten) Trigger und der vom fehlgeschlagenen Aufruf bereits erledigten Arbeit.
- Die von ihm registrierten INI-Namen behalten. INI-Verweise darauf werden nicht zu Fehlern. Kein Modul löst seine Modulereignisse mehr aus, andere Quellen können es weiterhin (Abschnitt 6h).
- Jede von ihm beanspruchte Hausdomäne freigeben. Die native KI läuft ab dem nächsten Frame weiter (Abschnitt 6i).
- Seinen Speicher am Punkt des Stopps einfrieren, in Schnappschüssen und im Zustands-Hash, damit Spielstände und Wiederverbindungen ihn reproduzieren.

**Fehlermodell.** Normale Gameplay-Fehler geben einen Status zurück und lassen das Modul weiterlaufen.

| Status | Ursache |
| --- | --- |
| `Gone` | Die Referenz ist 0 oder ihr Objekt existiert nicht mehr. |
| `NotFound` | Ein Name oder eine ID hat keine Entsprechung, auch ein auf der Karte fehlender Wegpunkt. |
| `Refused` | Engineregeln weisen eine Aktion oder einen Schreibvorgang zurück, etwa Bau auf einer belegten Zelle oder Schreiben einer gerade nicht schreibbaren Eigenschaft. Auch das Ziel einer atomaren Aktion kann bei Ausführung ihres Triggers unanwendbar sein (Abschnitt 6b). |
| `Unsupported` | Die Funktion ist in diesem Match abgeschaltet (etwa eine Ares-Aktion ohne Ares), die Engine kennt den Tabelleneintrag nicht, oder der Host-Aufruf ist in diesem Kontext nicht verfügbar. |

- Aufrufe geben ihre Ergebnisse sofort zurück. Schreibvorgänge geben einen Status zurück. Fehlbare Lesevorgänge geben einen Status zurück und schreiben den Wert im selben Aufruf über einen Zeiger in den Modulspeicher. Geld zu lesen gibt (0, Ok) bei Nullstand oder (0, Refused) bei unerlaubtem Lesen. Ein verschwundenes Objekt zu lesen gibt einen leeren Wert und Gone, und das Modul läuft weiter. Stapel-Lesevorgänge brauchen weiterhin einen Aufruf. Signaturen stehen im Anhang.
- Eine von einem Trigger ausgeführte atomare Aktion hat keinen Modulcode, der ihren Status empfängt. `Refused`, `Gone` oder `NotFound` im Spiel protokollieren, die Aktion überspringen und sonst nichts tun.
- Ein fehlerhaftes Modul bei ungültigen Argumenten deaktivieren (auch ungültigen Aktionsargumenten oder von `trigger_create` erkannten Filterklauseln, Abschnitt 6b), bei einem Schreibvorgang in `on_decide` (Abschnitt 6f), bei einem Trap oder Überschreiten des Operations- oder Aufruftiefenlimits.

### 4. Determinismus <a id="4-determinism"></a>

Jede Maschine führt identische Modulbytes aus. Ergebnisse hängen daher nur davon ab, wie die Engine sie ausführt.

- Die Wasm-Feature-Allowlist durchsetzen. Eine Bytecode-Umschreibung (Abschnitt 3) bestimmt NaNs, Operationszahlen und Stack-Limits, unabhängig von Engine-Fuel, NaN-Schaltern oder Stackgröße.
- Backend und Thread sind keine Simulationssemantik. Dasselbe Modul, derselbe Zustand und dieselbe Eingabe ergeben denselben Speicher, dieselben Globals, dieselbe Operationszahl, denselben Stopppunkt und dieselbe Host-Aufrufreihenfolge auf nativen Engines, in Browsern, auf dem Hauptthread und im Simulations-Worker.
- Keine Uhr, keine Host-Entropie, kein WASI bereitstellen. `random(lo, hi)` zieht aus einem dem Modul eigenen Strom, abgeleitet aus Szenarioseed und Modulslot (Mod oder Karte). Modulziehungen verschieben den nativen Strom nie. Ein Modul ohne Ziehungen lässt native Zufallsergebnisse unverändert. Aktionen, die nativen Code ausführen, ziehen aus dem nativen Strom, wie dieser Code es normal täte. Jeder Tabelleneintrag gibt an, ob er aus diesem Strom zieht (`native`). Der native Code bestimmt, wie viele Ziehungen er macht.
- In `on_decide` zieht `random` aus einem Teilstrom, abgeleitet aus (Szenarioseed, Modulslot, Frame, Ereignisart, Erzeugungsseriennummer des Subjekts). Ein fehlendes Subjekt nutzt Seriennummer 0. Das Haus und die `id` des Ereignisses für ein fehlendes Subjekt in den Schlüssel aufzunehmen, damit Produktionsrechte verschiedener Häuser und Typen getrennte Teilstrome haben, ist in 0.1.0 nicht umgesetzt: solche Anfragen einer Art in einem Frame teilen einen Teilstrom. Weitere Anfragen mit demselben Schlüssel im selben Frame setzen diesen Teilstrom fort. Jeder `on_decide`-Aufruf trägt einen Datensatz (Abschnitt 6f), der Host weiß also stets, zu welcher Anfrage eine Ziehung gehört. Die Zahl der Entscheidungsaufrufe ändert nie die Position des Hauptstroms des Moduls.
- **Seed-Ableitung.** Der Hauptstrom des Moduls, Entscheidungsteilströme und native Ströme nutzen verschiedene Domänen-Tags. Tag und jede Komponente getrennt und vollständig mischen, bevor auf die Seed-Breite des Stroms gekürzt wird. Das Kürzen darf den Tag nicht verlieren, und Ströme dürfen nicht durch XOR ihrer Komponenten zusammenfallen.
- Namen (Typ-IDs, Abschnittsnamen, Variablennamen) ASCII-faltend (`A` bis `Z`) ohne Rücksicht auf Groß- und Kleinschreibung vergleichen, passend zur INI-Behandlung von gamemd. Strings überqueren die Grenze in UTF-8.
- Ladezeit-Instrumentierung misst Operationen unabhängig vom von der Engine gelieferten Fuel. Native und Browser-Engines zählen dieselbe Arbeit und stoppen am selben Punkt. Host-Funktionen berechnen dasselbe Budget für erledigte Arbeit (pro gelesener Eigenschaft, geprüftem oder zurückgegebenem Objekt, geprüfter Zelle). Die Schnittstellendefinition legt die Kosten jeder Funktion fest. Aufrufe über variable Datenmengen rechnen in Segmenten vor der Arbeit ab, nie danach. Kosten sind proportional zur tatsächlichen Arbeit der Engine, einschließlich Klauselauswertung und durch Paginierung übersprungener Einträge. Eine Suche prüft nicht mehr Einträge, als das verbleibende Budget des Aufrufers bezahlt. Endet der Durchlauf dadurch vor dem Limit pro Aufruf (Abschnitt 15.4), hat der Aufruf sein Budget überschritten.
- Messeinheiten, Host-Funktionskosten, Standardbudgets und Limits sind pro API-Major-Version fest. Ein Modul innerhalb dieser Grenzen funktioniert in späteren Versionen weiter.
- Positionen, Geschwindigkeiten und andere Gameplay-Werte überqueren die Grenze als Ganzzahlen (Leptons oder rohe Festkommawerte) in `i64`. Brüche und Multiplikatoren nutzen rohe Simulations-Festkomma, `I16F16` (`SimFixed`). Module dürfen intern Gleitkomma nutzen.
- Modulspeicher und seine Größe, veränderliche Globals, Modul-Zufallsströme, ob `on_scenario_start` gelaufen ist und ob das Modul deaktiviert ist, sind Simulationszustand. Sie werden geschnappschusst und gehasht (Abschnitt 15). Zufallsströme, Deaktivierungszustand und die volle Nutzlast eingereihter Datensätze gehen auch in die Mehrspieler-Sync-Prüfung ein. Funktionstabelle und Segmente sind unveränderlich (Abschnitt 3), werden aus den Modulbytes neu aufgebaut und nicht gespeichert. Beim Laden instanziieren, dann Speicher und Globals aus dem Schnappschuss überschreiben. Engine-eigene Variablen, Modifikatoren und Bindungen werden ebenfalls gespeichert und gehasht. Nur an einer Framegrenze speichern, vor jedem Modulaufruf oder jeder Entscheidung in diesem Frame, wenn Instrumentierungszähler, Frame-Nutzung, Entscheidungsteilströme und Kettenzähler ihre Anfangswerte haben und nicht gespeichert werden müssen. Ein künftiges Speichern mitten im Frame muss sie ebenfalls speichern und hashen.
- Simulationsmodule nie aus paralleler oder spekulativer Arbeit aufrufen. Gelieferte Datensätze über Objekte hinweg nach Erzeugungsseriennummer ordnen, unabhängig von der Schleifenreihenfolge der Engine. Entscheidungsanfragen nur dort stellen, wo die Engine Ergebnisse übernimmt, in deterministischer Engine-Reihenfolge (Abschnitt 5).

### 5. Ausführungsmodell <a id="5-execution-model"></a>

Simulationsmodule exportieren [Lebenszyklusfunktionen](0001-wasm-extension-modules-api.md#12-exports) nach Bedarf. Das SDK ruft Modulaktionen über den Dispatch-Schlüssel des Datensatzes auf. Periodische Rückrufe laufen in Registrierungsreihenfolge, wenn `frame % N == 0`.

Simulationsmodule laufen nur während der Simulation. UI, Rendering und Audio lesen übernommene Ergebnisse.

**Modulphase.** Einmal pro Simulationsframe, am Ende des Triggers-Schritts: nach dem Abfragen der Kartentrigger und vor Shroud, Teams, Objektzügen, Fabriken und Haus-Updates. Sie liest alle abgeschlossenen Ergebnisse des vorigen Frames und die Kartentrigger-Ergebnisse dieses Frames. Ihre Schreibvorgänge sind für spätere Schritte und die Sync-Prüfung im selben Frame sichtbar. Der Reihe nach laufen Modifikator-Ablauf, gebündelte Entscheidungen pro Frame, zeitgesteuerte Zustandsrücknahmen, verzögerte Kettentrigger (unten), Abfragen und Timer. Dann besucht sie die Module in Ladereihenfolge, Mod zuerst, dann Karte, und ruft `on_message`, die `on_events`-Stapel und `on_frame`. `on_scenario_start` läuft in der ersten Modulphase und sieht daher keine Ereignisse, die das Abfragen der Kartentrigger dieses Frames auslöst.

Datensätze, die vor dem ersten laufenden Modul eingereiht wurden, werden in diesem Frame geliefert, auch die von früheren Schritten dieser Phase ausgelösten. Datensätze, die während eines laufenden Moduls entstehen, welchem Modul auch immer sie gehören, werden im nächsten Frame geliefert, ebenso Ereignisse aus Objektzügen, Fabriken und Haus-Updates.

**Zustellung.** Ein gewöhnliches (Nicht-Entscheidungs-)Ereignis erreicht ein Modul über einen feuernden Trigger. Jede Modulaktion schreibt einen Datensatz fester Größe in die Warteschlange ihres Moduls, mit der Nutzlast des Ereignisses, das den Trigger feuerte. Filterklauseln vor dem Einreihen prüfen. Ein fehlgeschlagener Filter schreibt nichts. Eingereihte Datensätze in Reihenfolge liefern, nur in der Modulphase, über einen oder mehrere `on_events`-Aufrufe. Es gibt kein separates Ereignis-Abonnement.

- Eingereihte Modulaktionen verwerfen, wenn das Spiel geendet hat oder ihr Trigger deaktiviert oder gelöscht wurde, bevor die Zustellung dieses Moduls im Frame beginnt. Dieser Moment legt die in diesem Frame zu liefernden Datensätze fest. Einen Trigger während der Zustellung zu deaktivieren oder zu löschen betrifft nur Datensätze für spätere Frames, das Ergebnis hängt also nicht davon ab, welche Datensätze einen Stapel teilen.
- Ein vor der Zustellung gestorbenes Objekt liest sich als verschwunden. Sein Handle kann nie ein anderes Objekt benennen. Ereignisse, deren Subjekt vor der Zustellung verschwinden kann (Tod, tödlicher Schaden, Schaden, Überrollen, Detonation), tragen den Ort zum Zeitpunkt des Ereignisses, damit das Modul kein verschwundenes Subjekt lesen muss, um ihn zu erhalten.
- Ist das Subjekt eines gebundenen Triggers beim Auslösen des Ereignisses bereits verschwunden (etwa ein waffenkundiges `Detonated` nach dem Tod seines Schützen), bleibt das Subjekt-Handle im Datensatz. Es liest sich als verschwunden. Das Triggerhaus ist das letzte Haus des Subjekts (für Projektilereignisse das Start-Haus), und die Instanz gehört zu diesem verschwundenen Subjekt.

**Reihenfolge.** Über Objekte hinweg Datensätze eines Stapels und Trigger, die nach einer Stapelübernahme feuern, nach Erzeugungsseriennummer des Subjekts sortieren. Umsortieren oder Parallelisieren von Engine-Schleifen ändert diese Reihenfolge nicht. Entscheidungsanfragen sind synchron und kommen in deterministischer Übernahmereihenfolge an. Diese Reihenfolge stimmt auf jeder Maschine überein, kann sich aber zwischen Engine-Versionen ändern (Abschnitt 6f). Innerhalb eines Objekts Aufrufe in der Reihenfolge ausführen, in der die Engine sie auslöst, was ebenfalls je Engine-Version variieren kann. Datensätze mit Subjekt 0 (Haus- und Logiktrigger sowie Zelltrigger, deren Ereignis kein Subjekt hat) kommen zuerst, in Feuerreihenfolge der Trigger-Laufzeit.

**Übernahmepunkte, Stapel und parallele Arbeit.** Ein Modul nie aus parallelem oder spekulativem Code aufrufen. Parallele oder vorberechnete Arbeit (spekulative Zielwahl, Pfadsuche-Stapel, Verfolgungsbewertung) erzeugt Kandidaten, die der Objektzug übernehmen oder verwerfen kann. Solche Arbeit löst keine Ereignisse aus und stellt keine Entscheidungsanfragen.

- Ereignisse bei Ergebnisübernahmen auslösen. Schaden, Feuern und Projektilschritt werden einzeln im Zug jedes Objekts übernommen. Ihre Ereignisse nach jeder Übernahme auslösen.
- Übernimmt die Engine einen Stapel gemeinsam, etwa Produktionsrechte für alle Häuser in einem Frame, gilt der Stapel als eine Berechnung. Seine VERA-Ereignistrigger unmittelbar nach der Übernahme im selben Frame feuern, vor der nächsten Phase. Seine Entscheidungsereignisse vor der Übernahme entscheiden, eine Anfrage und ein Glied nach dem anderen in definierter Reihenfolge (Abschnitt 6f).
- Modifikator-Ablauf seriell nach Ablauf-Frame abarbeiten, außerhalb paralleler Arbeit (Abschnitt 15).

**Kein Wiedereintritt.** Solange ein Modulaufruf auf dem Stack liegt, ruft die Engine dieses Modul nie erneut auf. Von diesem Aufruf erreichte Berechnungen überspringen sein Glied in einer Entscheidungskette und nutzen den vorigen oder nativen Wert. Schaden aus den eigenen Aktionen eines Moduls umgeht daher seine eigenen `TakeDamage`- und `DamageIncoming`-Handler (sein Schild absorbiert keinen Schaden, den es selbst austeilt). Ereignisse aus seinen Aktionen feuern Trigger und reihen Modulaktionen wie gewohnt ein. Andere Module können laufen. So kann eine direkt vom Mod-Modul ausgeführte Aktion einen Entscheidungs-Handler des Kartenmoduls erreichen.

**Aktionszeitpunkt**

- Standard- und atomare Aktionen (Abschnitt 6b) laufen, wenn der Trigger feuert, wie Standardaktionen im Originalspiel, auch wenn der Trigger eine Modulaktion enthält. Nur Modulaktionen einreihen. Für [Standard A, Modul B, atomar C] laufen A und C zuerst und B später in diesem Frame. Für strenge Reihenfolge alle Aktionen im Modulcode umsetzen und `action` für jede Standardaktion nutzen.
- Modulcode führt `action`, Eigenschaftsschreibvorgänge, `modify` und `var_set` sofort aus.
- `order` reiht nur ein. Der Befehl wird im Befehlsschritt des nächsten Frames ausgeführt (Abschnitt 6g).
- Ein Trigger, der während laufenden Modulcodes feuert, führt seine Standard- und atomaren Aktionen sofort aus. Seine Modulaktionen, auch die eines anderen Moduls, für die Modulphase des nächsten Frames einreihen, um Modulschleifen im selben Frame zu verhindern.

**Sichere Punkte.** Jedes neue VERA-Zustellereignis nach einer Berechnung auslösen (`TakeDamage` nach der Schadensübernahme), vor einer Berechnung (`HouseTransfer` vor der Übergabe) oder unmittelbar nach einer Stapelübernahme. Standard- und atomare Triggeraktionen an diesem Punkt sofort ausführen. Nach einem vor einer Berechnung ausgelösten Ereignis die Berechnung erneut prüfen.

- Nach `HouseTransfer` die Übergabe abbrechen und `HouseTransferred` nicht auslösen, wenn eine Aktion das Objekt bereits entfernt oder sein Haus geändert hat.
- `FatalDamage` nach der Übernahme tödlichen Schadens und vor der Todesverarbeitung auslösen. Mit dem Tod nur fortfahren, wenn das Objekt noch existiert und der Schaden tödlich bleibt. Eine Aktion kann es geheilt oder einen `Unkillable`-Modifikator hinzugefügt haben.

Zustellereignisse berichten, was bereits geschehen ist. Eine Modulaktion kann ein natives Ergebnis wie den Tod nicht aufhalten. Zum Eingreifen ein Entscheidungsereignis (Abschnitt 6f), einen Modifikator (`Unkillable`) oder eine Standard- oder atomare Aktion auf ein vor der Berechnung ausgelöstes Ereignis (`FatalDamage`, `HouseTransfer`) nutzen.

**Ketten.** Unmittelbare Aktionen können innerhalb eines Frames verketten. Schaden löst `TakeDamage` aus, dessen Trigger über eine atomare Aktion Schaden austeilen und `TakeDamage` erneut auslösen kann.

- Betrifft eine Kette einen Modultrigger, ein neues VERA-Ereignis oder eine atomare Aktion, ihre Tiefe begrenzen, über den ganzen Aufrufstack über Module hinweg gezählt, und die Zahl solcher Auslösungen pro Frame, getrennt je Quelle (Mod, Karte) gezählt. Ein Trigger, der zwei weitere feuert, könnte sonst 2^Tiefe Auslösungen erzeugen. Die erste Auslösung aus einem Engine-Ereignis oder aus einer direkt von Modulcode ausgeführten Aktion sowie eine aus dem vorigen Frame verzögerte Auslösung beginnen Ketten und zählen nicht. Abschnitt 15.4 nennt die Vorschau-Grenzen. Erschöpft eine Quelle ihre Zahl, betrifft das die andere nicht. In 0.1.0 nicht umgesetzt: eine Zählung pro Frame deckt beide Quellen ab (die Grenze für ausstehende verzögerte Auslösungen gilt je Quelle).
- Einen Trigger verzögern, der eine der Grenzen überschreiten würde. Jede Quelle hat eine Grenze für ausstehende verzögerte Auslösungen: darüber das Modul deaktivieren und melden oder, wenn die Quelle kein laufendes Modul hat, den Überschuss verwerfen und einmal melden. Einen verzögerten Trigger mit seiner vollständigen ursprünglichen Nutzlast, einschließlich des Hauses des Ereignisses, zu Beginn der Modulphase des nächsten Frames feuern, vor eingereihten Aktionen. Standard- und atomare Aktionen dann ausführen und Modulaktionen in den Stapel jenes Frames aufnehmen. Verwerfen, wenn er inzwischen deaktiviert oder gelöscht wurde. Filter erneut prüfen und das aktuelle Haus des Subjekts nehmen. Aktionen auf ein verschwundenes Subjekt geben `Gone`. Ausstehende verzögerte Trigger speichern und hashen.
- Ketten, die nur aus Standardereignissen und Standardaktionen bestehen, laufen wie im Originalspiel, ohne Verzögerung (Ziel 5).

**Hochfrequente Ereignisse brauchen Bindungen.** Schaden, Feuern, Treffer, Projektildetonation, Überrollen und Befehlsausführung sowie objekt- oder typgebundene Entscheidungsereignisse feuern nur für die entsprechenden Bindungen (Abschnitt 6a). Es gibt kein Abonnement aller Objekte. Das ist eine harte Engine-Grenze (Abschnitt 15).

**Spielstände.** Modulspeicher aus dem Schnappschuss wiederherstellen. Weder Initialisierung noch `on_scenario_start` laufen erneut. Es gibt kein `on_load`. Referenzen im Modulspeicher benennen weiterhin dieselben Objekte, weil Handles Erzeugungsseriennummern unabhängig von Speicherplätzen sind.

**Budgets.** Jedes Modul erhält ein Operationsbudget B pro Frame, unabhängig von der Datensatzzahl des Frames und festgelegt für die langsamste unterstützte Plattform (Abschnitt 15). In größeren Schlachten kommen mehr Datensätze unter demselben Budget an. Überschussarbeit auf spätere Frames verschieben. B ist sowohl die Schwelle zum Start eines Aufrufs als auch das Limit eines Aufrufs.

- Host-Aufrufe für erledigte Arbeit berechnen (Abschnitt 4). Von Filterklauseln ausgewertete abgeleitete Eigenschaften und der `ProductionAllowed`-Stapel pro Frame ziehen ebenfalls aus B. Andere Entscheidungen haben eigene Budgets (unten).
- In der Modulphase startet der erste `on_message`- oder `on_events`-Aufruf des Frames (eine feste Höchstzahl Datensätze, innerhalb der Kapazität des Zustellbereichs) immer, damit ein `ProductionAllowed`, das B aufbraucht, die Zustellung nicht aufhält. Einen weiteren nur starten, solange die Nutzung dieses Frames unter B liegt. Sonst bleiben sie eingereiht und gehen im nächsten Frame zuerst, nach den Rückstandsregeln unten. `on_frame` wie gewohnt in jedem Frame aufrufen, auch bei aufgebrauchtem B. Jeder Aufruf darf für sich bis zu B nutzen, **nie durch frühere Nutzung im Frame verringert**, der schlechteste Frame bleibt also unter 3B plus dem Limit eines Entscheidungsaufrufs plus den Entscheidungsbudgets.
- Entscheidungsaufrufe haben ein eigenes Budget pro Frame, das Modulphasenarbeit nicht verbraucht. Ein Rückstand würde sonst jedes Kampf-Veto, etwa ein Schild, für den ganzen Frame deaktivieren. Nur aufrufen, solange die Nutzung darunter liegt, mit einem festen Limit pro Aufruf. Ist es aufgebraucht, das Glied des Moduls in Entscheidungsketten für den Rest des Frames überspringen, den vorigen Wert durchreichen und die Zahl der Übersprungenen im Kosten-Overlay melden. Es gibt zwei Ausnahmen. Eine `ProductionAllowed`-Anfrage, die aus Budgetmangel nicht gestellt wurde, behält ihr letztes zwischengespeichertes Ergebnis, damit ein Veto nicht mit dem Budget erlischt. `Defeat` hat ein eigenes Budget. Ist es aufgebraucht, in diesem Frame kein Haus besiegen und im nächsten Frame erneut fragen.
- Einen Aufruf nie mittendrin verzögern. Einen Aufruf stoppen und das Modul deaktivieren (Abschnitt 3) nur, wenn dieser Aufruf für sich ein ganzes B nutzt (bei Entscheidungen das Limit pro Aufruf). Frühere Nutzung im Frame macht einen normalen Aufruf nie zum Fehler.
- Die pro Modul und Frame gelieferten Datensätze deckeln. Durch Deckel oder Budget zurückgehaltene Datensätze in Reihenfolge halten, speichern und hashen und im nächsten Frame zuerst liefern. Ein kurzer Schwall verzögert ein Modul. Übersteigt der Rückstand eine feste Zahl von Frames an Datensätzen, das Modul deaktivieren und dem Spieler sagen, dass es nicht mithalten kann.
- Abschnitt 15.4 nennt die Werte.
- Ein Frame ohne `on_frame`, ausstehende Datensätze, Nachrichten oder Entscheidungsanfragen löst keinen Modulrückruf im Match aus.

### 5a. Sprachen und SDKs <a id="5a-languages-and-sdks"></a>

Der Modulvertrag ist die Wasm-Schnittstelle aus Funktionen und Tabellen im Anhang. Jeder Compiler, der ein Modul erzeugt, das die Ladevalidierung besteht, kann sie anzielen. Die Engine behandelt jedes Modul gleich.

- **Offizielle SDKs: TypeScript und Rust.** Beide aus derselben Schnittstellendefinition und denselben maschinenlesbaren Tabellen erzeugen (Abschnitt 12), mit identischen Fähigkeiten und sprachgerechten Namen. Sie zusammen mit der API versionieren. Jedes enthält Vorlagen, einen Baubefehl, Watch-Modus und Beispiele. In 0.1.0 ist das Rust-SDK von Hand geschrieben (Tests prüfen seine Konstanten gegen die Tabellen der Engine) und kommt mit Beispielmodulen und -mods. Rust-Vorlagen und Watch-Modus bleiben unumgesetzt. Das TypeScript-SDK erzeugt seine numerierten Tabellen und Ereignis-Sichten aus dem Rust-SDK. Sein Befehl `vera20k` bietet `init`, `build`, `watch` und `generate`.
- Das SDK erzeugt benannte Felder je Ereignisart und liest Zustellungsdatensätze an Ort und Stelle. Trigger nutzen `.immediate()` für unmittelbare Aktionen, `.enqueue()` für eingereihte Rückrufe und `.decideSync()` für synchrone Entscheidungen (`decide_sync` in Rust). Die von jedem Wrapper gemachten Host-Aufrufe stehen in der [SDK-Zuordnung](0001-wasm-extension-modules-api.md#3-sdk-mappings).

- **TypeScript-SDK.** TypeScript vorab nach Wasm kompilieren und das Modul klein genug halten, um es in eine Karte einzubetten. Das SDK pinnt AssemblyScript 0.28.20. Seine Nutzung für Version 1 bleibt den Abnahmekriterien in offener Frage 2 unterworfen. Es ist nicht volles TypeScript: `tsc` dient Editoren und Typprüfung, AssemblyScript definiert die numerische Semantik, und synchrone Entscheidungs-Handler dürfen nicht allokieren. Die API nutzt die Schnittmenge von TypeScript und AssemblyScript.
  - Kein `any`, keine Unions außer `T | null`, keine Rückrufe, die äußere Variablen erfassen, kein `try`/`catch`.
  - Gruppierte Argumente als konstruierte Klassen oder Builder übergeben, ohne strukturelle Objekttypen oder Objektliterale.
  - Referenzen sind reine `i64`-Werte ohne Methoden oder Objektallokation pro Referenz. In AssemblyScript würde ein Accessor wie `t.health` ein Objekt pro Referenz erfordern. Namensraumfunktionen nehmen die Referenz zuerst, etwa `Techno.health(t)` oder `Techno.setMission(t, Mission.Hunt)`.
  - Jede Referenz ist kleiner als 2^53, damit ein SDK auf Basis einer JavaScript-Engine sie als Zahl speichern kann.
  - Das SDK liefert Typaliase für `i64`, `i32`, `f32` und Referenzen (`Techno`, `House`, `Node` usw.). Sein `tsconfig` schließt `lib.dom` aus und vermeidet so eine Kollision mit DOM-`Node`.
  - Top-Level-Code wird die Initialisierungsfunktion (Abschnitt 3).

  Dieselbe Quelle lässt sich mit `tsc` typprüfen und mit AssemblyScript kompilieren. Baubare Beispiele liegen unter `wasm-sdk/examples/typescript`.
- **Rust-SDK.** Gedacht für Autoren, die volle Kontrolle und höhere Leistung suchen. Auch die eigenen Kompatibilitätstests der Engine nutzen es. Referenzen sind Newtypes und können Methoden wie `techno.health()` haben.
- **Build-Ausgabe.** Die Baubefehle beider SDKs erzeugen Module, die die Ladeprüfungen bestehen. Kompiliert das TypeScript-SDK mit AssemblyScript, exportiert es Top-Level-Code als Initialisierungsfunktion, statt einen `start`-Abschnitt zu erzeugen, gibt keinen Standardimport `env.abort`, `env.trace` oder `env.seed` aus und schreibt die `vera.*`-Abschnitte nach dem Kompilieren. Nutzt ein Rust-Modul die Standardbibliothek, führt das Rust-SDK nach dem Bau wasm-opt aus, um die von der vorkompilierten Standardbibliothek eingebrachte Referenztyp-Kodierung in eine erlaubte Kodierung umzuschreiben. `no_std`-Module überspringen diesen Schritt. Das Rust-SDK 0.1.0 und seine Beispiele sind `no_std`, und der wasm-opt-Schritt ist nicht umgesetzt. Selbst in einem `no_std`-Modul bringt `core::fmt` eine Kodierung ein, die die Ladeprüfungen zurückweisen.
- **Andere Modsprachen.** C, C++, Python, .NET (auch C#), Go, Ruby, Elixir, Perl und Zig können dieselbe ABI anzielen. Jede Toolchain muss ein Wasm-Kernmodul erzeugen, das die Beschränkungen aus Abschnitt 3 erfüllt, mit Importen und Exporten passend zu den Anhangssignaturen. Community-SDKs können Wrapper aus den Tabellen in Abschnitt 12 erzeugen. Toolchains, die einen Interpreter oder eine Laufzeit brauchen, müssen ihn ins Modul aufnehmen und die Import- und Größenlimits unten erfüllen.
- **Importe.** Module dürfen nur `vera:*`-Schnittstellen importieren. Die Engine bietet kein WASI, und das Projekt liefert keine WASI-Shims. Eine Sprache, deren Laufzeit WASI-Uhren, Zufall oder Dateien braucht, ist nur nutzbar, wenn ihre eigene Toolchain diese Importe entfernt.
- **Größe und Features.** Ein Compiler, der Wasm GC oder ein anderes abgelehntes Feature anzielt (Abschnitt 3), erzeugt ein Modul, das die Validierung nicht besteht. Das betrifft einige Kotlin-, Dart- und Java-Toolchains. Eine Toolchain, die eine große Laufzeit oder einen Garbage Collector in jedes Modul packt, kann die Einbettungslimits von Karten überschreiten. Autoren wählen die Toolchain.

**Host-Werkzeuge.** Eigenständige Werkzeuge können Wasmtime mit den folgenden Bindungen einbetten. [Wasmtime-Einbettungsdokumentation](https://docs.wasmtime.dev/lang.html)

| Hostsprache | Wasmtime-Einstiegspunkt |
| --- | --- |
| Rust | Crate `wasmtime` |
| C | Header `wasm.h`, `wasi.h`, `wasmtime.h`, baubar mit CMake |
| C++ | Header `wasmtime.hh` |
| Python | PyPI-Paket `wasmtime` |
| .NET | NuGet-Paket `Wasmtime` |
| Go | `wasmtime-go` |
| Ruby | Gem `wasmtime` |
| Elixir | Hex-Paket `wasmex` |
| Perl | `Wasm::Wasmtime` in der CPAN-Distribution `Wasm` |

### 6. Fünf Konzepte <a id="6-five-concepts"></a>

| Konzept | Funktionen | Anhangstabelle |
| --- | --- | --- |
| Objekte und Eigenschaften | `get`, `get_many`, `set`, `modify`, `unmodify`, `find`, `rules_get`, `rules_set` | [Eigenschaften](0001-wasm-extension-modules-api.md#7-properties) |
| Variablen | `var_get`, `var_set`; Deklarationen in `vera.vars` | [Benutzerdefinierte Abschnitte](0001-wasm-extension-modules-api.md#custom-sections) |
| Ereignisse, auch entscheidbare | `trigger_create`, `trigger_remove`, `trigger_bind`, `trigger_unbind`; Exporte `on_events` und `on_decide` | [Ereignisarten](0001-wasm-extension-modules-api.md#4-event-kinds) |
| Aktionen | `action`, `send_notify`, `order` | [Aktionsarten](0001-wasm-extension-modules-api.md#5-action-kinds) |
| UI-Knoten (Client) | `client_node_create`, `client_node_remove`, `client_node_find`, `client_set`, `client_set_bytes` | [Clientknoten](0001-wasm-extension-modules-api.md#710-client-nodes) |

Die Infrastrukturfunktionen sind `frame`, `random`, `log`, `has_kind`, `lookup`, `name_of` und `ini_register` (Abschnitt 6h).

- Die Funktionen bilden eine eingefrorene Schnittstelle fester Größe. Ereignisarten, Aktionsarten, Eigenschaften, Namensarten, Knotenarten und andere Aufzählungen sind Tabellen. Minor-Versionen dürfen Einträge anhängen, aber nie bestehende ändern oder löschen. Module nutzen `has_kind(table, id)`, um Verfügbarkeit zu prüfen und auf älteren Engines zurückzufallen.
- Jede Standard- oder atomare Aktion ruft die bestehende Umsetzung dieser Operation in der Engine auf. Jeder Eigenschaftsschreibvorgang läuft durch seinen bestehenden Eigentümer.
- Entscheidbare Ereignisse nutzen Spielkonzepte als Namen (`TakeDamage`, `TargetChanged`), ihre Namen überstehen also Refactorings nativer Funktionen.
- Für sehr häufige Entscheidungen Daten nutzen. Zielpriorität mit einem Modifikator auf `TargetPriorityMultiplier` anpassen und mit `TargetChanged` kombinieren. Entscheidungsaufrufe pro Vorkommen für seltenere Entscheidungen reservieren.

Jede Aktion bittet einen bestehenden Eigentümer um eine Spieloperation. Module setzen Aktionen für komplexeres Verhalten zusammen.

**Positionen.** Aktionen akzeptieren Zielzellen, Spawnpunkte und Ziele. Positionseigenschaften von Objekten sind schreibgeschützt. Teleports, Bewegungsaktionen und Bewegungsmissionen ändern die Position. Stufe 4 in Abschnitt 9 erlaubt, eine Projektilposition zu setzen, vorbehaltlich der Engine-Klemmen und normaler Kollisionsprüfungen.

### 6a. Auslöser, Ereignisse, Filterklauseln und Aktionen <a id="6a-triggers-events-filter-clauses-and-actions"></a>

Ein Trigger hat mindestens ein Ereignis. Alle Ereignisse müssen zutreffen, damit er feuert. Jedes Ereignis darf Filter haben. Wiederholungsmodi folgen dem Originalspiel. Ein Trigger braucht eine Aktion oder einen Entscheidungs-Handler. Ein Trigger mit nur einem Entscheidungs-Handler darf null Aktionen haben und muss genau ein entscheidbares Ereignis haben (Abschnitt 6f). In 0.1.0 kann ein Trigger mit Entscheidungs-Handler keine unmittelbaren Aktionen haben: `trigger_create` gibt `Unsupported` zurück (Abschnitt 6f).

**Abonnements.** Module erhalten Ereignisse ausschließlich über Trigger aus drei Quellen:

- Code nutzt `trigger_create`, um Ereignisse, Filter und Aktionen anzugeben, und `trigger_bind`, um den Trigger an ein Objekt, einen Typ, eine Waffe, einen Gefechtskopf oder Projektiltyp oder eine Zelle zu binden.
- Mod-INI nutzt `Wasm.Tags`, um Trigger eines Tags an einen Typ zu binden (Abschnitt 2).
- Kartentrigger nutzen Aktionsart 1036 (`Module`) in `[Actions]`, mit Parametertyp 4 und dem Modulaktionsnamen als Parameter 2, etwa `1036,4,giPanic,0,0,0,0,A`. Der Name löst zum Kartenmodul auf. `mod.name` und `map.name` wählen die Quelle. Mit Präfix hat er höchstens 31 Bytes ASCII ohne Kommas, Semikolons oder Leerraum. `Wasm:name` gilt nur für benannte Abschnitte, da das Artfeld in `[Actions]` numerisch sein muss. In 0.1.0 nicht umgesetzt: Kartentrigger können noch keine Modulaktionen aufrufen.

Trigger dürfen jederzeit erzeugt, entfernt, gebunden oder gelöst werden. Die Eigenschaft `Enabled` aktiviert oder deaktiviert sie.

**Bindungen.** Objektereignisse werden nur für gebundene Objekte ausgelöst:

- Das Objekt selbst hat eine Bindung, sein Typ hat eine (über `Wasm.Tags` oder eine Typbindung), oder sein eigener Tag enthält den Trigger.
- Waffenereignisse (`Fire`, `HitTarget` und `Detonated`) gelten auch für Objekte, die eine gebundene Waffe, einen Gefechtskopf oder Projektiltyp nutzen. Eine Waffenbindung gilt für jeden Schützen, der diese Waffe nutzt, unabhängig vom Typ des Schützen. Das Subjekt ist der Schütze.

  ```ini
  [RedEye2]                   ; eine Waffe
  Wasm.Tags=MissileFiredTag   ; jeder Schütze mit RedEye2 löst seinen Fire-Trigger aus
  ```

- Hochfrequente Ereignisse (Schaden, Feuern, Treffer, Projektildetonation, Überrollen und Befehlsausführung) haben kein Abonnement aller Objekte. Werden alle Objekte gebraucht, bindet `bindAllTypes` des SDK den Trigger einzeln an jeden Typ, was die Kosten ausdrücklich macht. Das Kosten-Overlay markiert diese Bindungen (Abschnitt 13).
- Code darf einen Trigger nur für Ereignisse an eine Zellenreferenz binden, die in [Anhang 4.1](0001-wasm-extension-modules-api.md#41-stock-events-061) für Zellbindung markiert sind. Eine Zellbindung für andere Ereignisse ist ein ungültiges Argument. Karten-CellTags behalten ihr Standardverhalten.
- Globale, objektunabhängige Ereignisse (Hausereignisse, Logikereignisse, `Timer`, `SuperWeaponLaunched`) brauchen keine Bindung.
- Ein typgebundener Trigger führt auf jedem gebundenen Objekt eine eigene Instanz aus (Abschnitt 7).

**Ereignisarten.**

- **Zugestellte Ereignisse** treten zu einem bestimmten Zeitpunkt ein, etwa Schadennahme, Feuern oder Zerstörung. Der Trigger feuert in diesem Moment. Seine Standard- und atomaren Aktionen laufen sofort, seine Modulaktionen gehen mit der Ereignisnutzlast in die Warteschlange (Abschnitt 5). Neue VERA-Zustellereignisse werden an sicheren Punkten ausgelöst (Abschnitt 5).
- **Abgefragte Ereignisse** beschreiben eine Bedingung, etwa Gesundheit unter einem Schwellwert, Geld über einem Schwellwert oder eine Variable gleich einem Wert. Die Engine prüft die Bedingung nativ im Intervall des Triggers, mit einer Untergrenze für den Objekt-Scope (Abschnitt 15.4). Er feuert beim Übergang zu wahr und kann erst wieder feuern, wenn eine Prüfung die Bedingung falsch findet. Objekte werden in Frames geprüft, in denen `frame % interval == serial % interval`, mit der Erzeugungsseriennummer des Objekts. Hausabfragen nutzen stattdessen den Index im Haus-Array. Das zugestellte Ereignis `Timer` ist unversetzt und feuert einmal pro Periode, gemessen vom Erzeugungsframe des Triggers.
- Gewöhnliche Eigenschaften nutzen `PropertyPoll`. Um `HealthPercent < 30` alle 15 Frames zu prüfen, bietet das SDK `Trigger.onProperty(Prop.HealthPercent, Op.Lt, 30, 15).bind(E1).enqueue(onLowHealth).done()`. Die Engine liest die Eigenschaft direkt und verfolgt Bedingungsübergänge. Anhang 4.4 listet Ereignisse, die zusätzliche Parameter, zusammengesetzte Berechnungen oder Timer-Rücksetzungen bei Schreibvorgängen brauchen.
- **Entscheidbare Ereignisse** sind in der Ereignistabelle markiert. Ein Trigger mit Entscheidungs-Handler fragt das Modul am Entscheidungspunkt synchron (Abschnitt 6f).
- Jedes Ereignis benennt das Objekt, an dem es hängt (das Subjekt), und jedes weitere beteiligte Objekt, etwa Angreifer, Ziel, Transporter oder Produzent.
- Datensatzwerte sind Ganzzahlen oder Referenzen. Schaden ist eine Ganzzahl wie im Originalspiel. Die Simulations-API hat keine Gleitkommawerte.

**Filterklauseln.** Ein Ereignis akzeptiert bis zu N Klauseln (Abschnitt 15.4), und alle müssen zutreffen (UND).

- Eine Klausel hat die Form `Subject|Other|House .property Operator Wert` oder `Var(scope,name) Operator Wert`. Die Operatoren sind `=`, `!=`, `<`, `<=`, `>` und `>=`; der Wert ist konstant. `House` ist das Haus des Triggers: Nutze das in seiner Definition angegebene Haus, wenn es nicht null ist, sonst den aktuellen Eigentümer des Subjekts. Ohne Subjekt (globales Ereignis) das neutrale Haus der Karte (`Neutral`).
- Die Engine prüft Klauseln nativ, bevor sie einen Datensatz einreiht. Fehlschlagende Ereignisse werden nie zugestellt. Gewöhnliche Eigenschaftsklauseln sind kostenlos gegen das Budget des Moduls. Das Auswerten abgeleiteter Eigenschaften wie `NearbyEnemyCount` und `TargetInRange` berechnet ihre Kosten dem besitzenden Modul (Abschnitt 5).
- `find` nutzt dasselbe Klausellayout (Abschnitt 6c).
- INI-Beispiele sind `Where1=Subject.HealthPercent<30` und `Where2=Var(Subject,Panicked)=0`. Siehe „INI-Format“ unten.
- Häufige berechnete Bedingungen werden abgeleitete Eigenschaften, etwa `NearbyEnemyCount` und `TargetInRange`. Andere Bedingungen als `if`-Anweisungen im Code schreiben. Disjunktion, objektübergreifende Vergleiche und Zählen im Code umsetzen.
- Variablenereignisse von Red Alert 2 (27, 28, 36, 37) bleiben verfügbar.

**INI-Format.** Typbindungen von Mods nutzen benannte Abschnitte, Kartentrigger die Standard-Komma-Kodierung. Keine ersetzt die andere. `Wasm.Tags` in einer Karte wird mit Warnung ignoriert, und `[Events]` und `[Actions]` einer Karte nehmen keine Filterklauseln.

- Abschnitte beginnen mit `Vera`. Modulpolitik, Einbettung, Aufrufe nach Namen und der Typbindungsschlüssel nutzen `Wasm`: `[VeraWasm]`, die beiden Pack-Abschnitte, `Wasm:name` und `Wasm.Tags`. Entwürfe 0.0.16 bis 0.0.25 nannten den Bindungsschlüssel `Vera.Tags`; die Engine liest `Wasm.Tags`.
- Triggerabschnitte akzeptieren nur die Schlüssel im Anhang. Ein unbekannter Schlüssel, ein wiederholter Schlüssel, beide Formen eines Schlüssels (numeriert und unumeriert), eine Lücke in der Numerierung von `Event<n>` oder `Action<n>` oder ein nicht auflösbarer Name verweigert das Match unter Nennung von Abschnitt und Schlüssel. Die Numerierung beginnt bei 1, was ein unumerierter Schlüssel bedeutet.
- Ein Textargument muss zuletzt stehen und nimmt den Rest, der Kommas, aber keine Semikolons enthalten darf.
- Eine physische Zeile samt Schlüssel hat höchstens 511 Bytes. Ein überlanger VERA-Schlüssel ist ein Fehler und wird nie abgeschnitten.
- `Event=Wasm:name` lauscht auf ein registriertes Modulereignis. `Action=Wasm:name(target,text)` ist eine Modulaktion mit Ziel und Argumenttext. Das erste Argument ist ein `ActionTarget`-Name (darf leer sein, Standard `Subject`). Alles danach bis zur letzten schließenden Klammer geht unverändert an das Modul und darf Kommas enthalten (Abschnitt 6h). `Decide=Wasm:name` nimmt keine Argumente.
- Ohne Modul darf ein Mod Variablen in `[VeraVars]` in `rulesmd.ini` deklarieren, etwa `Panicked=Object,Private,0` (Scope, Sichtbarkeit, Standard, wie in `vera.vars`). Sie teilen eine Tabelle mit den Variablen des Mod-Moduls, INI zuerst in Dateireihenfolge, dann das Modul. Ein doppelter Name verweigert das Match. Karten können mit diesem Abschnitt keine Variablen deklarieren. `[VeraVars]` ist in 0.1.0 nicht umgesetzt.

Standard-, atomare und KI-Aktionen laufen, wenn der Trigger feuert. Modulaktionen werden zur Zustellung eingereiht. Siehe das [Bindungsbeispiel](#binding-a-trigger-to-a-type) und die [Ereignistabellen](0001-wasm-extension-modules-api.md#4-event-kinds) für Felder, Bindungsumfang und Versionsstufen. Module halten historische Werte in Variablen oder Modulspeicher. Die INI liefert keine Recorder, Operatoren oder Ausdrücke für historische Werte.

### 6b. Aktionen <a id="6b-actions"></a>

Die [Aktionstartentabellen](0001-wasm-extension-modules-api.md#5-action-kinds) listen Standardaktionen 0..145 (plus 146..149 bei aktivem Ares), atomare, KI- und Modulaktionen nach Nummer. Eine Art hat zwei Verwendungen:

- Modulcode führt `action(kind, target, params, len)` direkt gegen eine ausdrückliche Objekt-, Haus-, Zell- oder Projektilreferenz aus. Trigger-, Tag- und Teamreferenzen stehen in `other` in den Parametern. Aktionen, die Objekte erzeugen, geben das Handle des neuen Objekts zurück. Andere Aktionen geben einen Wert von 0 zurück. Beide geben den Status im selben Aufruf zurück.
- Die Aktionsliste eines Triggers enthält dieselbe Art mit einem Zielselektor und Parametern ([Triggerdefinition](0001-wasm-extension-modules-api.md#fixed-layouts)).

Gesundheit, Rang oder Munition direkt zu setzen hat einen Schreibvertrag. Code nutzt `set` auf der Eigenschaft, und ein Trigger kodiert denselben Schreibvorgang mit `SetProperty`. Beide laufen durch denselben Zustandseigentümer. Das SDK darf benannte Eigenschafts-Setter erzeugen. Inkremente, Schadenszurechnung und zur Triggerzeit aufgelöste Argumente haben eigene Gameplay-Semantik und behalten ihre Aktionen.

**Atomare Aktionen** sind augenblickliche Spieloperationen, jede mit einem Eigentümer: eine Waffe feuern, eine Superwaffe starten, Schaden verursachen, töten, entfernen, ein Objekt erzeugen, teleportieren, einen Gefechtskopf detonieren, eine Variable schreiben, eine Eigenschaft ändern oder das Spiel für ein Haus beenden, unter anderem ([Anhang 5.3](0001-wasm-extension-modules-api.md#53-atomic-actions)). Schaden folgt Gefechtskopf- und Panzerungsregeln und nimmt eine Quelle für Abschussgutschrift und Veteranenstatus. Gesundheit direkt zu setzen gibt keine Gutschrift. Teleport auf eine belegte Zelle folgt der festgelegten Regel, eine nahe Zelle zu wählen oder zu scheitern.

Triggeraktionen wählen ihr Ziel mit `ActionTarget`:

- `Subject` (Standard): das Subjekt des Ereignisses.
- `Other`: das andere Objekt im Ereignis.
- `TagHolder`: das Objekt, das den Tag des Triggers hält, die Zelle bei einem CellTag, oder das Objekt, das das Ereignis bei einem gebundenen Trigger auslöst.
- `Projectile`: das Projektil im Ereignis.
- `House`: das Haus in den Parametern, bei 0 auf das Triggerhaus zurückfallend.
- `Cell`: die Zelle in den Parametern.

Parameter haben ein festes Layout mit einer ID, zwei kleinen Ganzzahlen, zwei Ganzzahlwerten, einer Zelle, einem Haus, einer Referenz und Text ([Aktionsparameter](0001-wasm-extension-modules-api.md#fixed-layouts)). Nur im Code verfügbare Aktionen, etwa das Erzeugen eines Projektils, dürfen zusätzliche variable Daten tragen. Aktionen ohne Ziel, etwa `SetTechLevel` und `Log`, ignorieren es.

Einen Wegpunkt als [Wegpunktreferenz](0001-wasm-extension-modules-api.md#references) übergeben. Bei `trigger_create` löst die Engine ihn zu seiner Zelle auf, da Wegpunkte sich nie bewegen. Ein fehlender Wegpunkt ist ein Kartendatenfehler: `trigger_create` gibt `(0, NotFound)` zurück, erzeugt keinen Trigger, protokolliert den Fehler und lässt das Modul aktiv. Bei einem INI-Trigger meldet die Lobby den Fehler beim Laden.

Feste Regeln lösen die übrigen Argumente auf:

- Ausdrückliche Häuser (ein `House`-Ziel, neuer Eigentümer für `SetOwner` oder Eigentümer eines erzeugten Objekts) kommen aus dem Hausparameter. Ein Wert von null wählt in einem Trigger das Triggerhaus (Abschnitt 6a) und ist in einem direkten Aufruf ungültig (Abschnitt 3). Standardaktionen, die implizit das Triggerhaus nutzen, etwa `LightningStormStrike`, nutzen dasselbe Haus.
- In einem Trigger ist die optionale Quelle von Schaden, Abschuss oder Detonation (`Kill`, `Damage`, `DetonateWeapon`, `DetonateWarhead`) das andere Objekt des Ereignisses. Fehlt sie, läuft die Aktion ohne Quelle und gibt keine Abschussgutschrift. Direkte Aufrufe nutzen den Referenzparameter.
- Ein zweites Objekt, auf das gewirkt wird (ein Passagier), kommt im Trigger aus dem anderen Objekt des Ereignisses und im direkten Aufruf aus dem Referenzparameter. Fehlt es, oder hat `FireWeapon` keine Zelle, kein anderes Objekt und kein aktuelles Ziel zum Anvisieren, gibt die Aktion `Gone` zurück und wird übersprungen.
- Die Zelle eines Objekts ist die Zelle, die es einnimmt. Ein `Projectile`-Ziel nutzt die Zelle darunter. Koordinaten sind der Zellmittelpunkt, außer dass `Projectile` den Projektilmittelpunkt nutzt. Zielt `CreateObject` auf ein Gebäude, verlässt das neue Objekt die Fabrik über deren nativen Ausgang ([Anhang 5.3](0001-wasm-extension-modules-api.md#53-atomic-actions)).
- [Anhang 5.1](0001-wasm-extension-modules-api.md#51-using-actions) legt Ziel- und Feldnutzung je Aktion fest und Regeln wie die Zielausrichtung von `FireWeapon`.

Validierung:

- `trigger_create` prüft die Parameter jeder Aktion. Eine immer ungültige Zielart (etwa `Kill` auf `Cell`) oder ein fehlendes Pflichtfeld (die Zelle für `LaunchSuperWeapon`) deaktiviert das Modul (Abschnitt 3). Direkte `action`-Aufrufe führen dieselben Prüfungen aus.
- INI-atomare Aktionen werden beim Laden validiert und in der Lobby gemeldet. Abschnitt 6a definiert ihre Schreibweise.
- Ein Ziel, das erst bei der Ausführung ungeeignet ist (etwa `Kill` auf einem `TagHolder`, der zu einer Zelle auflöst), ist ein Datenfehler. Die Aktion gibt `Refused` zurück, protokolliert den Status und wird übersprungen. Das Modul bleibt aktiv.
- Atomare Aktionen laufen sofort und dürfen neue Ereignisse auslösen, was Ketten im selben Frame erlaubt, vorbehaltlich der Grenzen in Abschnitt 5.

### 6c. Objekte, Eigenschaften und Modifikatoren <a id="6c-objects-properties-and-modifiers"></a>

**Referenzen.** Jede Referenz ist ein `i64`: ein Objekt-Handle (Einheit, Gebäude, Projektil, Haus, Team, Trigger, Tag, Modifikator, Superwaffe oder Clientknoten), eine Typreferenz, Zellreferenz, Wegpunktreferenz oder globale Regelreferenz. Das SDK kodiert alle Werte unter 2^53. Null bedeutet „keine“ ([Anhangskonventionen](0001-wasm-extension-modules-api.md#references)).

**Eigenschaften.** `get(ref, prop)` liest eine Eigenschaft, `get_many(refs, n, props, m, out)` liest m Eigenschaften von n Referenzen in einem Aufruf, und `set(ref, prop, value)` schreibt eine Eigenschaft. Die Tabellen gruppieren Eigenschaften nach Referenzart (Objekt, Haus, Zelle, Typen und Regeln, Globals, Trigger und Tags, Modifikatoren, Clientknoten). Jede legt fest:

- Werttyp: Ganzzahl, Boolesch, Festkomma, Enum, Referenz, ID oder String.
- Schreibzugriff und Zeitpunkt: jederzeit oder nur in `on_rules`. Schreibvorgänge laufen durch den bestehenden Eigentümer der Eigenschaft. `Owner` zu schreiben überträgt den Besitz, und `Mission` zu schreiben reiht eine Mission ein wie ein Spielerbefehl.
- Clientsichtbarkeit (Abschnitt 10).
- Ob Modifikatoren gelten.

`get` liest den wirksamen Wert nach Anwendung aller Modifikatoren auf den Basiswert. String-Eigenschaften geben eine String-ID für `name_of` zurück. Das SDK gibt den String direkt zurück.

**Abgeleitete und Sichtwinkel-Eigenschaften.** Die Engine berechnet Eigenschaften wie `HealthPercent`, `NearbyEnemyCount` und `TargetInRange`. Einige hängen vom betrachtenden Haus ab (`Relation`, `Revealed`, `Buildable`, `Placeable`). Filter nutzen das Triggerhaus, `find` nutzt den `viewpoint` der Abfrage, und der Client nutzt den lokalen Spieler. Direktes Simulations-`get` hat keinen Sichtwinkel und gibt `Unsupported` zurück. `Placeable` braucht zudem einen Typ und wird nur in `find` (auch `client_find`) mit dem `type` der Abfrage ausgewertet. Andere Nutzungen geben `Unsupported` zurück.

**Modifikatoren.** `modify(ref, prop, op, value, frames, source, group)` fügt einem Objekt oder Haus einen Modifikator auf eine modifizierbare Eigenschaft hinzu und gibt sein Handle zurück. `unmodify(modifier)` entfernt ihn vorzeitig. SDK-Methoden sind `Modifier.add`, `Modifier.multiply` und `Modifier.override`, etwa `Modifier.multiply(unit, Prop.SpeedMultiplier, fixed(0.5), 150)`. Jede ruft `modify` einmal auf. Optionale Quelle und Gruppe kodieren direkt als Ganzzahlen und sind beide standardmäßig 0. Ein Haus nimmt die Haus-Eigenschaften darunter, ab 0.3.0 `BuildTimeMultiplier` (die Bauzeiten des Hauses); ein Objekt nimmt den Rest. Eine Haus-Eigenschaft auf einem Objekt oder eine Objekt-Eigenschaft auf einem Haus gibt `Refused` zurück, und eine modifizierbare Eigenschaft, die die Engine noch nicht verdrahtet hat, gibt `Unsupported`.

- Operationen sind Addition (`add`), Festkomma-Multiplikation (`multiply`) und Ersetzung (`override`). `frames` ist die Dauer in Frames, negativ für unbegrenzt. `source` ist das Quellobjekt für Abschussgutschrift und Quellregeln oder 0. `group` ist die Ausschlussgruppe, mit 0 für ungruppiert.
- Die Engine besitzt, speichert und hasht Stapelung, Ausschlussgruppen und Ablauf.
- **Komposition.** Sei P der native und Phobos-Wert in dieser Lesestufe, A die Summe der Additionen, M die Multiplikatoren in Handle-Reihenfolge und O die letzte Ersetzung. Eine Multiplikator-Eigenschaft ist P × (1 + A) × alle M, eine Mengen-Eigenschaft ist (P + A) × alle M, und mit einem O ist das Ergebnis O. Boolesche Werte, IDs, Enums, Masken und Farben akzeptieren nur Ersetzung. Eine Operation, die die Eigenschaft nicht akzeptiert, oder ein negativer Multiplikator auf einer Multiplikator-Eigenschaft gibt `Refused` zurück. Der Bereich wird zuerst in Phobos-Reihenfolge berechnet, dann mit (1 + A) und jedem M multipliziert, nach jeder Multiplikation gegen null abgeschnitten, mit Additionen zuletzt. O ersetzt dort sowohl die Phobos- als auch die Modulterme. Phobos-Terme, die gefechtskopfgefiltert oder chancenbasiert sind, bleiben in ihrer eigenen Stufe und werden von O nicht ersetzt. Nur Modulterme klemmen, nie P. Außer bei Waffen-Eigenschaften wie Reichweite Ergebnisse bei Änderung berechnen und zwischenspeichern (Abschnitt 15).
- **Präzision.** Modifikatorbrüche sind Q16.16. Phobos-Effekte behalten ihre Double-Werte und werden nicht in Modifikatoren umgewandelt. Stufen und Operationsreihenfolge stimmen überein, aber ein Bruch ohne exakte Darstellung kann auf ein um 1 abweichendes Ergebnis runden.
- **Stapelung.** Gruppe 0 stapelt. Eine Gruppe ungleich null ist nach (Herkunft, Objekt oder Haus, Eigenschaft, Gruppe) geschlüsselt, und Hinzufügen ersetzt ihr Mitglied. Jedes (Herkunft, Objekt oder Haus, Eigenschaft) hat eine Stufengrenze (Abschnitt 15.4), zu der eine Ersetzung nichts hinzufügt. Überschreiten gibt `Refused` zurück und verdrängt nichts. In 0.1.0 ist die Stufengrenze nicht umgesetzt; die Grenze für Modifikatoren je Herkunft gilt (Abschnitt 15.4). 0.1.0 klemmt zusammengesetzte Multiplikatoren auf 0..32.768 (`ArmorMultiplier` auf mindestens 2^−16) und Lepton-Werte auf ±2^24.
- **Auffrischen.** `modify` hat kein Auffrischen an Ort und Stelle. Eine Ersetzung derselben Gruppe erhält ein neues Handle und übernimmt neuen Wert, neue Quelle und neue Dauer, auch wenn sie kürzer ist, rückt ans Ende und löst `ModifierExpire` dann `ModifierStart` aus. Auffrischen nach Quelle, Stapelzahlen und Abklingzeiten gehören zu INI-Verhalten oder Phobos-Effekten und sind keine `modify`-Argumente.
- **Dauer.** In Frame F mit `frames = N` hinzugefügt, läuft ein Modifikator zu Beginn der Modulphase von Frame F + N ab. Null zählt als 1, negativ ist unbegrenzt. Die Karte zu verlassen, in einem Transporter zu fahren oder eingefroren zu sein pausiert ihn nicht. Er übersteht Eigentümerwechsel und Umwandlung an Ort und Stelle und wird nicht übertragen, wenn das Objekt ersetzt oder entfernt wird.
- **Herkunft.** Gruppenersetzung und `RemoveModifiers` wirken nur innerhalb ihrer Herkunft. `unmodify` entfernt genau das gegebene Handle, welcher Herkunft auch immer.
- Modifikatoren sind Objekte mit Eigenschaften (verbleibende Frames, Ziel, Quelle, Gruppe). `ModifierStart`, `ModifierStacks` und `ModifierExpire` berichten sie. Ein Haus-Modifikator löst sie als globale Ereignisse mit diesem Haus in `house` aus ([Anhang 4.3](0001-wasm-extension-modules-api.md#43-new-delivered-events)).
- Frühere dauerhafte Effekte werden modifizierbare Eigenschaften, einschließlich Multiplikatoren, Reichweite, Tarnung, Feuerverbot und Todesverhinderung ([Anhang 7.2](0001-wasm-extension-modules-api.md#72-modifiable-properties)). Sonderfälle nutzen die Angriffsimmunitäts-Bitmaske `ImmunityFlags`, Überschreibungen von `PrimaryWeapon` und `SecondaryWeapon`, `LaserTrailType`, die Aktion `AttachAnim`, zeitgesteuertes `Convert`, künftige Bewegungsaktionen für Würfe und Stöße sowie `Teleport`. Transformation, Chronobewegung und Bewegung schließen sich gegenseitig aus. Ihr Eigentümer stellt sicher, dass nur eine aktiv ist.
- Text, Zahlen oder Schaltflächen über einem Objekt gehören zu Clientknoten und sind nicht in Version 1 (Abschnitt 10).
- Das Modul-Feature einzuschalten (Abschnitt 14) schaltet den Modifikator-Eigentümer unabhängig von Phobos ein. Nur der Phobos-Schalter erlaubt das Lesen seiner AttachEffect-INI-Schlüssel (`AttachEffect.*` auf Typen, Waffen und Gefechtsköpfen sowie `[AttachEffectTypes]`) und bewahrt das Standardverhalten. Der Phobos-AttachEffect-Eigentümer hält und taktet sie je Effektinstanz und setzt sie vor Modifikatoren derselben Lesestufe zusammen. Sie sind keine Modifikatoren: Sie erscheinen nicht in `find(Modifiers)` und lösen keine Modifikatorereignisse aus. Gemeinsamer Phobos- und Modul-Modifikatorcode ist in jedem Build. Laufzeitschalter aktivieren die jeweiligen Eingaben (Abschnitt 14).

**Suche.** `find(query, len, out, cap)` durchsucht Objekte, Häuser, Zellen, Typen, Teams, Trigger, Tags, Modifikatoren oder Superwaffen. Es schreibt in einen vom Aufrufer gelieferten Puffer, schreibt die Zahl der geschriebenen Einträge und die Fortsetzungsposition in eine kleine Ergebnisstruktur und gibt den Status zurück.

- Die ganze Karte, eine Zelle plus Radius oder ein Rechteck durchsuchen. Nach Typ oder Haus und optionalen Klauseln im Triggerlayout filtern, mit dem Kandidaten als `Subject`.
- Ergebnisse folgen der Erzeugungsseriennummer unabhängig von der Speicherreihenfolge der Engine. Zellen nutzen den Zellindex, Häuser die Haus-Array-Reihenfolge, Modifikatoren die Einfügereihenfolge und Typen die Typ-ID.
- SDK-`.first()` nimmt den ersten Treffer. `.page(buffer, after)` füllt einen bestehenden Puffer mit einem Host-Aufruf pro Seite. Auch wenn das Objekt gelöscht wurde, von der letzten Sortierposition der vorigen Seite fortsetzen. Jede Seite liest die Welt zum Aufrufzeitpunkt, daher können neu hinzugekommene Treffer nach dem Cursor in späteren Seiten erscheinen.
- Karten- und Zellabfragen nutzen Zellreferenz-Eigenschaften: Geländetyp, Höhe, Overlay, Erz, Passierbarkeit nach Bewegungstyp, aufgedeckter Zustand, Platzierung und CellTag.
- Frühere Sonden für das Feuern auf das aktuelle Ziel, die Reichweite der Primärwaffe und die Platzierung werden abgeleitete oder Sichtwinkel-Eigenschaften: `TargetInRange`, `CanFireAtTarget`, `Placeable`. Sonden für beliebige Waffen und Ziele werden verschoben. `find` mit `Placeable=1` und Modulcode nutzen, um die nächste zulässige Zelle zu finden.

Siehe die [Eigenschaftstabellen](0001-wasm-extension-modules-api.md#7-properties) und [Suchscopes](0001-wasm-extension-modules-api.md#82-search-scopes-find). Client-Lesevorgänge legen nur offen, was die eigene Oberfläche des lokalen Spielers zeigen kann (Abschnitt 10).

### 6d. KI <a id="6d-ai"></a>

Computerhäuser behalten ihre KI. Die bestehenden Konzepte decken KI ab:

- **Definitionen** sind INI: Task Forces, Teamskripte, Teamtypen und KI-Trigger (`[TaskForces]`, `[ScriptTypes]`, `[TeamTypes]`, `[AITriggerTypes]`) bilden mit den von ihnen gelisteten Abschnitten das KI-Dokument (`AIMD.INI` plus Karte, mit unveränderter Schichtung). `rules_get` liest sie aus dem zusammengeführten KI-Dokument.
- **Operationen** sind Aktionsarten: ein Team starten (Standardaktion 4 oder `CreateTeamUnlimited`, um die Zahlengrenze zu umgehen), ein Team auflösen, Mitglieder hinzufügen oder entfernen und Standard-KI-Aktionen 74 bis 79.
- **Zustand** wird als Eigenschaften offengelegt: Teamtyp, Skript, Skriptcursor und Erfolgsflag, Aktivierungsflag des KI-Triggers und der hausweite KI-Trigger-Schalter. `Script` oder `Cursor` zu schreiben ändert das Skript eines laufenden Teams oder springt zu einer Zeile.
- **Teamskript-Aktionen** bleiben eine numerierte Tabelle ([Anhang 6.2](0001-wasm-extension-modules-api.md#62-team-script-actions)), die als Daten in `[ScriptTypes]` genutzt wird.

In Version 1 kann `on_rules` das KI-Dokument nicht schreiben: `rules_set` auf diese vier Listenabschnitte oder die von ihnen gelisteten Abschnitte gibt `Refused` zurück, statt still wirkungslos zu sein. KI in `AIMD.INI` oder der Karte definieren. Modul-Schreibvorgänge bleiben einer späteren Minor-Version vorbehalten.

Alle KI-Operationen nutzen den bestehenden KI-Eigentümer. Ein Modul kann ein Computerhaus auch mit `order` befehligen, wie ein Spieler es täte (Abschnitt 6g). Befehle laufen durch den Befehls-Eigentümer. Für ein Haus, dessen Domänen ein Modul beansprucht hat, läuft native KI nur in den nicht beanspruchten Domänen (Abschnitt 6i). Ohne Beanspruchung läuft native KI wie gewohnt weiter.

### 6e. Variablen <a id="6e-variables"></a>

Variablen ersetzen frühere Marken durch gescopte `i64`-Ganzzahlen und ausdrückliche Sichtbarkeit.

- **Scope:** global, Haus oder einzelnes Objekt. In `var_get(scope, var)` und `var_set(scope, var, value)` wählt 0 den globalen Scope. Sonst eine Haus- oder Objektreferenz übergeben. Eine Abweichung von der Deklaration ist ein ungültiges Argument.
- **Sichtbarkeit:** privat (keine Clients bei einem Global, nur der besitzende Spieler bei Haus oder Objekt), Verbündete (auch verbündete Spieler), in Sicht (nur einzelne Objekte, auch Spieler, die das Objekt gerade sehen) oder öffentlich (alle).
- **Deklarationen.** Der Wasm-Abschnitt `vera.vars` deklariert Name, Scope, Sichtbarkeit und Standard. Das SDK gibt ihn beim Bauen aus der Projektkonfiguration aus. Eine Deklaration erzeugt Simulations-Lese- und -Schreibzugriffe sowie schreibgeschützte Clientzugriffe. Globale Variablen nutzen `Wave.get()`; Haus- und Objektzugriffe nehmen die passende Referenz. Zugriffe lösen und zwischenspeichern matchlokale IDs bei der Initialisierung. Filter und atomare Aktionen akzeptieren erzeugte Variablennamen. Client-Lesevorgänge prüfen weiterhin die Sichtbarkeit. Dynamische quellenübergreifende Referenzen lösen nach Namen auf. `lookup` gibt eine Variablen-ID für einen Namen zurück. Namen sind in den Modulbytes sichtbar.
- **Lokale und globale Variablen von Red Alert 2** sind feste Ausnahmen: globaler Scope, privat, Standard 0, Werte 0 oder 1 (jeder Schreibvorgang ungleich null wird 1) und feste IDs ([Variablen-IDs](0001-wasm-extension-modules-api.md#ids)).
- Wie bei Kartenaktionen setzt das Setzen einer Variablen die Timer von Triggern zurück, die auf sie warten (Ereignisse 27, 28, 36, 37 und `VariablePoll`).
- Objektgescopte Variablen verschwinden mit ihrem Objekt. Die Engine besitzt alle Variablen, indiziert sie per Referenz in Seitentabellen, speichert und hasht sie (Abschnitt 15).
- Filter können Variablen prüfen (`Var(Subject,Panicked) = 0`), Triggeraktionen sie mit `SetVar` schreiben, und `find` mit Variablenklauseln suchen.

**Kampagnen.** Jede Mission ist ein frisches Laden. Modulspeicher, Globals und Tabellen, Zufallsströme, deklarierte Variablen jedes Scopes, Trigger, Modifikatoren und eingereihte Datensätze starten in ihrem Anfangszustand. Nur der Kampagnen-Übertragungsdatensatz der Engine bleibt bestehen. Module nutzen ihn über Variablen-IDs 100..149 (die 50 Globals von Red Alert 2, 0 oder 1). Eine erstellte Serie muss `Globals=Yes` in `[CarryOver]` setzen. Übertragene Werte werden vor `on_scenario_start` zurückgeschrieben, und `on_rules` sieht sie nicht. Neustart oder Wiederholen nutzt den Datensatz vom Betreten der Mission. Laden stellt den gesamten Modulzustand aus dem Spielstand wieder her.

### 6f. Entscheidbare Ereignisse <a id="6f-decidable-events"></a>

Entscheidbare Ereignisse ersetzen die früheren Überschreibungspunkte. Die Ereignistabelle benennt, welche Ereignisse entscheidbar sind, und definiert ihre Ergebnis-Slots. Für `TakeDamage` ist das Ergebnis der endgültige Schaden nach Panzerung und Immunität, für `TargetChanged` das gewählte Ziel, für `FatalDamage` ein Todesplan und für `Fire` ein Feuerplan. Reine Entscheidungsereignisse wie `ProductionAllowed` und `CommandAllowed` haben keine zugestellte Form.

- Ein Trigger mit Entscheidungs-Handler (SDK `.decideSync(fn)`) stellt am Entscheidungspunkt eine Entscheidungsanfrage anstelle der Zustellung am sicheren Punkt. Anfragen folgen den Bindungsscopes und Filtern der Ereignistabelle. Globale Ereignisse wie `Defeat` brauchen keine Objektbindung.
- Die Engine ruft `on_decide(ptr, count)` synchron auf. Jeder Entscheidungsdatensatz fester Größe enthält den Ereignisdatensatz, den nativen Wert, das vorige Ergebnis, den Ergebnis-Slot und das Behandelt-Flag ([feste Layouts](0001-wasm-extension-modules-api.md#fixed-layouts)). Größere Ergebnisse (Feuerpläne, Pfade, Projektilschritte pro Frame, Ergebnisse von Missionsschritten) kommen in den begleitenden Ergebnisbereich der Anfrage.
- Ein Entscheidungspunkt ist dort, wo die Engine ein Ergebnis übernimmt, etwa das Setzen eines Ziels im Zug eines Objekts, das Anwenden von Schaden oder das Abfeuern eines Schusses. Aufrufe folgen der deterministischen Übernahmereihenfolge der Engine. Die Engine fragt nie während spekulativer oder paralleler Vorberechnung nach Entscheidungen (Zielerfassungs-Vorschauen, Pfadsuche-Stapel, Verfolgungsbewertung), deren Antworten verworfen werden können.
- In Version 1 ist `count` immer 1. Jede Anfrage und jedes Kettenglied ist ein eigener `on_decide`-Aufruf. `previous` des nächsten Glieds, seine Budgetprüfung und sein `random`-Teilstrom folgen aus dem Zustand, den der vorige Aufruf hinterlässt. Übernimmt die Engine einen Stapel an einem Punkt (etwa `ProductionAllowed`), Anfragen nach Erzeugungsseriennummer des Subjekts, dann Haus-Array-Index, dann `id` ordnen und nach der Entscheidung jeder Anfrage übernehmen. Mehrere Entscheidungstrigger eines Moduls bilden Glieder in Erzeugungsreihenfolge. Der Zustellbereich muss einen Datensatz und seinen Ergebnisbereich fassen, dessen Größe je Ereignisart fest ist (Abschnitt 15.4). Werden später gebündelte Entscheidungen gebraucht, sie als neuen Export hinzufügen, ohne `on_decide` zu ändern.
- Handler dürfen nur [Importe](0001-wasm-extension-modules-api.md#11-imports) mit Markierung `decide` nutzen. Eine Schreibfunktion aufzurufen deaktiviert das Modul.
- Ein Handler kann Zustand im Modulspeicher halten. Aufrufe erfolgen nur an Übernahmepunkten in deterministischer Reihenfolge, was auf jeder Maschine identischen Zustand gibt. Handler-`random` zieht aus einem abgeleiteten Teilstrom (Abschnitt 4), die Zahl der Entscheidungsaufrufe rückt den Haupt-RNG des Moduls also nicht vor.
- Abschnitt 2 definiert die Verkettung Mod/Karte. Abschnitt 5 definiert Wiedereintrittsfreiheit und Budgets.
- Lokale oder häufige Leser, auch Seitenleiste und KI, lesen zwischengespeicherte Ergebnisse. So wird `ProductionAllowed` einmal pro Frame für jedes Haus und jeden gebundenen Typ entschieden, und die Seitenleiste zeigt dieses Ergebnis.
- Ein Trigger mit Entscheidungs-Handler hat in 0.1.0 keine unmittelbaren Aktionen (`trigger_create` gibt `Unsupported` zurück): Standard- oder atomare Aktionen an einem Entscheidungspunkt auszuführen würde die Welt innerhalb der gerade entschiedenen Berechnung ändern. Einen zugestellten Trigger auf demselben Ereignis nutzen oder die Anfrage im Modulspeicher für `on_frame` notieren.
- In 0.1.0 wird `ProductionAllowed` zu Beginn der Modulphase für jedes unbesiegte Haus, die neutralen und besonderen Häuser eingeschlossen, und jeden Typ gefragt, an den ein Entscheider gebunden ist. Eine Antwort von 1 kann die eigene Ablehnung der Engine nicht aufheben (Voraussetzungen, Techlevel, Baulimit). Ab 0.3.0 gewährt eine Antwort von 2 den Typ: Sie überspringt Techlevel-, Länder- und Voraussetzungsschranken, während Raumbanne, `AllowType`-Verbote und das Baulimit weiter gelten. `native` ist die Antwort der Engine ohne die Antworten des vorigen Schritts. Ein Entscheider, der an jeden Typ gebunden ist, multipliziert die Arbeit pro Frame mit Häusern und Typen; um die Schranken für ein ganzes Haus zu heben, stattdessen seine Eigenschaft `IgnorePrerequisites` nutzen (Abschnitt 15). `CommandAllowed` wird nicht für Befehle ohne `Command`-Nummer oder Akteur gefragt, auch nicht für Missionen, die die native KI gibt.

Version 1 friert drei entscheidbare Ereignisse ein: `TakeDamage` (endgültiger Schaden), `ProductionQueued` (ob eingereiht wird) und `Defeat` (Veto gegen die Engine-Niederlage). Wird `ProductionQueued` für ein Computerhaus abgelehnt, löscht die Engine seine Wahl in dieser Produktionskategorie, damit es erneut wählt.

- **Vorschau, nicht in Version 1 eingefroren:** `ProductionAllowed` (mit `AllowType` ausdrückbar) und `CommandAllowed` (muss zuerst Missionen der Computer-KI abdecken).
- **Einheiten-Steuerpunkte (Vorschau, 0.0.22):** `FireAllowed`, `Retaliate`, `DestinationSet`, `CrushAllowed`, `HarvestCell` und `DeployAllowed`, jeder einmal am Übernahmepunkt der Engine für diese Einheit gefragt, nie in paralleler oder spekulativer Berechnung (Anhang 4.5). Jeder wird gefragt, nachdem die native Berechnung, über die er entscheidet, gelaufen ist, ihre Zufallsziehungen eingeschlossen, eine Antwort überspringt also nie eine native Ziehung dieser Berechnung; eine Aktion, die die Antwort verweigert, macht die Ziehungen nicht, die sie danach gemacht hätte.
- **Schilde:** Die Vorschau fügt `DamageIncoming` hinzu (Schaden am Empfangseintritt, wobei der Schildschaden von der Engine gegen die vom Trigger deklarierte Panzerung berechnet wird) und die modifizierbare Eigenschaft `TargetArmor` (Panzerung für Zielwahl und Feuererlaubnis; in 0.1.0 nicht umgesetzt, daher können die Schild-Abnahmefälle unten noch nicht bestehen). `TakeDamage` fragt nur, wenn der endgültige Schaden über 0 liegt, kann also kein Schild mit eigener Panzerung umsetzen. Beide frieren in Version 1 erst ein, nachdem sie die Fälle unten bestehen. Phobos-kompatible Schilde bleiben in der Engine, und Module müssen sie nicht Punkt für Punkt reproduzieren.
- **Vorschau:** die Entscheidungsformen von `Fire` (Schussplan, Abschnitt 9) und `FatalDamage` (Todesplan, Anhang 4.3), `Launch` und `ProjectileFrame` (Abschnitt 9) sowie die einheitenbezogenen `IdleMission`, `MissionStep` und `HarvestCell` (Anhang 4.5).
- **Später:** die Entscheidungsform von `TargetChanged`. Module prüfen mit `has_kind`.

**Schild-Abnahme.** Ein minimales Schild und ein überladendes Schild mit dem öffentlichen SDK schreiben (Abstand 0, Multiplikator 1):

| Fall | Erwartet |
| --- | --- |
| Rumpf 0 %, Schildpanzerung 100 %, Schild 200, eingehend 50 und 100 | Schild verliert 50 und 100, Gesundheit unverändert (kein Minimum von 1) |
| Schild 30, Rumpf 50 %, Schildpanzerung 100 %, eingehend 100 | Schild 0, Gesundheit verliert 35 |
| Schild 20, Rumpf 100 %, Schildpanzerung 50 %, eingehend 100 | Schild 0, Gesundheit verliert 60 |
| Negativer eingehender Schaden, Schild nicht voll | Schild erholt sich, Gesundheit unverändert |
| Ignore-Defenses, Iron Curtain, Immunität | Nicht gefragt, native Abrechnung |
| Falloff, Deckel oder Panzerungsmultiplikator | `value2` gleich dem Wert des Schadenskerns der Engine |
| Direktfeuerwaffe, Rumpf 0 %, Schildpanzerung 100 % | Zielt und feuert, solange das Schild hält, stoppt nach dem Bruch (ein Frame später ist erlaubt) |
| Mehrere Treffer in einem Frame, Eigenschaden, aufgebrauchtes Entscheidungsbudget | Wie in Abschnitt 5, auf jeder Maschine identisch |
| Gespeichert beim Überladen oder einen Treffer vor dem Bruch | Fortsetzen ergibt den vollen Hash eines durchlaufenden Spiels (Abschnitt 15.1) |
| Kein Modul | Zustands-Hash in jedem Frame identisch zum Standard |

### 6g. Hausbefehle <a id="6g-house-orders"></a>

`order(house, ptr, len)` lässt ein Simulationsmodul ein Computerhaus so befehligen, wie ein Spieler sein eigenes befehligt. Es nimmt das `Order`-Layout und die [Befehlstabelle](0001-wasm-extension-modules-api.md#83-enums), die Clientmodule an `client_send_order` übergeben (Abschnitt 10), und deckt Einheitenbefehle, Produktion, Bauplatzierung, Sammelpunkte, Reparatur, Verkauf und Superwaffen ab.

Eine Aktion führt eine Operation direkt aus. Ein Befehl bittet das Haus, zu tun, was sein Spieler könnte, zu Spielerkosten und unter Spielerprüfungen. `CreateObject` erzeugt eine Einheit kostenlos, während ein `QueueProduction`-Befehl sie bezahlt und auf eine Fabrik wartet.

- **Häuser.** `house` muss ein Haus sein, das kein Spieler steuert (`IsHuman` ist 0 und kein Kampagnenspieler steuert es) und das nicht besiegt ist. Sonst gibt `order` `Refused` zurück. Das Haus eines Spielers nimmt Befehle nur von diesem Spieler an, auch von dessen Clientmodul. Das beschränkt nur `order`: Ein `Mission`-Schreibvorgang oder die Aktion `SetMission` gibt jedem Objekt, auch dem eines Spielers, eine Mission über sein eigenes Haus, wie der Klick seines Spielers es täte. Eine Null- oder Nicht-Haus-Referenz ist ein ungültiges Argument (Abschnitt 3).
- **Zeitpunkt.** Die Engine reiht den Befehl ein. Ein in Frame F gegebener Befehl wird in Frame F + 1 ausgeführt, in dem Schritt, der empfangene Spielerbefehle ausführt, wo die Modulphase auch liegt. Der Befehlsschritt folgt den Objektzügen, Einheiten handeln also ab den Objektzügen von Frame F + 2 danach. Dieser Schritt führt zuerst die Spielerbefehle des Frames aus, dann die Befehle des Mod-Moduls, dann die des Kartenmoduls, jeweils in Ausgabereihenfolge. Befehle haben keine Netzwerk-Befehlsverzögerung. Jede Maschine gibt sie im Gleichschritt aus, und die native KI, die daneben läuft, hat ebenfalls keine Verzögerung.
- **Zulassung.** Nativ akzeptiert der Befehlsschritt Befehle nur für Häuser, die ein Spieler steuert. Er akzeptiert auch Modulbefehle für Computerhäuser. Standardspiel sendet nie einen Befehl für ein Computerhaus, Standardspiel bleibt also unverändert.
- **Validierung.** Bei der Ausführung durchläuft ein Befehl dieselben Prüfungen wie der identische Befehl des Haus-Spielers, gegen den Zustand in diesem Moment, etwa Einheitenbesitz, Voraussetzungen und Bauplatzierung. Einheiten, die Spielerbefehle ignorieren (`IgnoreOrders`), ignorieren auch Modulbefehle. Einheiten, die verschwunden sind oder nicht mehr zum Haus gehören, fallen aus dem Befehl. Ein fehlschlagender Befehl tut nichts, wie bei einem Spieler. Produktion gibt Credits und Bauzeit aus wie bei einem Spieler. Zur Ausgabezeit prüft `order` nur das Haus, die Befehlstabelle (Ziel- und Wertarten, jeder Einheiteneintrag ein Objekt-Handle, eine Einheitenliste nur wo die Tabelle eine listet) und das Limit pro Frame. Ein Verstoß gibt `Refused` zurück und reiht nichts ein. Ein unbekannter Befehl gibt `Unsupported` zurück, ebenso `EjectBunker` in 0.1.0. In 0.1.0 meldet keine Ablehnung `IgnoresOrders` oder `CannotAfford`.
- **Ergebnisse.** Ein ausgeführter Befehl löst dieselben Ereignisse und Entscheidungen aus wie der identische Spielerbefehl, einschließlich `Commanded`, `CommandAllowed`, `ProductionQueued` und `ProductionCancelled`. `order` führt während des Aufrufs nichts aus und löst keine Ereignisse aus. Das Modul sieht das Ergebnis über Eigenschaften, Suchen und Ereignisse in späteren Frames.
- **Kosten und Limits.** Jeden Aufruf pro Befehl und pro Einheiteneintrag berechnen. Befehle und Einheiteneinträge pro Modul und Frame deckeln (Abschnitt 15.4).
- **Spielstände, Replays und Wiederverbindungen.** Befehle gelangen nie in den Netzwerk-Befehlsstrom. Auf den nächsten Frame wartende Befehle speichern und hashen. Replays und sich wiederverbindende Spieler simulieren die Module erneut, die dieselben Befehle erneut ausgeben, Replays müssen sie also nicht aufzeichnen.
- **Native KI.** Die native KI des Hauses läuft in Domänen weiter, die kein Modul beansprucht hat (Abschnitt 6d). Sie kann dieselben Einheiten umbeordern oder andere Produktion einreihen. Ein Modul beansprucht Domänen mit `ControlDomains`, und die native KI gibt die entsprechenden Entscheidungen ab (Abschnitt 6i). Ohne Beanspruchung können Module sie mit `AiTriggersActive`, `AutoBaseBuilding` und dem Ablehnen von `ProductionQueued` einengen.
- **Deaktiviertes Modul.** Seine eingereihten Befehle verwerfen (Abschnitt 3).

Das SDK baut Befehle mit denselben Buildern, die `Client.order` nutzt ([Anhang Abschnitt 3](0001-wasm-extension-modules-api.md#3-sdk-mappings)).

### 6h. INI-Registrierung <a id="6h-ini-registration"></a>

Ein Modul kann seine Mechaniken Moddern anbieten, die keinen Code schreiben: Der Modder schreibt nur INI, das Modul setzt die Mechanik um. In seiner Initialisierungsfunktion registriert das Modul INI-Namen mit `ini_register`. Die Engine hält fest, welches Modul welchen Namen besitzt und welcher Handler zuständig ist, und übergibt beim Szenariostart die registrierten Namen, die in den endgültigen Regeln erscheinen, an die Handler. Das Modul definiert und prüft Werteformate, Standardwerte und Bereiche. Die Engine parst sie nicht, und die Lobby validiert sie nicht.

```ini
; INI, die der Modder schreibt (die rulesmd.ini des Mods)
[HTNK]
Kratos.Shield=HeavyShield           ; Schlüssel auf einem Typ
Wasm.Tags=ShieldMedicTag

[Kratos.ShieldTypes]                ; Registrierung
1=HeavyShield

[HeavyShield]                       ; Eintragsabschnitt, vom Modul mit rules_get gelesen
Strength=300

[ShieldMedicTag]
Trigger=ShieldMedic

[ShieldMedic]
Event=Wasm:Kratos.ShieldBroken      ; Modulereignis
Action1=Wasm:restoreShield(Subject,50)   ; Modulaktion mit Argumenten, Name aus vera.actions
```

```rust
static SHIELD_BROKEN: ini::EventSlot = ini::EventSlot::new();

fn init() {                         // Initialisierungsfunktion: der einzige Ort, der registrieren kann
    let _ = ini::registry("Kratos.ShieldTypes", ENTRY_KEY);
    let _ = ini::key("Kratos.Shield", IniSection::TechnoType, KEY_KEY);
    if let Ok(event) = ini::event("Kratos.ShieldBroken", EventScope::Object) {
        SHIELD_BROKEN.set(event);
    }
}
vera20k_sdk::init!(init);           // exportiert vera_init
```

**Drei Arten der Registrierung**

| Art (`IniKind`) | INI-Form | Was die Engine tut |
| --- | --- | --- |
| `Key`: Schlüssel auf einem Typ | `name=value` im bei der Registrierung gegebenen Abschnittstyp (`IniSection`) | Beim Szenariostart einen `IniKey`-Datensatz an den Handler liefern, für jeden Abschnitt mit nichtleerem Wert |
| `Registry`: Registrierung | Listenabschnitt `[name]`, dessen Werte Eintragsabschnittsnamen sind | Beim Szenariostart einen `IniEntry`-Datensatz an den Handler liefern, für jeden Eintrag der Liste |
| `Event`: Modulereignis | `Event=Wasm:name` in einem Triggerabschnitt | Eine Ereignis-ID vergeben. `RaiseEvent` löst es aus. |

- Nur die Initialisierungsfunktion darf `ini_register` aufrufen. Ein Aufruf anderswo ist ein ungültiges Argument.
- Namen sind 1 bis 63 Bytes aus ASCII-Buchstaben, Ziffern, `.` und `_`, ohne Rücksicht auf Groß- und Kleinschreibung nach ASCII-Regeln verglichen. Innerhalb einer Art ist ein Name im Match eindeutig, von Mod und Karte geteilt: ein bereits registrierter Name (von welcher Quelle auch immer, den Aufrufer eingeschlossen) gibt `Refused` zurück, ebenso ein Name, der mit `Vera.` beginnt. Verschiedene Arten dürfen einen Namen teilen. Jedes Modul darf höchstens 4.096 Registrierungen machen. Nach Konvention (von der Engine nicht geprüft) beginnen Namen mit dem Autor- oder Paketnamen, etwa `Kratos.`.
- Modulaktionsnamen werden weiterhin in `vera.actions` deklariert (Abschnitt 12), nicht über `ini_register`, und die Präfixregeln sind unverändert (Abschnitt 2).
- Die Engine besitzt die Registrierung (Name, Art, Quelle, Dispatch-Schlüssel) und die Stringtabelle und speichert und hasht sie. Das Laden eines Spielstands führt die Initialisierungsfunktion nicht aus und stellt die Registrierungen aus dem Spielstand wieder her.

**Zeitpunkt.** Die Initialisierungsfunktion läuft in der Regelschicht ihres Moduls (Abschnitt 3), jeder Name ist also registriert, bevor er genutzt wird.

| Reihenfolge | Schritt | Registrierung und Nutzung |
| --- | --- | --- |
| 1 | `RULESMD.INI`, `LANGRULE.INI`, Modus-Schicht | |
| 2 | Initialisierungsfunktion des Mod-Moduls | Registriert |
| 3 | `on_rules` des Mod-Moduls | Darf jeden Schlüssel schreiben, auch registrierte. Es sollte ihre Werte nicht zwischenspeichern, da spätere Schichten sie noch ändern können. |
| 4 | Kartenschicht | Karten-INI darf vom Mod registrierte Schlüssel schreiben |
| 5 | Initialisierungsfunktion des Kartenmoduls | Registriert. Ein doppelter Name ergibt `Refused`. |
| 6 | `on_rules` des Kartenmoduls | Wie in 3 |
| 7 | Engine parst INI-Trigger | `Event=Wasm:name` muss ein registriertes Ereignis sein, ebenso der Ereignisname in `RaiseEvent`. Sonst wird das Match verweigert. |
| 8 | Erste Modulphase, vor `on_scenario_start` jedes Moduls | Die `IniEntry`- und `IniKey`-Datensätze dieses Moduls liefern |
| 9 | `on_scenario_start` und jeder spätere Frame | Trigger rufen Modulaktionen auf, und `RaiseEvent` löst Modulereignisse aus |

**Zustellung beim Szenariostart.** Jedes Modul erhält zuerst alle seine `IniEntry`-Datensätze, dann alle seine `IniKey`-Datensätze, jeweils in Registrierungsreihenfolge. Innerhalb einer Registrierung folgen `IniEntry`-Datensätze der Eintragsreihenfolge in der zusammengeführten Liste (ein wiederholter Eintragsname wird nur beim ersten Mal geliefert), und `IniKey`-Datensätze folgen der ID-Reihenfolge des Abschnittstyps. Werte kommen aus dem zusammengeführten Text, nachdem jede Regelschicht verarbeitet wurde. Die Zustellung nutzt `on_events`, und der `key` des Datensatzes ist der bei der Registrierung gegebene Dispatch-Schlüssel. Sie ist vom Zähllimit pro Frame ausgenommen, gelangt nie in den Rückstand und wird ganz auf das einmalige Budget von `on_scenario_start` angerechnet. Erschöpft es das Budget, wird das Modul deaktiviert. Ein Handler, der einen ungültigen Wert findet, sollte das Modul unter Nennung von Abschnitt und Schlüssel stoppen. Das Laden eines Spielstands liefert nicht erneut.

**Modulereignisse.** `RaiseEvent` (eine atomare Aktion) löst ein registriertes Ereignis als Ereignisart `ModuleEvent` aus, mit der Ereignis-ID in `EventDef.id`. Bei einem als Objektereignis registrierten Ereignis muss das Ziel ein existierendes Objekt sein, und das Ereignis wird nur für Objekte ausgelöst, die an einen passenden Trigger gebunden sind. Ein globales Ereignis braucht keine Bindung. In 0.1.0 werden INI-Trigger nur über `Wasm.Tags` auf Typen erreicht, daher hören nur Codetrigger ein globales Modulereignis. `other`, `value`, `value2` und `house` kommen aus den Aktionsparametern, deren Bedeutung das registrierende Modul dokumentiert. Jede Quelle kann jedes registrierte Ereignis auslösen. Das Auslösen ist ein sicherer Punkt (Abschnitt 5): Standard- und atomare Aktionen lauschender Trigger laufen sofort, Modulaktionen werden eingereiht, und Ketten zählen wie gewohnt. Entscheidungs-Handler können `RaiseEvent` nicht ausführen (offene Frage 20).

**Argumenttext.** INI-`Action=Wasm:name(target,text)` (Abschnitt 6a) oder `ActionDef.target` und `ActionParams.text` einer `Module`-Aktion im Code werden zu `target` und `args` des Datensatzes, wenn der Trigger feuert. Argumenttexte werden zu einer String-ID interniert, die das Modul mit `name_of(String, args)` liest. Die Stringtabelle wächst nur und wird gespeichert und gehasht. Aktion 1036 in Kartentriggern nimmt keine Argumente (offene Frage 19).

**Bedingungen werden nicht registriert.** Filterklauseln wertet die Engine nativ am Ereignispunkt aus, ohne das Modul aufzurufen. Das Modul schreibt seine Schlussfolgerungen in Variablen, und die INI prüft sie mit `Where=Var(...)`.

### 6i. Ein Haus steuern <a id="6i-driving-a-house"></a>

Ein Modul kann ein Haus bedienen wie ein Spieler: Ein Simulationsmodul übernimmt ein Computerhaus, ein Clientmodul spielt für den lokalen Spieler. Derselbe Entscheidungscode lässt sich als `rules.wasm` oder als `ui.wasm` bauen.

| | Simulationsmodul, das ein Computerhaus steuert | Clientmodul, das den lokalen Spieler steuert |
| --- | --- | --- |
| Läuft auf | Jeder Maschine im Gleichschritt | Nur der lokalen Maschine |
| Befehlsausgang | `order` (Abschnitt 6g) | `client_send_order` (Abschnitt 10) |
| Liest | Vollen Simulationszustand. `Visible`-Klauseln können ihn auf die Sicht des Hauses begrenzen. | Zustand, den der lokale Spieler sehen kann (Abschnitt 10) |
| Ereignisse | Trigger (Abschnitt 6a) | Client-Ereignis `SimEvent` (Abschnitt 10) |
| Native KI | Weicht je beanspruchter Domäne | Nicht beteiligt |
| Ergebnisse | `Commanded`, `OrderRefused` | Dieselben, über `SimEvent` ankommend |

**Beanspruchungen.** Die Haus-Eigenschaft `ControlDomains` ist eine Maske mit einem Bit pro Wert des `Domain`-Enums, lesbar und schreibbar nur in der Simulation.

| Bit | `Domain` | Entscheidungen, die die native KI nach Beanspruchung abgibt |
| --- | --- | --- |
| 0 | `Production` | Produkte wählen, Bauschlange, automatischer Basisbau (`AutoBaseBuilding`), Bauplatzierung und die Rückkehr eines Computer-Erntefahrzeugs vom Bewachen zum Ernten |
| 1 | `Forces` | KI-Trigger, Teambildung, Teamskripte sowie Angriffs-, Verteidigungs- und Sammelentsendung bestehender Streitkräfte im Haus-Update, plus die Computer-Arme von Missionen, die Einheiten für das Haus platzieren: Haltungs Wahl müßiger Infanterie, der Marsch eines Kampagnenjägers auf den Spieler, Bereichswache, die ihren Posten von einem eigenen Gebäude wegbewegt, beschädigte Fahrzeuge auf der Suche nach einem Reparaturdepot, das Schicksal einer ferngesteuerten Einheit |
| 2 | `Abilities` | Fähigkeitsmissionen, die die Haus-KI einzelnen Einheiten gibt: Entfalten und Einfalten (außer dem MCV), Garnisonieren und Verlassen von Gebäuden, Ingenieur-Übernahme, Spion-Infiltration, eine bewachende Sprengstoffeinheit, die C4 legen geht |
| 3 | `SuperWeapons` | Superwaffen wählen und feuern |

- Schreibvorgänge werden nur für ein unbesiegtes Haus akzeptiert, das kein Spieler steuert (dieselbe Bedingung wie `order`). Für ein menschliches Haus sind sie `Refused`. Ein Wert von 0 lässt das Standardverhalten unverändert (Ziel 5).
- Die eigenen Reaktionen von Einheiten gehören zu keiner Domäne und laufen wie gewohnt: Zielerfassung, Vergeltung, Erntezyklus, automatisches Entfalten nach den Regeln der Einheit und Müßigverhalten. MCV-Entfalten gehört zu `Production`. Ein Computer-Arm, den eine Beanspruchung abgibt, macht weiterhin seine Zufallsziehungen und verwirft das Ergebnis (etwa den Schicksalswurf der ferngesteuerten Einheit), der Zufallsstrom verschiebt sich also nicht. Einheitenbezogene Entscheidungen (`IdleMission`, `MissionStep`, `HarvestCell`, Anhang 4.5) gehören zu keiner Domäne und werden per Bindung gefragt.
- Eine Beanspruchung gehört dem Modul, das sie geschrieben hat. Zu jedem Zeitpunkt kann eine Domäne eines Hauses nur von einem Modul beansprucht werden. Schreibt ein anderes Modul ein beanspruchtes Bit, erhält es `Refused`. Wird ein Modul deaktiviert, werden alle von ihm beanspruchten Bits gelöscht, und die native KI läuft ab dem nächsten Frame weiter (Abschnitt 3).
- Der Beanspruchungszustand wird gespeichert und in den Zustands-Hash und die Mehrspieler-Sync-Prüfung aufgenommen.

**Lobby-Sitze.** Schreibt ein Mod `Controller=yes` in `[VeraWasm]`, bietet die Lobby für jeden Computersitz eine Option „Mod-KI“ an. Ein Haus mit dieser Option startet das Szenario mit allen vier `ControlDomains`-Bits, im Besitz des Mod-Moduls, sodass native KI nie läuft. Kartenmodule können keine Controller sein. In 0.1.0 besetzt die Engine „Mod-KI“-Häuser aus den Starteinstellungen, aber die Lobby bietet die Option noch nicht an.

**Budget und Speicher.** Jedes Haus, in dem ein Modul eine Domäne beansprucht, zählt für dieses Modul als ein Sitz: Budget B = `Budget` + Sitzzahl × `SeatBudget`, wobei die Sitzzahl aus dem Beanspruchungszustand zu Beginn jedes Frames berechnet wird (Abschnitt 15.4). Es gibt keinen Export pro Haus: Das Modul staffelt die Arbeit seiner Sitze selbst in `on_frame`. Das Speicherlimit des Mod-Moduls wächst mit der Zahl der „Mod-KI“-Sitze im Raum (Abschnitt 15.4) und wird bei der Instanziierung entsprechend reserviert. Ein gewöhnliches Computerhaus während eines Matches zu beanspruchen ändert das Speicherlimit nicht.

**Befehlsergebnisse.** Ein ausgeführter Befehl löst wie gewohnt `Commanded` aus. Ein im Ausführungsschritt verweigerter Befehl löst `OrderRefused` aus: einmal für jede seiner Einheiten oder einmal für einen hausweiten Befehl (Produktion, Platzierung, Superwaffe, Verkaufen von Mauern), mit dem Grund (`RefuseReason`). Befehle und Ergebnisse entsprechen sich über (Einheit, Befehl, Ziel). `Order` trägt kein Tag.

**Lesevorgänge**

- Objekt-Sichtwinkel-Eigenschaft `Visible`: Das Sichtwinkelhaus kann das Objekt in diesem Moment sehen, unter Berücksichtigung von Nebel, Tarnung und Aufdeckung, konsistent mit dem Client jenes Spielers. Setzt man `viewpoint` in `find` auf das Haus und fügt die Klausel `Visible=1` hinzu, sieht das Modul nur die Objekte, die dieser Sitz sehen sollte. Die Engine erzwingt das nicht. Das Modul entscheidet, ob es nur sichtbare Informationen nutzt.
- Objekt-Eigenschaft `Engage` (abgeleitet, hohe Kosten, `EngageResult`): ob ein Schütze ein Kandidatenobjekt treffen kann und wenn nicht, warum. `viewpoint` in `find` auf das Schützenobjekt setzen (`Query.viewpoint` darf eine Objektreferenz sein). Sie nutzt die bestehenden Feuererlaubnis- und Schadensprüfungen der Engine erneut.
- Produktion, Ziel, Waffenabklingzeit, Entfalten, verbundene Zonen und andere Leseeigenschaften stehen in Anhang Abschnitt 7. Die Engine bietet keine Abfrage, was die native KI wählen würde. Für Bauplatzierung `find` mit einer `Placeable=1`-Klausel nutzen.

**Client, der den lokalen Spieler steuert.** Er nutzt `client_send_order`: Befehle werden wie Spielereingaben validiert, gelangen in den Befehlsstrom und werden von Replays aufgezeichnet. Der Raum-Schalter „Automatisierung erlauben“ setzt die globale Eigenschaft `AutomationAllowed`. Solange sie 0 ist, geben Clientmodul-Befehle `Refused` zurück. In 0.1.0 liest die Engine den Schalter aus den Einstellungen des Raums (standardmäßig aus), aber die Lobby bietet ihn noch nicht an. Ratenlimits stehen in Abschnitt 15.4. Clientmodule haben keinen Export pro Frame: Das SDK vergleicht `client_frame()` in der Renderfunktion und führt Entscheidungen nur aus, wenn sich der Simulationsframe ändert.

**Mikroroutinen auf der Engine-Seite** (Kiting, Rückzug, Fokusfeuer, Aktionen `AttachRoutine` und `DetachRoutine`) bleiben für später. Wenn sie fertig sind, nutzen sie die Routinen aus dem Upstream-PR #5049 erneut, zuerst in Simulationszustand umgewandelt, der gespeichert und gehasht wird.

### 7. Laufzeit-Trigger und Tags <a id="7-runtime-triggers-and-tags"></a>

Module erzeugen Trigger mit demselben Modell wie Karten:

```ts
// TypeScript-Designskizze. convoy ist das zu beobachtende Transporter-Handle.
const americans = Rules.country("Americans");
if (americans != NO_HANDLE) {
  const house = Find.houses().country(americans).first();
  if (house != NO_HANDLE) {
    const t = Trigger.on(Event.Killed).house(house).bind(convoy).enqueue(onConvoyLost).done();
    if (t != NO_HANDLE) Trigger.setEnabled(t, false);   // Pausieren; true schreiben, um fortzusetzen.
  }
}

Trigger.on(Event.CrossesHorizontalLine) // Zellereignis, in Anhang 4.1 für Zellbindung markiert.
  .bind(Cell.at(40, 52))                // Zellbindung.
  .enqueue(onLineCrossed).done();

Trigger.on(Event.TakeDamage).bind(Rules.technoType("E1")).enqueue(giPanic).done();   // Wie Wasm.Tags=: jeder E1 führt seine eigene Instanz aus.
```

- Neu erzeugte Trigger treten in die bestehende Trigger-Laufzeitliste neben die Kartentrigger ein. Sie haben deterministische IDs, disjunkt zu Karten-IDs, und die Trigger-Laufzeit speichert und hasht sie.
- Bindungen (`Wasm.Tags` in der INI, `trigger_bind` im Code) sind separate Abonnements und lassen den Tag-Slot des Objekts frei. Vorplatzierte Kartenobjekte behalten ihre Tags und erhalten zusätzlich gebundene Trigger. Eine im Code gemachte Typbindung gilt sofort für jedes Objekt dieses Typs und steht sowohl Mod- als auch Kartenmodulen zur Verfügung.
- Ein Objekt hat einen Tag, und ein Tag darf mehrere Trigger verknüpfen. Tags unterstützen Red-Alert-2-Kompatibilität. Kartentrigger hängen über Tags an. Die Eigenschaft `Tag` eines Objekts ist lesbar und darf auf einen anderen bestehenden Tag gesetzt werden, was den alten Tag wie im Original ersetzt. Module nutzen Objektbindungen und können keine Tags erzeugen. Mehrere Tags an einem Objekt bräuchten ein eigenes VERA-RFC.
- Ein Objekt mit einer Bindung oder mit einem Tag, das einen Modultrigger oder einen Trigger auf einem neuen VERA-Ereignis enthält, erhält sein eigenes Flag. Ereignisstellen lösen diese Ereignisse dann für das Objekt aus, auch wenn sein Typ keine Bindungen hat (Abschnitt 15).
- Jedes gebundene Objekt führt seine eigene Instanz eines gebundenen Triggers aus. Der Wiederholungszustand gilt pro Objekt, ein Einmal-Trigger feuert also einmal pro Objekt. Typbindungen teilen eine Triggerdefinition. Zustand pro Objekt wird nur reserviert, wenn er vom Standard abweicht, etwa nachdem ein Einmal-Trigger gefeuert hat (Abschnitt 15). Einen Trigger zu deaktivieren oder zu entfernen betrifft jede Instanz. Ist das Haus der Definition 0, ist das Triggerhaus der Eigentümer des Subjekts zur Feuerzeit. Der Tag-Halter ist das Objekt, das das Ereignis auslöst.
- Ein Objekt zu entfernen lässt seine Bindungen fallen. Der Trigger bleibt und darf mit `trigger_remove` entfernt werden. `trigger_unbind` entfernt Bindungen vorzeitig. Objekt-, Tag- und Trigger-Entfernung nutzen die bestehende Trigger-Laufzeit-Bereinigung, um Verknüpfungen zu lösen.
- Nummern: Ereignis- und Aktionstabellen sind unabhängig, und beide behalten Standard- und Ares-Nummern (Ereignisse 0..88, Aktionen 0..149). Unter 1000 gibt es nur Bedeutungen, die Standard oder andere Erweiterungen bereits haben. Neue VERA-Arten werden in jeder Tabelle ab 1000 aufwärts numeriert, und eine vergebene Nummer ändert sich nie und wird nie wiederverwendet. Entwürfe bis 0.0.25 schrieben sie ab 100000; die Engine numeriert ab 1000, Entwurfsnummer 100000 + n ist also 1000 + n. In Version 1 akzeptieren Standard-Kartentrigger ab 1000 nur Aktion 1036 (`Module`). Eine andere solche Aktion in `[Actions]` oder ein Ereignis ab 1000 in `[Events]` verweigert das Match und nennt den Trigger, da Standard ein unbekanntes Ereignis als wahr behandelt. In 0.1.0 nicht umgesetzt: Kartentrigger führen weder Aktion 1036 aus noch verweigern sie die anderen VERA-Nummern. Karten mit Modulaktionen setzen `VeraMinVersion` (0.1.0 verweigert eine Karte, deren `VeraMinVersion` neuer als das Spiel ist, aber keine Modulkarte ohne den Schlüssel).

### 8. Regeln ändern <a id="8-changing-rules"></a>

| Wann | Was sich ändern darf | Mechanismus |
| --- | --- | --- |
| `on_rules` | Jeder Regelschlüssel, neue Typen (keine KI-Definitionen, Abschnitt 6d) | `rules_set(section, key, value)` nimmt INI-Text und nutzt native INI-Reader, Klemmen und Nachbearbeitung. Im Lobby-Hash enthalten. |
| Während eines Matches, pro Typ | Ab 0.3.0 die erlaubten Schlüssel: `[General] BuildSpeed=` und `BuildTimeMultiplier=` eines TechnoTyps | `rules_set` mit INI-Text, von den nativen Readern gelesen. Andere Schlüssel und `set` auf Typ- oder globalen Regelreferenzen geben `Refused` zurück; ein Typabschnitt, der keinen TechnoTyp nennt, gibt `NotFound`. Für Änderungen pro Objekt Eigenschaften, Aktionen und Modifikatoren nutzen. |
| Während eines Matches, pro Objekt | Gesundheit, Eigentümer, Mission, Rang, Munition, Variablen und modifizierbare Eigenschaften wie Multiplikatoren | Bestehende Eigentümer pro Objekt über `set`, `modify` oder Aktionen (Abschnitt 6c). |

- `rules_get(section, key, out, cap)` liest den Rohstring, außer während der Modulinitialisierung. Häufige Schlüssel haben zudem typisierte Eigenschaften auf Typ- und globalen Regelreferenzen ([Anhang 7.7](0001-wasm-extension-modules-api.md#77-types-and-rules)), die den geparsten Wert geben, den die Engine tatsächlich nutzt. Schlüssel, die die Engine nie liest, sind nur über `rules_get` auf zusammengeführtem Text erreichbar. Während `on_rules` sieht `get` Werte, die vor der aktuellen Schicht verarbeitet wurden. Schreibvorgänge in diesem Aufruf werden für `get` nach der Schichtverarbeitung sichtbar. Ein `set` auf einer Typreferenz entspricht dem Aufruf von `rules_set` mit dem INI-Text des Werts (in 0.1.0 nicht umgesetzt: ein solches `set` gibt `Unsupported` zurück).
- Minor-Versionen öffnen Änderungen im Match Schlüssel für Schlüssel. Jeder Schlüssel muss zuerst alle seine Leser auflisten und angeben, was mit bestehenden Objekten, fliegenden Projektilen, laufender Produktion und Timern geschieht und welche Caches zu verwerfen sind. Werte gehen in ein Overlay, das die Simulation besitzt, speichert, hasht und in Replays aufzeichnet.
- Die Schlüssel von 0.3.0 sind die Produktionsschlüssel, die `Time_To_Build` bei jedem Baustart und Rate-Durchlauf liest. Ein Schreibvorgang wirkt sofort in der Modulphase: Die laufenden Bauten jedes Hauses nehmen ihre neue Rate, wie nach einer Energieänderung, und der laufende Schritt behält seinen Timer. Die Uhr der Seitenleiste vor einem Baustart liest denselben Wert. Den Wert zu schreiben, den die Regeln geladen haben, entfernt den Schlüssel aus dem Overlay. Kampfschlüssel wie `Damage` einer Waffe haben über hundert Leser und bleiben daher schreibgeschützt.
- Neue Typen können während eines Matches nicht hinzugefügt werden.
- Ist Ares oder Phobos aktiv, sehen Module dessen Regelschlüssel und können sie in `on_rules` ändern. Während eines Matches sind sie ebenfalls schreibgeschützt.

### 9. Beispiel: Flugbahnen von Projektilen <a id="9-example-projectile-trajectories"></a>

Alle vier Stufen laufen in `rules.wasm`, weil sie bestimmen, was getroffen wird. `ui.wasm` kann visuelle Effekte wie Schweife und Beleuchtung hinzufügen.

| Stufe | Mechanismus | Kosten |
| --- | --- | --- |
| 1 | Bestehende Schlüssel in `on_rules` setzen (`Arcing`, `ROT`, `Vertical`; Phobos-`Trajectory=` ist noch nicht portiert und gehörte hierher) | Keine Kosten im Match |
| 2 | Trigger für Waffenfeuern oder Projektildetonation für zusätzliche Projektile, Teilungen am Detonationspunkt oder Ketten | Pro Ereignis, nur für gebundene Typen |
| 3 | Entscheidbares `Launch` gibt einen Pfad zurück (Anhang `PathSpec`: Bézier, Parabel, Spirale oder Wegpunkte). Die Engine bewegt das Projektil in Festkomma daran entlang. | Eine Entscheidung pro Projektil |
| 4 | Entscheidbares `ProjectileFrame` pro Frame läuft in der eigenen Projektilschritt-Reihenfolge der Engine, bevor sich jedes gebundene Projektil bewegt. Der Handler liest Geschwindigkeit (`VX`, `VY`, `VZ`) und Position und liefert dann neue Geschwindigkeit, Position oder Moduldaten oder beantragt Detonation im Ergebnisbereich (Anhang `ProjectileStep`). | Ein Aufruf pro gebundenem Projektil und Frame |

- Stufen 3 und 4 sind Vorschau. Sie fügen nur Ereignisarten hinzu und brauchen keine neuen Exporte.
- Der Modulpfad (ein `ProjectileFrame`-Schritt oder ein `Launch`-Pfad) ersetzt den Schritt „Kandidatenposition berechnen“ des nativen Fortschritts: den Zielsuch-Arm, den Vertical-Arm oder die gewöhnliche Flugbahn. Davor laufen Warteanimationen und verlorene Ziele wie gewohnt, und ein dadurch beendetes Projektil wird in diesem Frame nicht gefragt; die Frame-Zündschnur der Engine hat derzeit keinen Schreiber. Die Detonationstests in den Zielsuch- und Vertical-Armen (Ankunftsschnappen, Sicherheitshöhe, Annäherungsrate, Brückendecks, `DetonationAltitude`) gehören zum ersetzten Schritt und laufen nicht mehr: Ein Modul beantragt Detonation selbst, wenn es eine will. Danach laufen wie gewohnt und in Reihenfolge die gewöhnlichen Flugbahnprüfungen (Boden, Brücke, Mauer, Gebäude, Verlassen der Karte), Reichweite, Feuersturmwände, gemeinsame Kollisionsprüfung, Näherungszünder (weiterhin gegen die beim Start eingefrorene Zielkoordinate gemessen) und Detonation. Ein normal zielsuchendes Projektil auf einem Modulpfad erhält diese gewöhnlichen Prüfungen ebenfalls. Kollision, Schaden und Gefechtsköpfe bleiben bei ihren Eigentümern.
- Geschwindigkeiten sind Festkomma (16 Nachkommabits) und konvertieren exakt zu und von der binary64-Geschwindigkeit der Engine; ein Schritt, der keine Geschwindigkeit setzt, behält jedes Bit der alten. Die Engine klemmt Modulausgaben: Geschwindigkeit, Pfadgeschwindigkeit und Verschiebung pro Frame auf 2.048 Leptons pro Achse (Abschnitt 15.4). Eine gelieferte Position ist der Kandidat, sonst aktuelle Position plus Ganzzahlteil der Geschwindigkeit. Detonation zu beantragen ist ein Treffer am Kandidaten, aber das Verlassen der Karte hat Vorrang: Das Projektil wird ohne Detonation entfernt, wie nativ. Die Kollision prüft nur den Kandidatenpunkt, nicht das Segment dorthin. Antwortet `ProjectileFrame` in einem Frame, rückt der Pfad in diesem Frame nicht vor.
- Pfade: Jeden Frame addiert die Engine die Geschwindigkeit zum Fortschritt und setzt das Projektil auf diesen Anteil der Pfadlänge L, alles in Ganzzahlen. `Bezier` nutzt die Startposition und die Punkte als Kontrollpunkte, L ist die Länge des Kontrollpolygons; `Parabola` folgt der Linie zu ihrem einen Punkt, angehoben um `4h·u(1−u)`; `Spiral` folgt derselben Linie, seitlich und nach oben versetzt um Radius `4r·u(1−u)` in einem Winkel, der sich alle `param[1]` Frames einmal dreht; `Waypoints` geht gerade durch jeden Punkt der Reihe nach. Das Ende des Pfads ist ein Treffer. Jeden Frame wird die Geschwindigkeit auf den gegangenen Schritt gesetzt, das Projektil blickt also am Pfad entlang.
- Jedes Projektil hat 16 Bytes gespeicherter und gehashter Moduldaten (`Data0` in Bytes 0..7 und `Data1` in 8..15, je ein Little-Endian-`i64`), gehalten in einer Seitentabelle nach Projektil indiziert (Abschnitt 15.1, Punkt 9) und mit `set` schreibbar. Entscheidungs-Handler können `set` nicht aufrufen. `ProjectileFrame` schreibt Moduldaten über `ProjectileStep` zurück und wahrt den schreibgeschützten Handler-Vertrag. Die verstrichenen Frames von `ProjectileFrame` zählen ab Start, wenn der Typ damals einen gebundenen Entscheider hatte oder das Projektil Pfad- oder Plandaten hat; sonst ab der ersten Anfrage.
- Um am Detonationspunkt zu teilen, die Koordinaten im `Detonated`-Datensatz nutzen ([Anhang 4.3](0001-wasm-extension-modules-api.md#43-new-delivered-events)). Die Modulaktion nutzt `CreateProjectile` mit absoluten Startkoordinaten in `ProjectileSpec`, um dort neue Projektile zu erzeugen. Das ursprüngliche Projektil im Datensatz ist bereits verschwunden.

**Salven.** Eine Modulaktion an das `Fire`-Ereignis der Waffe hängen und `CreateProjectile` für jedes zusätzliche Projektil nutzen, mit eigenem Typ, eigenen Moduldaten und eigenem Startversatz. Eigene Pfade nutzen `Launch`; sonst folgt jedes seiner nativen Flugbahn zu seinem eigenen Ziel. Die Aktion liest Schützen, Ziel und natives Projektil aus dem Ereignis (SDK-Felder `shooter`, `target`, `projectile`). Der native Schuss startet während des Einheiten-Updates, Modulschüsse starten in der Modulphase. Sie hinken genau einen Fortschritt hinterher und starten von der Position des Schützen zu jenem Zeitpunkt.

**Entscheidbares `Fire`** vermeidet diese Verzögerung. Sein Ergebnis ist ein Feuerplan: eine Liste von Projektilen, die im Ergebnisbereich erzeugt werden, jedes mit Typ, Waffe, Ziel, Moduldaten und Startversatz (Anhang `ProjectileSpec`). Der Ergebnis-Slot hält die Zahl der Einträge.

- Die Engine fragt in dem Moment, in dem der native Schuss starten würde, sobald der native Start eine Lösung und die Kugelnutzlast hat (Schaden mit seinen Multiplikatoren, ein Prisma-Unterstützungsbonus, Ares-Reichweite). Die Zufallsziehungen des Schusses sind alle geschehen, ein Plan verschiebt also keinen Zufallsstrom. Die Engine erzeugt die geplanten Projektile sofort und lässt das native Projektil weg. Ein behandelter leerer Plan feuert nichts, zählt aber als gefeuert. Eine unbehandelte Entscheidung behält das vorige Ergebnis. Das erste Glied erhält den nativen Schuss als einen Eintrag: den nativen Projektiltyp, Waffe −1 (die eigene Waffe und Nutzlast des Schusses), Ziel 0, Moduldaten 0, Versatz 0.
- Nicht gefragt: ein Schuss, dessen Start keine Lösung hat (er scheitert nativ, Feuerrate und Munition bleiben unberührt), die Arme, die keine Kugel erzeugen (`Suicide=`, Sonic, Spawner, Drain, DiskLaser) und `LimboLaunch=`-Waffen, deren Kugel den Schützen trägt (Parasit).
- Ein Eintrag gleich dem nativen (gleicher Typ, Ziel 0, Versatz 0) fliegt mit der Geschwindigkeit der nativen Kugel. Andere Einträge nehmen die skalare Startmathematik des Feuerns (ohne radiale Fächer, Vorhalt, Startstreuung, den Lobber-Hochbogen oder Gebäudeneigung) von ihrem Ursprung zu ihrem Ziel; Einträge ohne Lösung werden übersprungen. Der erste Eintrag, der eine Kugel erzeugt, übernimmt die ID der nativen Kugel, die anderen neue, auch wenn das Feuern diese erste Kugel verweigert (ein Ares-Feuersturm verbrennt sie).
- Alle anderen nativen Feuereffekte treten normal ein: Feuerraten-Timer, Munitionsverbrauch und Nachladen, Burst-Zähler, Sound, Mündungsanimation, Rückstoß, Partikelsysteme und feuerbezogenes Enttarnen oder Aufdecken. Railgun-Linienschaden sowie Laser-, Bolzen-, Strahl- und Welleneffekte zeichnen weiterhin zum nativen Ziel und wirken darauf. Was die Kugel nach dem Schuss liest (das Scalable einer Einheit, die Bombengeschwindigkeit eines Flugzeugs), liest das erste gestartete Projektil des Plans.
- Jedes geplante Projektil löst `AttackedBy` auf seinem Zielobjekt aus; `ProjectileIncoming` ist noch nicht umgesetzt. Das zugestellte `Fire`-Ereignis tritt weiterhin ein, mit `projectile` gleich 0.
- Entscheiden Mod und Karte den Schuss beide, erhält die Karte den Plan des Mods und darf ihn behalten, bearbeiten oder ersetzen.

### 10. Client-Module <a id="10-client-modules"></a>

Nach dem Aufbau des UI-Baums und dem Lesen des INI-Layouts ruft die Engine die Startfunktion des Clients auf. Jeder Render-Frame stellt Ereignisse zu, bevor er die Renderfunktion aufruft. Siehe [Client-Exporte](0001-wasm-extension-modules-api.md#22-exports).

**UI-Baum.** Die Engine besitzt die Knoten, legt sie aus und zeichnet sie. Module finden Knoten über den Teilnamen im aktiven Layout (der Abschnittsname ohne Layout-Präfix, also der Name in `Parts=`), erzeugen oder entfernen Knoten und aktualisieren Eigenschaften. Die Engine bündelt Änderungen pro Render-Frame.

**Knotenbesitz.** Jeder Knoten hält seine Quelle fest: Engine- und Mod-INI-Layout, Mod-Modul, Karten-INI-Layout oder Kartenmodul.

- Das Mod-Clientmodul darf jeden Knoten lesen, schreiben und entfernen, um die Match-UI zu ersetzen oder umzubauen.
- Mit `MapUI=overlay` darf das Karten-Clientmodul jeden Knoten finden und lesen, aber nur die Knoten der Karte schreiben und entfernen. Andere Schreib- und Entfernungsvorgänge geben `Refused` zurück. Seine neuen Top-Level-Knoten werden über der Match-UI im Overlay gezeichnet.
- `MapUI=full` gibt dem Kartenmodul dieselben Rechte wie dem Mod-Modul. `MapUI=no` überspringt das Laden der `ui.wasm` der Karte und zeigt einen Lobby-Hinweis.

Autoren liefern zwei Teile:

- **Statische Layouts** nutzen INI, ohne Vorkompilierung, und eine völlig statische UI braucht kein Modul. Mods nutzen [`veraui.ini`](../interface-layout.md) mit seinem bestehenden Ort, seiner Seitwahl, seinem Spieler-Overlay und seinen Vergleichsregeln. Module dürfen nicht annehmen, dass ein Teil existiert. Eine Karte schreibt `[VeraUI]` (`Parts=` listet Top-Level-Teile) und `[VeraUI.<part>]` (Schlüssel wie für hinzugefügte `veraui.ini`-Teile) in ihre eigene Datei. Es ist für alle Seiten gleich, fügt nur karten-eigene Teile hinzu und legt Top-Level-Teile ins Overlay. `MapUI=no` ignoriert diese Abschnitte. `MapUI=full` erweitert nur die Rechte des Kartenmoduls und lässt Karten-INI das Mod-Layout nicht ersetzen. Spieler-Layouts ändern Kartenteile nicht.
  - Beide fügen die Typen `Image`, `Bar` und `List` hinzu. Ein `Button` darf nur `Label` oder `Art` ohne `Command` haben (dann erzeugt er nur `Click`). `Text` darf `Label` statt `Value` nutzen. Zeilen und Spalten verschachteln sich in Version 1 nicht.
  - Die Suche nach Namen durchsucht zuerst die eigene Quelle des Moduls, dann Engine, Mod und Karte und nimmt den ersten innerhalb einer Gruppe erzeugten.
- **Dynamisches Verhalten** nutzt Modulcode, um Knoten nach Namen zu finden und zu aktualisieren oder neue zu erzeugen.

Siehe [Clientknoten](0001-wasm-extension-modules-api.md#710-client-nodes) für INI-Knotenarten, Layoutschlüssel und schreibbare Eigenschaften. TypeScript-Module dürfen intern Bibliotheken im React- oder JSX-Stil nutzen.

**Andere Client-Fähigkeiten.**

- Version 1 hat keine Anzeige pro Objekt (`Decoration`) oder Kartenmarker (`MapMarker`), die späteren Minor-Versionen vorbehalten bleiben. Gameplay-Eigenschaften wie Tarnung gehören zu Simulationsmodulen.
- Lokale Aktionen (`client_action`) spielen Sounds und EVA-Stimmen, bewegen die Kamera, wählen lokal aus, lassen ein Objekt blinken, zeigen eine Meldung oder registrieren einen Hotkey. Kamera, Cursor und lokale Einstellungen sind ebenfalls client-eigene Referenzen. `Camera.cell()` liest die Kamerazelle und `Camera.jumpTo(cell)` springt zu einer Zelle. Kamerawrites mit Lepton-Präzision bleiben für später. Lokale Einstellungen in Version 1 sind das schreibgeschützte `Viewer` und `IsSpectator`. Module können andere Spielereinstellungen weder lesen noch schreiben.
- Klicks auf klickbare Knoten erreichen die Karte nicht. Kartenklicks erreichen das Modul als Client-Ereignisse `MapClick` und normalerweise auch das Spiel. Setzt man `CaptureMapClick` des Cursors auf 1, gehen Kartenklicks ausschließlich an das Modul. Spiel-Hotkeys haben Vorrang vor widersprechenden Modul-Hotkeys. Der Client darf die Bildschirmposition des Cursors und die Zelle darunter lesen (Anhang 7.10).
- Einheitenauswahl und Schaltflächenklicks sind Client-Ereignisse. Um das Spiel zu ändern, eine Nachricht für `on_message` des Simulationsmoduls senden, damit Mehrspieler und Replays konsistent bleiben.
- Clientmodule können Standard-Spielerbefehle (Bewegen, Angreifen, Entfalten, Bauen usw.) über `client_send_order` ausgeben. Die Engine validiert sie wie jede Spielereingabe. Simulationsmodule nutzen dieselbe Befehlstabelle für Computerhäuser (Abschnitt 6g) und geben Einheiten jedes Hauses Missionen (`SetMission`). Nachrichten tragen eigene Logik.
- Bilder, Animationen und Modelle werden nach Namen referenziert, unabhängig vom Dateiformat, was künftige Asset-Formate (ein eigenes RFC) ohne API-Änderungen erlaubt.
- `client_log` schreibt in die Spielkonsole.
- Vom Spieler installierte UI-Module sind verschoben. Der Mod oder Raum darf sie verbieten.
- Von einem Modul erzeugte Knoten haben keinen Namen; ein Modul darf `Name` einmal mit `client_set_bytes` auf einem selbst erzeugten Knoten schreiben, eindeutig innerhalb seiner Quelle (Kartenmodul und `[VeraUI]`-Teile der Karte bilden eine Gruppe), sonst `Refused`. INI- und Engine-Knoten behalten ihre Namen, schreibgeschützt.
- `client_init` und `client_on_start` haben je ein einmaliges Budget, außerhalb des Budgets des Render-Frames.
- Clientmodule laufen nur auf dieser Maschine: Eines, das nicht lädt oder einen Trap hat, wird allein deaktiviert und seine Knoten werden entfernt; das Match läuft weiter. Nach dem Laden eines Spielstands starten Clientmodule erneut ab `client_init` (sie werden nie gespeichert) und behalten ihren lokalen Speicher.
- Ein Match mit `ui.wasm`, aber ohne Simulationsmodul reicht `SimEvent` weiterhin weiter.

**Kartentext.** Version 1 fügt kein Übersetzungsformat für Karten hinzu und nutzt CSF in den mit der Karte verteilten Dateien: eine Sprache pro Karte, unter bestehenden CSF-Regeln (`ra2md.csf` ersetzt die ganze Tabelle, additive Tabellen brauchen Ares). Eine eigenständige Kartendatei kann keine Stringtabelle tragen und nutzt bestehende CSF-Einträge oder Literaltext. Die Simulation reicht nur Labels weiter und schlägt nie CSF oder Übersetzungen nach, die Sprachdateien der Spieler beeinflussen Simulationsergebnisse also nicht.

**Speicher.** Jeder Mod und jede Karte hat einen eigenen quotenbegrenzten lokalen Schlüssel-Wert-Speicher für Einstellungen, Erfolge und Fortschritt, die nur lokal gezeigt werden (er ist kein Kampagnen-Übertrag, wird bei Ergebnissen, Neustarts oder Laden nicht zurückgerollt, und Abschnitt 6e deckt zustandsübergreifende Missionen ab), (`client_storage_read`, `client_storage_write`).

- Der Speicher eines Mods ist nach seinem `[Mod] Name` geschlüsselt. Der Speicher einer Karte ist nach ihrer Storage-ID geschlüsselt (`[VeraWasm] StorageId=`, standardmäßig der Karten-Dateiname). Bearbeitete Karten behalten den Speicher, wenn die ID gleich bleibt.
- Ein Karten-Clientmodul nutzt den Speicher der Karte auch unter einem Mod. Eine heruntergeladene Karte kann Mod-Daten weder lesen noch ändern.
- Nur Clientmodule greifen auf den Speicher zu. Daten, die ein Match beeinflussen, gelangen per Nachricht in die Simulation und werden Teil des Befehlsstroms.
- Schlüssel sind 1 bis 64 ASCII-Bytes. Ein einzelner Wert hat höchstens 16 KiB. Jeder Mod oder jede Karte erhält höchstens 256 Schlüssel und 256 KiB insgesamt, Schlüssel und Werte eingeschlossen. Ein Schreibvorgang über dem Limit gibt `Refused` zurück und lässt den Speicher unverändert. Einen Wert der Länge null zu schreiben löscht den Schlüssel. Limits sind pro API-Major-Version fest (Abschnitt 12).

**Benachrichtigungen** wandern vom Simulationsmodul zu Clients.

- Einen Namen einmal zu einer ID auflösen. Für Benachrichtigungsnamen gibt `lookup` den 32-Bit-FNV-1a-Hash des UTF-8-Namens nach ASCII-Kleinschreibung zurück (nur `A` bis `Z` falten). Das ist auf jeder Maschine und auf beiden Seiten identisch. Ein Name, der zu −1 hasht, wird beim Laden zurückgewiesen (Abschnitt 3, Schritt 7).
- Simulationsmodule deklarieren die Benachrichtigungsnamen, die sie senden. Beim Bauen schreibt das SDK die konfigurierte Liste des Modulprojekts in den Wasm-Abschnitt `vera.notify` (die Konfiguration ist SDK-Dokumentation, außerhalb der Engine-API). Clientmodule deklarieren keine Namen. Ein deklarierter Name darf keinen Client-Empfänger haben.
- `lookup` gibt `(−1, NotFound)` für einen Namen zurück, den das Simulationsmodul nicht deklariert hat, oder, auf dem Client, den kein Simulationsmodul in diesem Match deklariert hat. Die Engine hält die Tabelle deklarierter Namen, ein Client kann also keinen nicht deklarierten Namen per Hash treffen. Kollisionsprüfungen beim Laden (Abschnitt 3, Schritt 7) stellen sicher, dass jeder deklarierte Name eine ID hat.
- `send_notify(to, id, ptr, len)` adressiert den Client des Spielers von Haus `to`. Null zielt auf jeden Beobachter-Client. Jedes Clientmodul dort erhält ein `Notify`-Ereignis mit ID, Daten und Herkunft des sendenden Moduls. Replay-Zuschauer erhalten die Benachrichtigungen für die Perspektive ihres gewählten Spielers oder Beobachters. Größe und Zahl pro Frame sind begrenzt (Abschnitt 15.4). Ein Überschuss gibt `Refused` aus `send_notify` zurück.
- Nachrichten von Beobachter-Clients werden zurückgewiesen.

**Simulationsereignisse.** Das Client-Ereignis `SimEvent` reicht einige Simulation ereignisse des Spielers selbst an Clientmodule weiter: `data` und `data_len` in `ClientEventRecord` zeigen auf einen `EventRecord` im Zustellbereich (wie bei `Notify`-Daten). Die weitergegebenen Arten sind fest `Commanded`, `OrderRefused`, `TakeDamage`, `Killed`, `Birth` und `AttackedBy`, spätere Ergänzungen als Tabelleneinträge. Nur Ereignisse, deren Subjekt ein eigenes Objekt des Spielers ist, und Hausereignisse an das Haus des Spielers werden weitergegeben. `other` ist 0, wenn es ein Objekt ist, das der lokale Spieler gerade nicht sehen kann. Während des Aufholens von Frames wird nichts zugestellt.

**Client-Lesevorgänge** (`client_get`, `client_get_many`, `client_find`, `client_var_get`) legen nur offen, was die UI des lokalen Spielers zeigen kann. Benachrichtigungen tragen jede andere Information. Die Eigenschaftstabellen legen den Zugriff in ihrer Client-Spalte fest.

- Das Haus und die Objekte des Spielers (auch Superwaffen) legen Einträge mit Markierung all, own und seen offen. Eigenschaften mit Markierung sim und team sowie Modifikatorobjekte sind nur für die Simulation.
- Andere Häuser, auch Verbündete, legen nur öffentliche Information offen (Name, Land, Seite, Bündnisse, Besiegt- und Mensch-Flags). Geld, Energie, Gebäude, Produktion, Techlevel, Superwaffen und Statistiken sind verborgen.
- Derzeit sichtbare Objekte anderer Häuser legen Typ, Position, Eigentümer, Gesundheit sowie sichtbare Tönung und Laserspuren offen. Passagiere, Ziel, Mission, Rang, Munition, Modifikatoren und wahre getarnte Identität sind verborgen. Ein getarnter Feind liest sich als sein scheinbarer Typ und Eigentümer.
- Objekte unter Shroud und ungesehene fremde Objekte unter Nebel fehlen. Die Engine hält keine Kopie des letzten Sichtkontakts. Getarnte Feinde fehlen, solange sie nicht aufgedeckt sind. Geländetyp und Höhe einer Zelle sind öffentlich, weil die Kartendatei selbst öffentlich ist. Wegpunktnummern sind öffentlich. Andere Zelleigenschaften folgen den Sicht-, Sichtwinkel- oder Nur-Simulation-Beschränkungen in Anhang 7.6.
- Variablen folgen ihrer Sichtbarkeit (Abschnitt 6e). Trigger und Tags sind nur für die Simulation. Sichtwinkel-Eigenschaften nutzen nur das Haus des lokalen Spielers.
- Beobachtermodule sehen die erlaubte Sicht des Beobachters, potenziell die ganze Karte, wenn der Raum es erlaubt. Beobachter haben kein Haus. Abfragen des eigenen Hauses haben nur dort eine Antwort, wo der Raum dem Beobachter die Information dieses Hauses zeigt.
- Client-Schreibvorgänge sind auf client-eigene Knoten, Kamera, Cursor und lokale Einstellungen beschränkt. Clients können Simulationszustand nicht schreiben, die Simulation liest nie Client-Zustand, und Clients haben keinen direkten Kanal zueinander.

**Kommunikation.** Die Zustellung von der Simulation zum Client ist lokal. Clients lesen sichtbaren Zustand und Variablen, und die Simulation sendet Benachrichtigungen mit `send_notify`. Verkehr vom Client zur Simulation nutzt ausschließlich den Befehlsstrom:

- `client_send_message(ptr, len)` fügt eine Nachricht in den Befehlsstrom ein. Nach der Befehlsverzögerung erreicht sie `on_message` des Simulationsmoduls derselben Quelle im selben Frame auf jeder Maschine.
- `client_send_order(ptr, len)` sendet einen Standard-Spielerbefehl. Ab 0.3.0 darf ein Modul, während es einen Stapel Client-Ereignisse behandelt, für jede Spielereingabe des Stapels einen Befehl als den des Spielers selbst senden, wie ein Klick auf die native Seitenleiste einen sendet: ein `Click` auf einem seiner eigenen Knoten, ein `MapClick`, solange es Kartenklicks erfasst (`CaptureMapClick`), und einen pro verschiedenem Schlüssel unter seinen `Hotkey`-Ereignissen. Diese Befehle brauchen kein `AutomationAllowed` und bleiben außerhalb der Automatisierungs-Ratenlimits. Jeder andere Befehl spielt für den lokalen Spieler (Abschnitt 6i), was die globale Eigenschaft `AutomationAllowed` (Raum-Schalter „Automatisierung erlauben“) gleich 1 braucht und sonst `Refused` zurückgibt. Ratenlimits stehen in Abschnitt 15.4.
- Die lokale Aktion `BeginPlacement` (0.3.0) betritt die eigene Bauplatzierung des Spiels für das fertige Gebäude eines Typs des lokalen Spielers, wie ein Klick auf dessen Cameo: Cursor, Fundamentvorschau, Platzierungsprüfungen und der Befehl `PlaceReadyBuilding` sind die des Spiels. Das Client-Ereignis `PlacementEnded` meldet, wenn diese Platzierung endet, platziert oder abgebrochen. Zusammen mit `client_find` über Typen (`Buildable`, `ProductionQueued`), den Eigenschaften `Factory.<Kind>.*` des Hauses und den Eingabebefehlen oben kann ein Modul seine eigene Seitenleiste bauen.
- Beide Eingaben sind nicht vertrauenswürdig. Die Simulation validiert die Inhalte. Die Engine liefert den Absender, und Module können ihn nicht fälschen. Größe und Rate sind begrenzt (Abschnitt 15.4). Replays zeichnen beides auf.

Ein vollständiger Rundlauf: Der Spieler klickt eine Schaltfläche, die UI sendet eine Nachricht, die Simulation validiert sie und schreibt eine Hausvariable, und die UI liest die Variable, um die Schaltfläche zu aktualisieren.

```ts
// ui.wasm — TypeScript-Designskizze
import { ReinforcementsBought } from "./generated/vars";
const BUY_MESSAGE = new Uint8Array(1);           // Nachrichtentyp 1: Kauf.
BUY_MESSAGE[0] = 1;
let buy: Node = 0;

onStart((): void => {
  buy = Ui.find("BuyReinforcements");            // Eine Schaltfläche aus veraui.ini.
  Node.setClickable(buy, true);
});
onClientEvent(ClientEvent.Click, (e: ClickEvent): void => {
  if (e.node == buy) Client.sendMessage(BUY_MESSAGE);   // client_send_message
});
onRender((dt: f32, alpha: f32): void => {
  const me = Client.viewer();                                   // NO_HANDLE für Beobachter.
  if (me == NO_HANDLE) { Node.setVisible(buy, false); return; } // Beobachter haben kein Haus. Scope 0 (global) ist für eine Hausvariable ungültig.
  Node.setVisible(buy, ReinforcementsBought.get(me) == 0);      // client_var_get erlaubt private Variablen des eigenen Hauses des Spielers.
});
```

```ts
// rules.wasm — TypeScript-Designskizze
import { ReinforcementsBought } from "./generated/vars";
const HTNK = Rules.technoType("HTNK");

onMessage((sender: House, data: Uint8Array): void => {
  if (data.length != 1 || data[0] != 1) return;                         // Allen Inhalt nicht vertrauenswürdiger Nachrichten validieren.
  if (HTNK == NO_HANDLE) return;
  if (ReinforcementsBought.get(sender) != 0 || House.money(sender) < 2000) return;
  const tank = Action.createObject(Waypoint.cell(3), HTNK, sender);     // Belegte Zelle: NO_HANDLE (Refused).
  if (tank == NO_HANDLE) return;                                        // Nur bei erfolgreicher Erzeugung berechnen.
  Action.addMoney(sender, -2000);
  ReinforcementsBought.set(sender, 1);                                  // Beim nächsten Lesevorgang des Clients sichtbar.
});
```

### 11. Mehrspieler <a id="11-multiplayer"></a>

- Eingebettete Module reisen mit der Karte. Mod-Module sind in der bestehenden Mod-Dateiprüfung enthalten.
- Die Lobby vergleicht Modul-Hashes und benötigte API-Versionen und liest jedes `[VeraWasm] Api=` vor dem Laden von Modulen. Eine Karte oder ein Mod, das eine im Spiel des Raums nicht verfügbare API braucht, kann nicht gewählt werden. Offline wird ein inkompatibler Spielstand oder ein Replay zurückgewiesen. Jede Ablehnung nennt die benötigte Version. In 0.1.0 vergleicht die Lobby `Api=` noch nicht: Eine Karte, deren `Api=` dieses Spiel nicht bedient, scheitert beim Laden des Matches unter Nennung der Version, und das `Api=` des Mods wird nicht geprüft.
- Die `[VeraWasm]`-Schlüssel des Mods liegen in `rulesmd.ini`, im Mod-Digest enthalten, den jeder Spieler vergleicht. Keine Modulschlüssel gehören in `mod.ini`, die der Digest ausschließt.
- Die Engine liefert den nicht fälschbaren Absender jeder Nachricht. Nachrichtengröße und Zahl pro Frame sind begrenzt.
- Nur der Zielspieler oder Beobachter erhält eine Benachrichtigung. Der Autor ist für ihre Bytes verantwortlich, die die Engine nicht filtern kann.
- Mehrspieler tauscht nur Befehle aus. Sich wiederverbindende Spieler simulieren das ganze Match von Anfang an erneut, Module eingeschlossen. Modulnachrichten sind Befehle und brauchen keine zusätzliche Übertragung. Modularbeit pro Frame verlangsamt auch das Aufholen. Benachrichtigungen sind ausgesetzt, und Clientmodule laufen während des Aufholens nicht. Danach erhalten sie ein `client_on_start`.
- Spielstände und Replays zeichnen Spielversion, Modul-Hashes und API-Version auf. Eine Abweichung gegen den installierten Mod oder die Karte weist den Spielstand oder das Replay zurück und benennt die Module. Ältere Versionen weisen Spielstände und Replays neuerer Versionen mit einer Meldung zurück.
- Räume verlangen dieselbe Spielversion für alle Spieler. Räume mit gemischten Versionen können nicht starten.
- Offline können ältere Releases vor den Modulen eine Modulkarte ohne ihre Module ausführen. Sie ignorieren `[VeraWasm*]`-Abschnitte, und Modultriggeraktionen tun nichts. Bereits veröffentlichte Builds lassen sich nicht ändern, das ist also eine dokumentierte Altlast. Für folgende Builds fügt das Release unmittelbar vor der Modulunterstützung einen Kartenschlüssel `[Basic] VeraMinVersion=` hinzu (Name vorläufig), der Karten, die eine neuere Version verlangen, mit einer Meldung unter Nennung derselben zurückweist. Modulkarten setzen diesen Schlüssel.
- [Networking](../Networking.md) aktualisieren, um veröffentlichte Spiele, Räume mit gemischten Versionen und Rollbacks abzudecken.

### 12. Versionen und ABI <a id="12-versions-and-abi"></a>

- Eine Schnittstellendefinition in WIT-Syntax und maschinenlesbare Tabellen (Ereignisarten, Aktionsarten, Eigenschaften, Namensarten, Knotenarten und andere Enums) sind die einzige API-Quelle. Projektgeneratoren erzeugen Rust- und TypeScript-SDK-Wrapper, Referenzdokumentation und Kompatibilitätsprüfungen. Andere Bindungen nutzen dieselben Tabellen. WIT beschreibt die Schnittstelle. Module nutzen nicht die kanonische ABI des Component Model. In 0.1.0 nicht umgesetzt: Es gibt noch keine WIT-Datei und keinen WIT-basierten Generator. Die Tabellen liegen im Sandbox-Crate der Engine (Importliste, Eigenschafts-, Ereignis- und Aktionsnamens-Tabellen), der Anhang dokumentiert sie, und Tests prüfen das handgeschriebene Rust-SDK dagegen.
- Die binäre Schnittstelle ist eine Kernmodul-ABI: Kern-Wasm-Importe und -Exporte, `i64`-Referenzen und -Werte, `i32`-IDs, Zeiger plus Länge für Strings, Bytes und Puffer sowie Stapelergebnisse, die der Host in Modulpuffer schreibt. Host-Importe geben höchstens einen Wert zurück: Ein Aufruf, der einen Wert liefert, gibt seinen Status zurück, und der Host schreibt den Wert über Out-Zeiger in den Modulspeicher, weil stabiles Rust und AssemblyScript keine Multi-Value-Funktionen importieren können. Module dürfen intern weiterhin mehrere Rückgabewerte nutzen (Abschnitt 3). Anhangssignaturen legen Werte, Status und Paginierungspositionen fest.
- Importe und Exporte beider Schnittstellen einfrieren ([Anhang 1](0001-wasm-extension-modules-api.md#1-simulation-abi) und [Anhang 2](0001-wasm-extension-modules-api.md#2-client-abi)). Ereignisarten, Aktionsarten, Eigenschaften, Namensarten, Suchscopes, Knotenarten, Client-Ereignis- und -Aktionsarten und alle anderen Enums sind reine Anhänge-Tabellen, die in Minor-Versionen erweitert werden. `has_kind` erlaubt den Rückfall auf ältere Engines, denen ein Eintrag fehlt.
- Eine künftige Major-Version darf einen Component-Model-Adapter über die Kern-ABI legen. Bestehende Module nutzen die Kern-ABI unverändert weiter.
- Versionierte Pakete sind `vera:sim@1` und `vera:client@1`. Versionsnummern haben Major- und Minor-Anteile. Neue Majors sind inkompatibel, und jedes veröffentlichte Major bleibt dauerhaft über einen Adapter verfügbar. Minor-Releases sind additiv. Importe deklarieren das benötigte Major und das minimale Minor über den Modulnamen `vera:sim@<major>.<minor>` oder `vera:client@<major>.<minor>`. 0.1.0 setzt nur `1.0` um und akzeptiert exakt `vera:sim@1.0` und `vera:client@1.0`. Die Karte oder der Mod deklariert dieselbe Version in `[VeraWasm] Api=`. Beide Schnittstellen teilen eine Version und erscheinen gemeinsam, ein `Api=` deckt also beide ab. Die Lobby prüft das Spiel jedes Spielers dagegen. Die Ladevalidierung prüft Importe dagegen (Abschnitt 3).
- Instabile Schnittstellen liegen unter `vera:unstable/*`, verlangen ausdrückliches Opt-in und dürfen sich ohne Ankündigung ändern. Diese und `0.x`-Vorschauen liegen außerhalb der Garantie veröffentlichter Versionen. Sie haben keinen dauerhaften Adapter, und Module, die sie nutzen, laufen nur auf der Version, für die sie gebaut wurden.
- Jede veröffentlichte Version bleibt verfügbar. Ein dünner Adapter legt sich für ältere Module um die aktuelle Umsetzung. Er übergibt ihnen nie einen undefinierten Wert. Er unterdrückt Ereignisse, die in ihrer Tabelle fehlen, verbirgt neuere Eigenschaften und bildet neuere Status- oder Enum-Werte auf in ihrer Version definierte Werte ab, gemäß den Zuordnungen in der Schnittstellendefinition.
- Die CI baut und fährt Kompatibilitätsfälle für jede veröffentlichte Version aus Rust-SDK-Quellen im Repository. Es werden keine Wasm-Binärdateien eingecheckt. Jedes Release fügt Fälle hinzu. In 0.1.0 führen Engine-Tests die Rust-Beispielmodule aus, wenn ihnen ihre gebauten `.wasm`-Dateien gegeben werden. Es wurde noch keine Version veröffentlicht.
- Messeinheiten, Host-Funktionskosten, Standardbudgets und Limits sind pro Major-Version fest (Abschnitt 4).
- Funktionen und Einträge dürfen mit Autorenwarnungen veraltet werden. Sie werden nie aus einer veröffentlichten Version entfernt.
- Veröffentlichte Funktionen, Eigenschaften und Tabelleneinträge behalten ihre Einheiten und Bedeutung. Änderungen brauchen einen neuen Eintrag oder eine neue Version.
- `vera.actions`, `vera.notify`, `vera.vars` und `vera.delivery` (Deklaration des Zustellbereichs) nutzen [feste Layouts benutzerdefinierter Abschnitte](0001-wasm-extension-modules-api.md#custom-sections), beginnend mit einer Formatversion. Namen sind UTF-8, beschränkt auf ASCII, mit reiner ASCII-Fallfaltung.
- Modulaktionen und Entscheidungs-Handler nutzen vom Modul gewählte 32-Bit-Dispatch-Schlüssel in Triggerdefinitionen. Ereignisdatensätze tragen den Schlüssel, und die vom SDK erzeugten `on_events` und `on_decide` verteilen danach. Handler brauchen keine eigenen Wasm-Exporte. `vera.actions` bildet Namen auf Schlüssel ab. Nur aus der INI oder Karten referenzierte Handler brauchen Namen. Schlüssel sind lokal zum Modul. Quellenübergreifende Namen lösen nur in der INI auf (Abschnitt 2).
- Die INI-Registrierung (Abschnitt 6h) nutzt keinen benutzerdefinierten Abschnitt: Die Initialisierungsfunktion registriert Schlüssel, Registrierungen und Modulereignisnamen über `ini_register`, und Entwicklungswerkzeuge lesen sie, indem sie nur die Initialisierungsfunktion in einer Sandbox ausführen.

### 13. Werkzeuge <a id="13-tooling"></a>

| Bedarf | Bereitstellung |
| --- | --- |
| Einstieg | TypeScript- und Rust-Vorlagen für `rules.wasm` und `ui.wasm`; ein Beispielmod pro Sprache |
| Größe | Kleine Release-Builds im SDK, Größenhinweise je Sprache, Einbettungslimits für Karten |
| Karten | `asset`-Befehle zum Einbetten, Extrahieren und Prüfen von Modulen |
| Iteration | Watch-Modus des SDK baut bei Speichern neu. Im Offline-Entwicklermodus beobachtet und lädt das Spiel `.wasm`-Dateien neu und setzt den Modulzustand zurück. |
| Fehler | Den fehlschlagenden Export und den Fehler im Spiel zeigen. Das SDK übergibt Fehlerdetails und Quellort an die Engine. Trägt ein Modul Debug-Informationen, zeigt der Stacktrace eines Traps Quelldatei und Zeile. |
| Debugging | Im Entwicklermodus (nur offline, Desktop): Wasm-Coredumps bei Trap; Haltepunkte, Einzelschritte, Lokale und Aufrufstack inspizieren und Schreibvorgänge in den Modulspeicher beobachten; Sampling-Profile pro Funktion, als Dateien geschrieben, die Firefox Profiler öffnet. Debug-Instrumentierung ändert die Operationszahl nicht. |
| Kosten | Overlay pro Modul und Frame: Operationen und Engine-Arbeit in seinem Auftrag (Abfragen, Hashing), Triggerzustellungen, Entscheidungsanfragen und -überspringungen, eingereihter Rückstand und genutzter Speicher (`memory.size`). Bei `bindAllTypes`-Triggern warnen. |
| Dokumentation | Aus Schnittstelle und Tabellen erzeugte Referenz, aufgabenbezogene Tutorials |
| Karten-Editor | Daten-Dateieinträge für neue Ereignisse und Aktionen in FinalAlert2 |
| Testen | Modulkarten kopflos ausführen und Ergebnisse mit dem bestehenden kopflosen Szenario-Runner prüfen |

In 0.1.0 umgesetzt: die `asset`-Befehle `wasm-check`, `wasm-embed` und `wasm-extract` (nur für Simulationsmodule: Sie schreiben weder `[VeraWasmUIPack]` noch prüfen oder extrahieren sie `ui.wasm`), der Hinweis im Spiel, der ein gestopptes Modul und seinen Fehler nennt, Modul-`log`-Zeilen in der Chatliste (8 pro Frame) und der Logdatei, die Beispielmodule und -mods des Rust-SDK, ein Modder-Leitfaden und Tutorials sowie kopflose Tests über den Szenario-Runner. Die übrigen Zeilen sind in 0.1.0 nicht umgesetzt.

### 14. Projektvertrag <a id="14-project-contract"></a>

- Unterstützung für Erweiterungsmodule erscheint in jedem Build. Sie ist von den Browser-Build-Features `wasm`, `wasm-net` und `wasm-threads` zu unterscheiden. Zur Laufzeit einschalten, wenn ein Mod oder eine Karte ein Modul liefert oder einen Erweiterungsschlüssel nutzt (`Wasm.Tags`, Filter, INI-atomare Aktionen, `[VeraWasm]`). Gameplay nie hinter ein Build-Feature legen. Module einzuschalten schaltet den Modifikator-Eigentümer ein (Abschnitt 6c).
- Die Wasm-Laufzeit pro Plattform wählen, hinter Plattform-Build-Features, wie der Projektvertrag es erlaubt. Der Desktop nutzt eine native Engine (Wasmtime, mit ausgeschaltetem Fuel und ausgeschalteter NaN-Kanonisierung). Der Browser nutzt seine eigene WebAssembly-Engine (offene Frage 1). Eigenständige WASI-Werkzeuge nutzen den wasmi-Interpreter. Alle führen dieselben umgeschriebenen Bytes aus (Abschnitte 3 und 4). Die Simulation greift über dieselbe Schnittstelle darauf zu und hält `vera20k-core` und `sim/` für Browser baubar. Eine Browser-Modulinstanz gehört zum Hauptthread, ein Browsermatch mit Modulen behält seine Simulationstakte also dort.
- Jeder Modulaufruf greift über seinen bestehenden Eigentümer auf Zustand zu. Eigenschaften, Modifikatoren und Variablen haben je einen Eigentümer. Die API führt keinen konkurrierenden Zustand ein.
- Das Feature für Modder unter `docs/` dokumentieren. `docs/en/modding.md` aktualisieren, das Mods derzeit als Daten beschreibt und sagt, VERA20k führe ihre Programme nicht aus. Erklären, dass Module in einer Sandbox ohne Datei- oder Netzzugriff laufen und Simulationsmodulen auch der Uhrzugriff fehlt. Das Mods-Menü und die Kartenliste müssen Mods und Karten mit Modulen kennzeichnen.
- Modulfehler im Spiel und in Logs melden.

### 15. Leistung <a id="15-performance"></a>

20.000 Einheiten und 30 Häuser als Leistungsbasis nutzen ([Budget des Simulationsthreads](../sim-thread.md)). Heiße Pfade nutzen IDs oder bei der Initialisierung zwischengespeicherte Referenzen. Namen für Initialisierung und seltene Regeländerungen reservieren. Stapel-Lesevorgänge, Paginierung und Ereigniszustellung nutzen Modulpuffer. Suchen allokieren keinen Speicher, und die Sortierkosten skalieren mit den Ergebnissen. Projektdaten pro Frame direkt in die Ergebnisbereiche des Moduls schreiben. Das SDK liest Ereignisse an Ort und Stelle, ohne Wrapper pro Objekt oder Ereignis zu allokieren.

#### 15.1 Umsetzungsvoraussetzungen <a id="151-implementation-requirements"></a>

Jeden der folgenden Punkte als Abnahmekriterium für die Umsetzung prüfen.

1. **Kein Modul-Overhead, wenn keines da ist.** Jede Ereignisstelle und jeder Entscheidungspunkt prüft zuerst ein Flag. Ist es klar, baut sie keine Nutzlast und führt keinen weiteren Modulcode aus. Jedes gebundene Objekt und jedes Objekt, das einen Tag mit einem Modultrigger erhält, setzt sein eigenes Flag (Abschnitt 7). Diese Flags in einer Seiten-Spalte im Entity-Speicher halten, damit die Prüfung das Objekt nicht lädt. Bindungsflags für Typen, Waffen, Gefechtsköpfe und Projektiltypen liegen in veränderlichen Simulationstabellen. Regeldaten sind während eines Matches schreibgeschützt, Typbindungen können sich ändern.
2. **Wirksame Werte bei Änderung zwischenspeichern.** Einen Modifikator hinzuzufügen, zu entfernen oder ablaufen zu lassen berechnet die betroffene wirksame Eigenschaft neu und speichert sie am Entity. Heiße Schleifen (Bewegung, Feuerberechtigung und Zielbewertung) lesen nur diesen Cache, ohne Seiten-Tabellen-Nachschlagen oder Modifikatorkomposition. Eine unmodifizierte Eigenschaft liest ihren Basiswert. Absolute Ablaufframes speichern und Modifikatoren nach Ablauf bündeln. Die Kosten pro Frame skalieren nur mit den in diesem Frame ablaufenden Modifikatoren. `Remaining` aus dem Ablauf ableiten. Das entspricht den bestehenden Multiplikatorschichten der Engine.
3. **Phobos-Lesestufen, Operationsreihenfolge und Rundung für äquivalente Modifikatoren nutzen** (Abschnitt 6c), auf Q16.16-Präzision. Gemeinsamer Code erscheint in jedem Build. Laufzeitschalter aktivieren Phobos-Schlüssel oder Modulmodifikatoren unabhängig. Kein Build-Feature gated sie (Abschnitt 14).
4. **Nur bei Übernahme entscheiden.** Entscheidbare Ereignisse synchron in deterministischer Übernahmereihenfolge der Engine aufrufen. Spekulative oder parallele Vorberechnung (Zielerfassungs-Vorschauen, Pfadsuche-Stapel, Verfolgungsbewertung) darf ihre Ergebnisse verwerfen und stellt nie Anfragen. `count` ist immer 1 (Abschnitt 6f). Zugestellte Ereignisse treten ebenso bei Ergebnisübernahmen ein und nie während spekulativer Berechnung (Abschnitt 5).
5. **Zufall der Entscheidungs-Handler** nutzt einen aus der Anfrage abgeleiteten Teilstrom (Schlüssel in Abschnitt 4), die Zahl der Entscheidungsaufrufe ändert also nie den Hauptstrom des Moduls (Abschnitt 4). Ein Handler darf seinen eigenen Modulspeicher schreiben, da Aufrufe bei der Übernahme in deterministischer Reihenfolge erfolgen.
6. **`ProjectileFrame`** (Vorschau) läuft in der Projektilschritt-Schleife der Engine in Engine-Reihenfolge, unmittelbar bevor sich das Projektil bewegt (Abschnitt 9). Es gibt keine separate Vor-Schritt-Phase.
7. **Hashing des Modulspeichers.** Nur den bisher gewachsenen Speicher hashen (`memory.size`). Durch Seiten rotieren, pro Frame 1/15 hashen und mit zwischengespeicherten Digests anderer Seiten kombinieren. Die Seitenzahl geht in den Digest ein, und neue Seiten erhalten Digest 0 bis zu ihrer Runde, statt im Frame ihres Erscheinens zusammengehasht zu werden, es gibt also keine Spitze. Der Digest arbeitet auf Wörtern und bleibt am Speicherlimit innerhalb des Ziels aus Abschnitt 15.4. 0.1.0 digestet jede 64-KiB-Seite mit XXH32 und erneuert Seite p in Frames, in denen p ≡ frame (mod 15).
   - Der **rotierende Hash** dient Mehrspieler-Sync-Prüfungen und Zustands-Hashes, die während eines Matches periodisch aufgezeichnet werden. Er garantiert nur, dass eine Seitenabweichung, die bis zur nächsten Runde dieser Seite besteht, innerhalb von 15 Frames nach dem Schreibvorgang sichtbar wird, Digest-Kollisionen ausgenommen. Eine Abweichung, die zwischen Prüfungen erscheint und verschwindet, auch eine mit der Periode der Rotation, wird möglicherweise nie gesehen.
   - Der **volle Hash** wird bei Bedarf berechnet. Er liest den gesamten aktuellen Modulspeicher neu, nutzt und aktualisiert zwischengespeicherte Digests nicht und deckt sonst ab, was der Zustands-Hash abdeckt. Äquivalenz von Speichern und Laden, plattformübergreifende Konsistenz und Replay-Endpunktprüfungen müssen ihn nutzen. Um den ersten abweichenden Frame zu finden, auf jeder Maschine erneut abspielen und ihn jeden Frame berechnen.
   - **Spielstände** halten Modulbytes, Seitenzahl, nichtleere Seiten in aufsteigender Seitenreihenfolge (aneinandergereiht, DEFLATE-Stufe 1), Globals und die rotierenden Digests. Beim Laden zuerst Seitenzahl und entpackte Länge gegen die Limits prüfen. Rotierende Digests halten nur Online-Prüfungen nach dem Laden gleich einem durchlaufenden Spiel und sind kein Beweis, dass der Speicher korrekt wiederhergestellt wurde. Den zusammengeführten Regeltext nicht erneut mit Modulen speichern (in 0.1.0 nicht umgesetzt: ein Modul-Spielstand trägt ihn noch).
8. **Darstellungs-Schnappschüsse schließen Modulzustand aus.** Kopien pro Frame zum Zeichnen schließen Modulinstanzen, linearen Speicher und Globals aus.
9. **Sparse Instanzen und Seitentabellen.** Variablen, Modifikatoren, Bindungen und Moduldaten pro Projektil in referenzindizierten Seitentabellen speichern, Typbindungen in typindizierten Tabellen. Nur für Objekte und Typen reservieren, die sie nutzen. Triggerzustand pro Objekt nur reservieren, wenn er vom Standard abweicht (Abschnitt 7). Diese Tabellen speichern und hashen. Ihren Beitrag zur Sync-Prüfung jedes Frames bei Schreibvorgängen inkrementell aktualisieren, ohne jeden Frame alle Einträge zu durchsuchen.

10. **Engine-Arbeit im Auftrag von Modulen ist begrenzt.** Abfragen prüfen, ob sie fällig sind, bevor sie Halter sammeln, und Halter von Typbindungen stammen nicht aus dem Durchsuchen jedes Objekts pro Frame. Suchen nutzen Haus-, Typ- und Bereichsindizes. Hinzufügen und Entfernen von Warteschlangeneinträgen, Bindungen und Modifikatoren wächst nie quadratisch mit den Summen. Diese Arbeit wird entweder dem Modul berechnet oder hat eine Grenze pro Frame unabhängig von der Objektzahl, und das Kosten-Overlay zeigt sie.
11. **Schalter statt Entscheidungen pro Frame (0.3.0).** Haus-Produktionssteuerung liest die Engine in ihren eigenen Schleifen, nie beim Modul erfragt. `IgnorePrerequisites` und eine `ProductionAllowed`-Gewährung sind eine Flag-Prüfung in CanBuild. `BuildTimeMultiplier` und die laufenden Produktionsschlüssel werden gelesen, wo `Time_To_Build` berechnet wird (Baustart und Rate-Durchläufe), und eine Änderung lässt den Rate-Durchlauf des Hauses einmal neu laufen. `InstantProduction` geht nur die Fabriken der Häuser durch, die es halten, nach dem Factory-Sweep. Ohne diese ist jeder Lesevorgang eine Leerkarten-Prüfung. Ein `ProductionAllowed`-Entscheider, der an viele Typen gebunden ist, kostet stattdessen einen `on_decide`-Aufruf pro Haus und Typ in jedem Frame, das Heben der Schranken eines ganzen Hauses ist also eine Eigenschaft, keine Entscheidung.

#### 15.2 Harte Grenzen für Module <a id="152-hard-limits-on-modules"></a>

Dies sind vorgeschlagene Standardwerte, mit Werten in Abschnitt 15.4, pro API-Major fest (Abschnitt 12), sobald Messungen sie bestätigen (offene Frage 7).

- **Operationsbudget pro Frame.** Jedes Modul erhält ein Budget pro Frame unabhängig von der Datensatzzahl. Die langsamste Maschine bestimmt die Gleichschritt-Geschwindigkeit, Messung verlangsamt Modulcode, und Browser können noch langsamer sein. Das Budget für die langsamste unterstützte Plattform bemessen: Der Vorschlag sind dort etwa 2 ms an Operationen. Überschussarbeit auf den nächsten Frame verschieben und Datensätze eingereiht lassen (Abschnitt 5). Ein Modul, das innerhalb der Rückstandsgrenze nicht mithalten kann, deaktivieren und melden.
- **Speicherlimits.** Kartenmodule: 16 MiB. Mod-Module: 32 MiB, plus 8 MiB für jeden „Mod-KI“-Sitz im Raum (Abschnitt 6i). Die Umschreibung deckelt den Speicher auf dieses Limit (Abschnitt 3).
- **Ereignisse nach Bindungsumfang auslösen.** Hochfrequente Ereignisse und entscheidbare Ereignisse mit Objekt- oder Typbezug feuern nur für entsprechende Bindungen. Globale Entscheidungen folgen der Ereignistabelle (Abschnitte 5 und 6a). Das Kosten-Overlay warnt bei `bindAllTypes` (Abschnitt 13).
- **Abgeleitete Eigenschaften berechnen.** Dem besitzenden Modul das Auswerten abgeleiteter Eigenschaften wie `NearbyEnemyCount` und `TargetInRange` in einem Filter berechnen (Abschnitt 6a). Die Eigenschaftstabellen markieren teure abgeleitete Eigenschaften. In 0.1.0 kostet jeder Host-Aufruf 50 Operationen plus seine Arbeit: 10 pro von `get_many` gelesenem Wert und pro von `find` zurückgegebener Referenz, 2 pro von `find` geprüftem Kandidaten plus 6 pro Klausel und 60 weitere pro Kandidat für eine Klausel auf einer Eigenschaft „abgeleitet, hoch“.

Sofern jeder Host-Aufruf vorab nach Arbeit berechnet wird und Engine-Arbeit in seinem Auftrag begrenzt ist (15.1 Punkt 10), gerät ein schlecht geschriebenes Modul ins Hintertreffen oder wird deaktiviert, wenn ein einzelner Aufruf sein Limit überschreitet oder sein Rückstand überläuft. Es kann das Match weder blockieren noch desynchronisieren.

#### 15.3 SDK-Standardwerte <a id="153-sdk-defaults"></a>

SDKs und Vorlagen staffeln periodische Arbeit nach Objekt oder Haus. Ein `get_many` für mehrere Objekte oder Eigenschaften nutzen. Filter für Bedingungen nutzen, die vor dem Einreihen geprüft werden können. Bereichswirkungen nutzen langlebige Modifikatoren, die beim Eintritt hinzugefügt und beim Austritt entfernt werden.

#### 15.4 Vorschauwerte <a id="154-preview-values"></a>

Dies sind Vorschau-Standardwerte, keine eingefrorenen Werte. Mit „messen“ markierte Werte frieren mit Version 1 erst nach den Messungen in offenen Fragen 7 und 17 ein. Die Tabelle nennt die Werte, die 0.1.0 durchsetzt. Wo ein Entwurfswert abweicht oder noch nicht durchgesetzt wird, sagt die Zeile es.

| Punkt | Wert | Grundlage |
| --- | --- | --- |
| Frame-Budget B | Mod standardmäßig 500.000, gedeckelt auf 500.000. Karte standardmäßig 100.000, bis 500.000 vom Mod gesetzt. Jeder beanspruchte Sitz addiert `SeatBudget` (standardmäßig 500.000, gedeckelt auf 500.000): B = Budget + Sitzzahl × SeatBudget. Jedes unter 20.000 konfigurierte Budget verweigert das Match. | Messen: zuerst Host-Kosten kalibrieren. Ein Match 1 gegen 7 im Browser-Build ist der schlechteste Fall (offene Frage 7). |
| Vom Spieler gesetztes Budget | `[VERA] WasmBudget=` in `VERA.INI` überschreibt `Budget=` des Mods (mit derselben Deckelung und Untergrenze). Einzelspieler nutzt es direkt. Online wird der Wert des Hosts eine Raum-Einstellung, mit den anderen Raum-Einstellungen verglichen, und eine Abweichung verhindert den Matchstart. | Das Budget ist Simulationssemantik und muss auf jeder Maschine identisch sein |
| Entscheidungsbudget | B/2 pro Frame, höchstens 20.000 pro Aufruf. `Defeat` separat B/4 pro Frame. | Messen |
| Einmalige Budgets | `vera_init`, `on_rules` und `on_scenario_start` je 5.000.000. Die INI-Datensätze beim Szenariostart (Abschnitt 6h) teilen das Budget von `on_scenario_start`. `client_init` und `client_on_start` je 5.000.000. Höchstens 16.384 Schreibvorgänge pro `on_rules`-Schicht (in 0.1.0 nicht durchgesetzt). | Messen |
| Speicher | Karte 16 MiB, Mod 32 MiB, plus 8 MiB pro „Mod-KI“-Sitz | Messen: Seiten-Digests ≤ 0,5 ms pro Frame am Limit |
| Modulgröße (entpackt) | 8 MiB für jedes Modul, Mod oder Karte. Die 2 MiB pro Kartenmodul des Entwurfs werden in 0.1.0 nicht angewandt. | Kartenübertragungslimit ist 8 MiB |
| Form beim Laden | 20.000 Funktionen. 1 MiB Körper. Je 4.096 Einträge in `vera.vars` und `vera.notify`. In 0.1.0 nicht geprüft: 1.024 Lokale pro Funktion, 256 verschiedene Importe, 1.024 Exporte, 1.024 veränderliche Globals, 65.536 Tabelleneinträge, 10.000 Typen, je 10.000 pro Segmentart und 4.096 Einträge in `vera.actions`. | Schlechteste Kompilierzeit messen |
| Aufrufstack | 8.192 gewichtete Slots: jeder Aufruf wiegt 4 plus seine Parameter und deklarierten Lokale, also höchstens 2.048 Aufrufe. Kein separates Stufenlimit. | Ein Chrome Web Worker hielt etwa 10.500 leere Frames, Wasmtime mit 512 KiB Stack mehr als 2.048 |
| Zustellung | Höchstens 16 pro Aufruf innerhalb des Zustellbereichs (der Bereich des Rust-SDK hält 8). 1.024 pro Frame. Rückstand 16.384, Warteschlange 17.408. | Datensätze pro Frame in der Schlacht messen |
| Suche | Pro Aufruf höchstens 16.384 Einträge prüfen und nicht mehr, als die Hälfte des Budgets des aufrufenden Rückrufs bezahlt (mindestens einen), mit nichtnull-`next`, wenn unerledigt, auch wenn nichts passte. Schlüssel ohne Eintrag, etwa Zellen außerhalb der Karte, werden ebenfalls berechnet und gedeckelt. `.first()` folgt `next`. | Begrenzt die Arbeit eines Host-Aufrufs. Das Budget begrenzt weiterhin den Rückruf, Suchen länger als B werden vom Modul über Frames paginiert. |
| Filterklauseln | 16 pro Ereignis und pro Abfrage | Je 16 Bytes im Layout |
| Trigger | 256 pro Modul, darunter 16 Objekt-Abfrageereignisse (ein objektgebundenes `Timer` zählt als eines). 16 Ereignisse und 32 Aktionen pro Trigger, 1.024 Bytes pro Aktionstext. Bindungen sind in 0.1.0 nicht gedeckelt (Entwurf: 65.536). | Messen |
| Abfrageintervall | ≥ 1 Frame für jede Abfrage und `Timer`. Die Untergrenze von 15 Frames für Objekt-Scope-Abfragen und `Timer` aus dem Entwurf ist in 0.1.0 nicht umgesetzt. | Messen |
| Ketten | Tiefe 8. 256 verkettete Auslösungen pro Frame, eine Zählung für beide Quellen. 4.096 ausstehend pro Quelle. | Messen (offene Frage 17) |
| Modifikatoren | 4.096 pro Herkunft. Die Grenze von 64 Schichten pro (Herkunft, Objekt, Eigenschaft) ist in 0.1.0 nicht umgesetzt. | Speicher messen |
| Variablen | 262.144 Nichtstandardwerte pro Modul (in 0.1.0 nicht durchgesetzt) | Spielstände und Hashing messen |
| Befehle | 256 und 4.096 Einheiteneinträge pro Frame, 1.024 Einträge pro Befehl | Befehlsschritt messen |
| Log | Jede Zeile geht in die Logdatei. Die Chatliste zeigt 8 Zeilen pro Frame, je 160 Zeichen. Die 64 Zeilen pro Frame und 256 Bytes pro Zeile des Entwurfs werden nicht angewandt. | Überschuss wird nicht gezeigt |
| Benachrichtigungen | 256 Bytes, 256 pro Frame | In Phase 2 messen |
| Nachrichten | 96 Bytes. 2 pro Spieler und Quelle pro Frame und 16 in beliebigen 15 Frames. | In Phase 2 messen |
| Client | 100.000 Operationen und 1.024 Ereignisse pro Render-Frame. Höchstens 32.768 Ereignisse warten pro Quelle. 256 Hotkeys pro Modul, Namen bis 64 Bytes. | In Phase 2 messen |
| Clientmodul-Befehle | 1 pro Einheit pro 15 Frames. 4 hausweite Befehle pro 15 Frames. Ein Überschuss gibt `Refused` zurück und gelangt nicht in den Befehlsstrom. | Abschnitt 6i |
| INI-Registrierung | 4.096 Namen pro Modul. Namen 1 bis 63 Bytes. | Abschnitt 6h |
| Ergebnisbereiche | `Fire` 768 Bytes, `Launch` 416 Bytes, `ProjectileFrame` 56 Bytes, `MoveFrame` 16 Bytes, `PathFound` 192 Bytes (24 Zellen), `MissionStep` 24 Bytes, andere 0. Ein Bereich ist kleiner, wenn der Zustellbereich des Moduls hinter dem Datensatz weniger hält. | Aus den Anhangslayouts |
| Projektile | Geschwindigkeit, Pfadgeschwindigkeit und Verschiebung pro Frame höchstens 2.048 Leptons pro Achse und Frame; Schusspläne höchstens 16 Einträge, Pfade höchstens 16 Punkte | Aus den Anhangslayouts; noch zu messen |

## Verfahren <a id="process"></a>

1. **Entwurf.** Dieses Dokument öffentlich diskutieren. Jede Revision erhöht die RFC-Version und aktualisiert die [Revisionshistorie](#revision-history).
2. **Offene Fragen klären.** Die Fragen unten mit Wegwerf-Experimenten beantworten und die Schlussfolgerungen hier aufnehmen.
3. **Abnahme.** Die Entwicklung beginnt, nachdem der Maintainer eine Version als angenommen markiert. Phase 1 und 2 wurden als Vorschau umgesetzt, während der Text noch Entwurf war. Version 0.1.0 gleicht den Text an diese Umsetzung an, und die Abnahme bleibt offen.
4. **Vorschau.** Die API als `0.x` veröffentlichen; brechende Änderungen sind erlaubt und werden protokolliert. Vorschauen liegen außerhalb der Garantie veröffentlichter Versionen (Abschnitt 12). Mindestens eine echte Mission oder einen Spielmodus neu umsetzen und externe Modder zum Ausprobieren einladen.
5. **Stabilisierung.** Funktionen in `vera:sim@1` und `vera:client@1` einfrieren. Tabellen enthalten nur Einträge mit Markierung `v1` im Anhang. Jeder muss umgesetzt sein, sich in jedem Build und auf jeder unterstützten Plattform gleich verhalten, von `has_kind` wahrheitsgemäß gemeldet werden und einen Kompatibilitätsfall haben. Sonst als `later` für eine Minor-Version markieren. `DamageIncoming` und `TargetArmor` erst einfrieren, nachdem die Schildfälle in Abschnitt 6f bestehen. Kompatibilitätsfälle zur CI hinzufügen.
6. **Wachstum.** Jeder Stapel neuer Tabelleneinträge (Ereignisarten, Aktionsarten, Eigenschaften) oder neuer Funktionen erhält ein kleines Folge-RFC und eine neue Minor-Version.

Geplante Reihenfolge nach der Abnahme:

| Phase | Umfang |
| --- | --- |
| 1 | `rules.wasm`: Standard- und neue Ereignisse und Aktionen, Filter, Eigenschaften und Modifikatoren, Variablen, Suche, KI-Aktionen und -Eigenschaften, Typ-Tag-Bindungen, Objektbindungen und Triggeraktionen, die ersten drei entscheidbaren Ereignisse und die Vorschau-Schildereignisse (Abschnitt 6f), INI-Registrierung (Abschnitt 6h), Hausdomänen-Beanspruchungen, `OrderRefused` und die Leseeigenschaften zum Steuern eines Hauses (Abschnitt 6i), Karteneinbettung, `asset`-Befehle, TypeScript- und Rust-SDKs und Vorlagen |
| 2 | `ui.wasm`: UI-Baum mit INI-Layout, Knotenarten und -eigenschaften, Client-Ereignisse, Sichtbarkeitsfilterung, Nachrichten und Benachrichtigungen |
| 3 | Eine echte Mission mit Modulen neu umsetzen, mit externen Moddern testen und Version 1 einfrieren |
| Später | Zusätzliche entscheidbare Ereignisse einzeln, Modulflugbahnen (`Launch`, `ProjectileFrame`), Peer-Aufrufe, Spieler-UI-Module |

Stand bei 0.1.0: Phase 1 ist in der Engine, mit den Steuerpunkten, den Vorschau-Entscheidungen der Abschnitte 6f und 9 und den Rust- und TypeScript-SDKs. Die Lobby bietet noch keine „Mod-KI“-Sitze und keinen Schalter „Automatisierung erlauben“ an. Phase 2 ist in der Engine, außer dem Lobby-Hinweis für `MapUI=no`. Phase 3 hat nicht begonnen. Punkte, die dieser Text als „in 0.1.0 nicht umgesetzt“ markiert, bleiben in ihrer Phase offen.

## Gestaltungsspielraum <a id="design-scope"></a>

Kern-Wasm-Module und versionierte Funktionstabellen nutzen. Simulationsmodule können den vollen Zustand lesen. Clients lesen gemäß lokaler Sichtbarkeit, und Kommunikation zwischen Clients läuft über die Simulation. Gewöhnliche Ereignisse werden gebündelt. Synchrone Entscheidungen dürfen Modulspeicher schreiben und Entscheidungs-RNG-Teilstrome nutzen. Datengetriebene Trigger, Phobos-Flugbahnen und AttachEffect beibehalten.

## Mögliche zukünftige Richtungen <a id="possible-future-directions"></a>

Außerhalb von Version 1. Jeder Punkt erhält ein Folge-RFC oder eine neue Minor-Version.

- Zusätzliche zugestellte Ereignisse: `Built` (`other` Erbauer), `Idle` (Mission endete ohne eingereihte Mission), `MoveFailed` und `Arrived` (`cell` Ziel), `Stunned` und `Unstunned` (`other` Quelle), `Spotted` und `Lost` (`house`, das das Objekt aus den Augen verlor oder gewann), `AmmoChanged` (`value` alt, `value2` neu), `HouseDefeated`, `PlayerLeft` und `StorageFull` (`house`), `MotionEnded` (`value` Grund).
- Vom Modul definierte eigene Missionen, pro Frame ausgeführt.
- Der KI beibringen, Mechaniken von Mods zu nutzen.
- Mehrere Tags an einem Objekt.
- Ein Modifikator für die Zielsuche unter Verbündeten.
- Mikroroutinen auf der Engine-Seite (`AttachRoutine`, `DetachRoutine`, Abschnitt 6i).
- Regeländerungen im Match pro Typ (Abschnitt 8), vom Modul geschriebene KI-Definitionen (Abschnitt 6d) und mehrsprachiger Kartentext.
- Datenbindung im UI-Baum (eine Knoteneigenschaft an eine öffentliche Variable binden) und ein Client-Hook zum Umschreiben von Befehlen.
- Modulflugbahnen (`Launch`, `ProjectileFrame`), Bewegungsaktionen, Peer-Aufrufe und vom Spieler installierte UI-Module (siehe geplante Phasen oben).

## Offene Fragen <a id="open-questions"></a>

Die Fragenummern bleiben unverändert, damit frühere Diskussionen weiter auflösen. **Entschieden**: Die Antwort steht im Haupttext. **Zu messen**: Es gibt eine vorläufige Antwort, die mit Version 1 erst nach dem genannten Experiment einfriert.

1. **Browser (in 0.1.0 entschieden).** Der Browser-Build führt Module mit der eigenen WebAssembly-Engine des Browsers aus, auf denselben umgeschriebenen Bytes wie native Builds (Abschnitte 3 und 4), und wasmi dient nur eigenständigen WASI-Werkzeugen. Am 24.11.2026 in kopflosem Chrome mit Aufrufen von 200.000 Operationen nach der Umschreibung gemessen: 0,025 ms Rechnung, 0,045 ms Aufrufe und 0,22 ms Host-Aufrufe (`get`) pro Aufruf, gegen 0,9, 2,4 und 0,4 ms bei wasmi 2, das die 2-ms-Marke bei Aufrufen verfehlte. Die Instanz ist ein Hauptthread-Objekt, ein Browsermatch mit Modulen verlegt seine Frames also nicht in den Simulations-Worker. Ein Desktop-Client und eine Browserseite spielten Relay-Matches mit zwei Playtest-Mods 5.091 Frames ohne Desync. Noch zu messen: Firefox, Safari und das langsamste unterstützte Gerät.
2. **TypeScript-Compiler (zu messen).** Das SDK pinnt AssemblyScript 0.28.20 (Abschnitt 5a). Experiment: Äquivalente von `tutorial-bounty` und `decide-damage` kompilieren, letzteres allokiert jeden Frame, die Ladeprüfungen bestehen und 9.000 Frames mit Speichern und Laden in der Mitte laufen. Gleiche volle Hashes, begrenzter Speicher und kein Budgetüberlauf entscheiden es. Die Beispielmodule bestanden Bau-, Lade- und Host-Aufrufprüfungen. Im Speichern/Laden-Experiment stimmten die Modul-Digests an jedem 500-Frame-Prüfpunkt, aber die abschließenden Spielstände des ganzen Matches unterschieden sich. Ein mit Rust gebautes Kontrollmodul zeigte dieselbe Abweichung. Die Abnahme des ganzen Matches bleibt offen. Läuft nur die Garbage Collection über, auf die `minimal`-Laufzeit wechseln. Scheitert das, WARPO messen, und scheitert auch das, in Version 1 nur das Rust-SDK ausliefern.
3. **Messung (zu messen).** Die Regeln sind entschieden (Abschnitte 3, 4 und 15): gemeinsame Instrumentierung, NaN-Kanonisierung pro Operation und wortbasierte Seiten-Digests. Experiment: Basisblock-Messung, Stack-Messung und NaN-Kanonisierung getrennt auf nativen und Browser-Builds messen und einen Kandidaten-Digest (etwa XXH32) auf wasm32 über 53 Seiten und für einen vollen Hash. Ergebnisse justieren nur Budgets und Limits. 0.1.0 nutzt XXH32 pro 64-KiB-Seite für die Digests (Abschnitt 15.1).
4. **INI-Format (entschieden).** Mods nutzen benannte Abschnitte und `Wasm.Tags` (der Name der Engine für den Schlüssel, den Entwürfe `Vera.Tags` nannten). Karten nutzen die Standard-Triggerkodierung und Aktion 1036 (Abschnitt 6a; in 0.1.0 nicht umgesetzt).
5. **Ereignis- und Aktionsnummern (entschieden, in 0.1.0 geändert).** Jede Tabelle numeriert neue VERA-Arten ab 1000 aufwärts (Abschnitt 7 und Anhang), wie die Engine es tut. Das 100000 + n der Entwürfe ist 1000 + n. Eigenschafts-IDs sind Positionen in der Eigenschaftstabelle (Anhang 7).
6. **FinalAlert2 (zu messen).** Die Quellen von FA2 v2.0, FA2sp, FA2sp-HDM und World-Altering Editor behalten alle unbekannte nichtleere Abschnitte. Experiment: Karten mit eingebetteten kleinen, 512-KiB- und 3-MiB-Modulen je zweimal mit Standard-FA2 1.02 speichern und extrahierte Module und Speicherzeiten vergleichen. Identischer Inhalt entscheidet es. Bei Abschneiden Zeilen kürzen oder das Kartenlimit senken. Werden Abschnitte gelöscht, Einbetten nach dem Bearbeiten verlangen.
7. **Limits (zu messen).** Abschnitt 15.4 nennt Vorschauwerte. Auf der experimentellen Umsetzung 0.0.15 wurden nativ auf einem Apple M4 mit 20.000 Einheiten für die Suche über alle Objekte, bis 200.000 Operationen aufgebraucht waren, 2,34 ms mit einer Klausel und 10,05 ms mit acht gemessen. Kürzere Messungen auf 200.000 Operationen skaliert ergeben etwa 12 µs für reine Rechnung (bei 168.071 Operationen gemessen) und 160 µs für Eigenschaftslesen (bei 139.815 gemessen). Solange Host-Kosten nicht nach Arbeit kalibriert sind, bedeuten 200.000 Operationen nicht 2 ms. Bytesweise Seiten-Digests von 32 MiB brauchen etwa 2,25 ms pro Frame und 16 typgebundene Objektabfragen etwa 4,7 ms pro Frame, unberechnet (15.1 Punkte 7 und 10). Experiment: die langsamste unterstützte Maschine benennen, jede Klasse von Host-Aufruf kalibrieren, bis die Stückpreise innerhalb von 2× übereinstimmen und das Ausgeben von B einen p95 von höchstens 2 ms hat, dann den schlechtesten Frame, Schübe von Datensätzen, die schlechteste Kompilierzeit und alle Beispielmodule bei 20.000 Einheiten und 30 Häusern prüfen.
8. **Frame-Phasen (entschieden).** Die Modulphase liegt am Ende des Triggers-Schritts (Abschnitt 5). Eine Modulflugbahn ersetzt den Schritt „Kandidatenposition berechnen“ (Abschnitt 9).
9. **Spielstandsgröße (entschieden).** Nichtleere Seiten aneinanderreihen, mit DEFLATE-Stufe 1 komprimieren und den Regeltext nicht erneut speichern (Abschnitt 15.1; 0.1.0 speichert den Regeltext noch). Ein typisches Modul liegt deutlich unter 1 MiB. Der schlechteste Fall ist nur durch das Speicherlimit begrenzt, 1 MiB ist also nicht zugesagt.
10. **Erste entscheidbare Ereignisse (entschieden).** `TakeDamage`, `ProductionQueued` und `Defeat` (Abschnitt 6f).
11. **Allowlist (entschieden).** In Version 1 leer: keine Regeländerungen im Match pro Typ (Abschnitt 8).
12. **Bestand von Version 1 (entschieden).** Siehe Anhang Abschnitt 9 und die Stufenspalten, mit der Einfrier-Schwelle in Verfahrensschritt 5.
13. **Modifikator-Stapelung (entschieden).** Siehe Abschnitt 6c. Phobos-AttachEffect behält seine Instanzen und Timer und wird nicht auf Modifikatoren abgebildet.
14. **UI-Layout und Knotenarten (entschieden).** Mods nutzen `veraui.ini`, Karten `[VeraUI]`-Abschnitte (Abschnitt 10 und Anhang 7.10).
15. **Kartentext (entschieden).** CSF in mit der Karte verteilten Dateien nutzen, eine Sprache pro Karte, ohne neues Format (Abschnitt 10).
16. **Kampagnen (entschieden).** Jede Mission startet frisch, und nur Globals im Standard-Übertragungsdatensatz bleiben bestehen (Abschnitt 6e).
17. **Kettengrenzen (zu messen).** Über die Limits hinaus verzögern, pro Quelle zählen, mit Werten in Abschnitt 15.4. 0.1.0 nutzt Tiefe 8, 256 verkettete Auslösungen pro Frame von beiden Quellen geteilt und 4.096 ausstehend pro Quelle. Experiment: native Stack-Höchststände bei Tiefe 8 auf jeder Plattform messen (zuerst Windows-Debug), die höchstens die Hälfte des verfügbaren Stacks betragen dürfen. 1.024 verkettete Auslösungen dürfen höchstens 2 ms brauchen und ein Frame mit 5.120 Auslösungen höchstens 15 ms, sonst die Limits senken.
18. **Haussteuerung (entschieden, in 0.0.21 geändert).** Version 1 beansprucht nach Domäne (Abschnitt 6i). Die Antwort von 0.0.20 „nicht in Version 1“ ist zurückgezogen.
19. **Argumenttext in Kartentriggern (entschieden).** In Version 1 nimmt Kartenaktion 1036 keine Argumente: FA2s `[Actions]` ist kommagetrennt und kann keinen Argumenttext halten (Abschnitt 6h).
20. **Modulereignisse in Entscheidungen auslösen (entschieden).** In Version 1 nicht unterstützt: Entscheidungs-Handler können keine Aktionen ausführen. Bricht etwa ein Schild in einer `TakeDamage`-Entscheidung, kann das Ereignis erst in der nächsten Modulphase ausgelöst werden (Abschnitt 6h).
21. **Vom Spieler gesetztes Budget (entschieden).** `[VERA] WasmBudget=` in `VERA.INI`. Online wird der Wert des Hosts eine Raum-Einstellung (Abschnitt 15.4).
22. **Standardbudget der Karte (entschieden).** 100.000, bis 500.000 vom Mod gesetzt (Abschnitt 15.4).
23. **Speicher des Controller-Moduls (entschieden).** 8 MiB mehr pro „Mod-KI“-Sitz (Abschnitte 15.2 und 15.4).
24. **`SimEvent`-Arten (entschieden).** Ein fester Satz von 6, durch Tabelleneinträge erweitert. Von Clientmodulen gewählte Arten brauchen eine neue Funktion und bleiben für später (Abschnitt 10).
25. **Grenze der Domäne `Abilities` (entschieden).** Siehe die Tabelle in Abschnitt 6i: Fähigkeitsmissionen, die die Haus-KI gibt, gehören zu ihr, und das automatische Verhalten von Einheiten nach ihren eigenen Regeln gehört zu keiner Domäne.

## Revisionshistorie <a id="revision-history"></a>

- **0.3.0** (30.11.2026): Haus-Produktionssteuerung. Ein Haus nimmt Modifikatoren: `BuildTimeMultiplier` (231) skaliert seine Bauzeiten. Neue Haus-Eigenschaften `IgnorePrerequisites` (232), die Techlevel-, Länder- und Voraussetzungsschranken für dieses Haus hebt, und `InstantProduction` (233), eine Maske von Fabrikarten, deren Bauten sofort fertig werden. `ProductionAllowed` antwortet 2, um einen Typ über diese Schranken zu gewähren. Neue Sichtwinkel-Eigenschaft `ProductionQueued` (234) auf TechnoTypen. `rules_set` schreibt `[General] BuildSpeed=` und `BuildTimeMultiplier=` während eines Matches. Ein Clientmodul darf pro Eingabeereignis einen Befehl ohne `AutomationAllowed` senden. Neue lokale Aktion `BeginPlacement` (9) und Client-Ereignis `PlacementEnded` (8). Instant Build und Tech All des Entwickler-Trainers nutzen dieselben Abschluss- und CanBuild-Pfade; dieser gemeinsame Code ist in jedem Build, der Trainer selbst bleibt ein `debug-tools`-Werkzeug. Beispiel `wasm-sdk/examples/rust/house-control`.
- **0.2.0** (27.11.2026): Schlachtfeld-Visuals. Die modifizierbaren Eigenschaften `TintColor` (Ersetzung von `0xRRGGBB`) und `TintIntensity` (Additionen) werden Vorschau und färben Objekte für jeden Betrachter neben den Phobos-Tönungen. `AttachAnim` nimmt seine Framezahl (negativ: bis zur neuen Aktion `DetachAnim`, 1046). Ein `DoorOpen`-Schreibvorgang hält die gezeichnete Tür einer Kriegsfabrik oder eines Tors offen oder geschlossen; die Tür selbst läuft weiter. Neue Objekt-Eigenschaft `ImageOverride` (230, Vorschau) zeichnet ein Objekt als einen anderen TechnoTyp seiner Kategorie, Gebäude ausgenommen. Client-Knotenarten `Decoration` (8) und `MapMarker` (9) werden Vorschau; ein Marker nimmt `Items` (die Zellen seiner Linie), `Width` (einen Bodenkreis) und `Hold` (Schlachtfeld, Radar oder beides); `Palette` und `Anim` bleiben `later`. Neuer Client-Import `client_status` (21) und die `[VeraStatus]`-Abschnitte von `veraui.ini` und Karten registrieren Statusvorlagen über dem Schlachtfeld ([Statusvorlagen](../../en/wasm-modules/status-templates.md)), deren `HideNative=` den Gesundheitsbalken, die Pips, Markierungen und Gruppennummern des Originals für Mods und `MapUI=full`-Karten verbergen darf.
- **0.1.0** (26.11.2026): Den Text an die Engine angeglichen, nachdem Phase 1, die Steuerpunkte und Phase 2 zusammengeführt sind: Wo sie abwichen, folgt der Text nun dem Code, und noch nicht gebaute Designentscheidungen bleiben erhalten und sind mit „in 0.1.0 nicht umgesetzt“ markiert. Neue Ereignis- und Aktionsarten werden ab 1000 numeriert (das 100000 + n der Entwürfe ist 1000 + n, Kartenaktion `Module` ist 1036). Der Typbindungsschlüssel ist `Wasm.Tags`. Der Anhang listet Eigenschafts-IDs, Client-Ereignis-, -Aktions- und Knotenartnummern und die echten Referenzkodierungen von Häusern und Superwaffen, und Abschnitt 15.4 nennt die Limits, die die Engine durchsetzt (darunter 256 Trigger pro Modul, 1.024 Datensätze pro Frame, 256 verkettete Auslösungen pro Frame, 8.192 gewichtete Stack-Slots, 8 MiB pro Modul). Als nicht umgesetzt markiert: `[VeraVars]`, Kartenaktion 1036, die Bulk-Memory-Beschränkung, `TargetArmor`, mehrere Formlimits beim Laden, die Modifikator-Schichtengrenze, das Zurückweisen einer Modulkarte ohne `VeraMinVersion`, die `asset`-Befehle für `ui.wasm` und die `Api=`-Prüfung der Lobby und die Optionen aus 6i. Offene Fragen 1 (die eigene WebAssembly-Engine des Browsers) und 5 (Numerierung) sind geklärt. Das Rust-Beispiel nutzt das echte SDK, und das TypeScript-SDK ist als in Arbeit vermerkt.
- **0.0.22** (25.11.2026): Einheiten-Steuerpunkt-Ereignisse hinzugefügt (Anhang 4.3, 4.5): die reinen Entscheidungsereignisse `FireAllowed`, `Retaliate`, `DestinationSet`, `CrushAllowed`, `HarvestCell` und `DeployAllowed` (Vorschau) und die zugestellten `Deployed`, `Promoted`, `ExperienceGained`, `Cloaked` und `Decloaked` (v1) und `MissionChanged` (später), ab 100044 numeriert. `TargetChanged`, `Detonated`, `Crushed`, `SpiedBy` und `ThievedBy` werden v1. `Birth` deckt Entfalten, Überlebende und Besatzung ab, die Garnisons-Passagierereignisse decken das Verlassen ab, und `FatalDamage` deckt Tode ohne Schadensübernahme ab. `SpeedMultiplier` skaliert auch Flug-, Jumpjet- und Raketenbewegung.
- **0.0.25** (25.11.2026): Aussehen von Clientknoten (Anhang 7.10): Die Bildschaltfläche eines Modulknotens oder Kartenteils zeichnet ihr `Label` über das Bild, und das Bild dunkelt deaktiviert ab, hellt unter dem Zeiger auf und dunkelt beim Halten ab; neue Texteigenschaft `Backdrop` (Eigenschaft 229): 0 zeichnet einen Text über dem Schlachtfeld ohne seine schwarze Unterlage.
- **0.0.24** (25.11.2026): Clientmodulregeln aus der Phase-2-Umsetzung vervollständigt (Abschnitt 10): Ein Modul darf `Name` einmal auf einem selbst erzeugten Knoten schreiben (eindeutig innerhalb seiner Quelle; Kartenmodul und `[VeraUI]`-Teile der Karte bilden eine Gruppe), sodass `client_node_find` Modulknoten findet. `client_init` und `client_on_start` haben je ein einmaliges Budget. Von Beobachtern gesendete Nachrichten werden verworfen. Eine lokal nicht ladende `ui.wasm` deaktiviert nur dieses Modul und stoppt das Match nicht. Ein Match mit nur `ui.wasm` reicht `SimEvent` weiterhin weiter. Nach dem Laden eines Spielstands starten Clientmodule erneut (sie werden nie gespeichert) und behalten ihren lokalen Speicher. `Art`-Namen laden bei erster Nutzung.
- **0.0.23** (25.11.2026): Schusspläne und Projektilflugbahnen auf das festgelegt, was die Engine kann (Abschnitt 9): Die Entscheidungsformen von `Fire` und `FatalDamage`, `Launch` und `ProjectileFrame` werden Vorschau. Der Text sagt nun, dass ein Modulpfad die Zielsuch- und Vertical-Arme samt ihren Detonationstests ersetzt, dass der gewöhnliche Schwanz für jeden Modulpfad läuft, wie Festkomma konvertiert und die 2.048-Grenze pro Achse, wie Pfade berechnet werden, für welche Schüsse ein Plan nicht gefragt wird und welche Effekte weiterhin auf das native Ziel wirken. Das Ergebnis von `FatalDamage` wird ein Todesplan (Anhang 4.3), das Wrack, das die Engine nicht hat, entfällt. Die Vorschau-Einheitenentscheidungen `IdleMission`, `HarvestCell` und `MissionStep` hinzugefügt (das Ergebnis der Missionskörper Guard, Area Guard, Hunt und Attack, ein `MissionStepResult` im Ergebnisbereich). Hausdomänen-Beanspruchungen decken nun die Computer-Missionsarme ab, die kein Gate hatten (Abschnitt 6i). Projektil-Eigenschaften (Anhang 7.4) werden Vorschau. Die Erwähnungen von Phobos-`Trajectory=` und der Frame-Zündschnur im Präsens sind entfernt. Bewegungskontrolle hinzugefügt (Anhang 4.5, 5.3, Vorschau): die reinen Entscheidungsereignisse `MoveFrame` (der Schritt eines Bodenbewegers pro Frame, Ergebnis `MoveStep`) und `PathFound` (eine übernommene Route, Ergebnis `PathCell`s), `Push` als erzwungene Bodenbewegung (Vorschau, `value2` Frames) und die neue Aktion `SetFacing` (100045). Die modifizierbare Eigenschaft `ROTMultiplier` hinzugefügt (Anhang 7.2, Vorschau), die Körperdrehrate, und das reine Entscheidungsereignis `ApproachPoint` (Anhang 4.5, Vorschau, 100065): die Zelle, zu der ein Objekt bei Annäherung an sein Ziel fährt.
- **0.0.21** (24.11.2026): Module registrieren INI-Schlüssel, Registrierungen und Modulereignisse mit `ini_register` bei der Initialisierung, und beim Szenariostart übergibt die Engine die registrierten Namen, die in den Regeln erscheinen, an ihre Handler. `ModuleEvent`, `RaiseEvent` und Modulaktionen mit Argumenten hinzugefügt (Abschnitt 6h). Module können ein Computerhaus nach Domäne beanspruchen, und Clientmodule können für den lokalen Spieler spielen. `OrderRefused`, `SimEvent` und die Leseeigenschaften zum Steuern eines Hauses hinzugefügt, was die Aussage von 0.0.20 „keine Hausübernahme in Version 1“ umkehrt (Abschnitt 6i, offene Frage 18). Das Standardbudget des Mods wird 500.000, Sitzbudgets und ein vom Spieler gesetztes Budget kommen hinzu. `EventRecord` wächst auf 120 Bytes.

- **0.0.20** (23.11.2026): An der Stelle, wo Gameplay-Wirkungen gelistet sind, klargestellt, dass Missionen (`Mission`-Schreibvorgänge, `SetMission`) Einheiten jedes Hauses erreichen, auch die eines Spielers; nur `order` ist auf Computerhäuser beschränkt. Der Text las sich, als könnten Module Einheiten eines Spielers nicht befehligen.
- **0.0.19** (23.11.2026): Der erste Ereignisstapel eines Frames startet immer. `ProductionAllowed` zieht aus B, ein Modul, das jede Frame Produktion verweigert, könnte sonst gar keine Ereignisse mehr erhalten, bis sein Rückstand es stoppt. Die Schlechtester-Frame-Grenze gewinnt das Limit eines Entscheidungsaufrufs hinzu.
- **0.0.18** (22.11.2026): Eine Suchseite auch nach dem Budget des Aufrufers bemessen. Mit zwei Klauseln kostete eine Seite von 16.384 Einträgen mehr als das Budget eines ganzen Rückrufs, die in 0.0.17 beschriebene Paginierung konnte also nie starten. Schlüssel ohne Eintrag werden berechnet und gedeckelt.
- **0.0.17** (22.11.2026): Offene Frage 7 korrigiert: Die Suchzahl von 4,6 ms in 0.0.16 war aus 42.442 Operationen extrapoliert und als Messung dargestellt. Direkte Messung ergibt 2,34 ms mit einer Klausel und 10,05 ms mit acht, und die Zahlen für Rechnung und Eigenschaftslesen sind nun als Extrapolationen gekennzeichnet. Die Suchpaginierung mit dem Scanlimit pro Aufruf konsistent gemacht: `next` ist nichtnull, wann immer ein Scan unerledigt ist, `.first()` folgt ihm, und ein Scan überholt nie das Budget des Aufrufers.
- **0.0.16** (22.11.2026): Die 18 offenen Fragen beantwortet (12 entschieden, 6 zu messen mit vorläufigen Antworten). Aus externem Review: eine Anfrage pro Entscheidungsaufruf und vollständige Teilstromschlüssel; Bulk Memory auf `memory.copy` und `memory.fill` mit exportiertem Speicher reduziert; rotierender Hash von einem bedarfsweisen vollen Hash getrennt; `TakeDamage` als endgültiger Schaden formuliert, mit Vorschau `DamageIncoming` und `TargetArmor`. Aus Leistungsmessungen: Ein aufgebrauchtes Budget verzögert oder überspringt, statt ein gesundes Modul zu deaktivieren, Host-Kosten werden vorab proportional zur Arbeit berechnet, und Engine-Arbeit für Module ist begrenzt. Nummern beginnen nun bei 100000, `Wasm.Tags` wird `Vera.Tags`, mit einer Karte verteilte Dateien haben nur Kartenrechte, und Zufallsstrom-Seeds trennen ihre Domänen.
- **0.0.15** (21.11.2026): Host-Importe geben einen Status zurück und schreiben Werte über Out-Zeiger, weil stabiles Rust und AssemblyScript keine Multi-Value-Funktionen importieren können; `frame` gibt seinen Wert direkt zurück.
- **0.0.14** (19.11.2026): `order` hinzugefügt (Abschnitt 6g), das Simulationsmodulen erlaubt, Computerhäuser über die gemeinsame Befehlstabelle zu befehligen, sowie die Befehle `Scatter`, `TogglePrimaryFactory` und `Enter`. Offene Frage 18 zur Haussteuerung hinzugefügt.
- **0.0.13** (18.11.2026): Trigger, Rückgabewerte von Abfragen, Standard-Ereignisfelder und Clientsichtbarkeit angeglichen. Bindungsbeispiele und Reihenfolge der Ladevalidierung korrigiert.
- **0.0.12** (18.11.2026): Anhangsspalten gestrafft und gemeinsame Regeln und Ausnahmen zusammengeführt.
- **0.0.11** (18.11.2026): Wiederholte Beispiele und Schnittstellenbeschreibungen zusammengeführt. Signaturen, Layouts, Nummern und Versionsstufen im Anhang zentralisiert.
- **0.0.10** (18.11.2026): Explizite Paginierung und Haussuche nach Land hinzugefügt. Werte und Status im selben Host-Aufruf zurückgegeben, Variablenzugriffe aus Deklarationen erzeugt, Client-Zellsprünge als Kameraaktion vereinheitlicht und Modifikatormethoden nach Operation benannt.
- **0.0.9** (18.11.2026): Äquivalente Eigenschaftsschreibvorgänge und einheitliches Eigenschafts-Polling zusammengeführt. Das SDK legt benannte Felder je Ereignis offen und unterscheidet im Trigger-Builder unmittelbare Aktionen, eingereihte Rückrufe und synchrone Entscheidungen.
- **0.0.8** (18.11.2026): Die Sprachanforderungen zum Schreiben von Modmodulen vervollständigt und neun Host-Sprachbindungen zum Einbetten von Wasmtime in Werkzeugen gelistet.
- **0.0.7** (17.11.2026): Die API auf fünf Konzepte reduziert (Objekte und Eigenschaften, Variablen, Ereignisse, Aktionen, UI-Knoten) und Funktionen eingefroren (23 Simulationsimporte, 7 Exporte; 21 Clientimporte, 4 Exporte). Ereignisse, Aktionen und Eigenschaften wurden reine Anhänge-Tabellen. Beschränkungen wurden Filterklauseln, Markierungen gescopte Variablen mit Sichtbarkeit, dauerhafte Effekte Eigenschaftsmodifikatoren, Abfragen `get`, `get_many` und `find`, und Überschreibungspunkte synchrone entscheidbare Ereignisse über `on_decide`. KI-Funktionen wurden Aktionen und Eigenschaften. Trigger wurden der einzige Abonnementmechanismus und erhielten Objektbindungen. Clients nutzen Knoten, Client-Ereignisse und `client_*`-Funktionen. Clientnachrichten erreichen nur das Simulationsmodul derselben Quelle. SDK-Wrapper werden aus Tabellen erzeugt. Echtzeitzustellung, separate Beschränkungen und eine Schnittstelle mit einer Funktion pro Operation entfielen.
- **0.0.6** (16.11.2026): Leistungsregeln hinzugefügt (Abschnitt 15), Modulaktionen pro Modul und Frame gebündelt, Standard- und atomare Aktionen beim Feuern des Triggers, Erzeugungsseriennummern als Handles und Sortierschlüssel, sichere Punkte, Stapelabschnitte, Wiedereintrittsfreiheit und Kettengrenzen. Atomare Aktionsziele und -fehler, Fehlerstatus, Benachrichtigungs-IDs, auf die spielersichtbare UI beschränkte Clientabfragen und eine in WIT beschriebene Kernmodul-ABI definiert. Text neu gegliedert, Umsetzungsnotizen und Vorschlagsgeschichte aus dem RFC verschoben, den Anhang zur reinen Referenz gemacht und die englische Ausgabe bis zur Finalisierung entfernt.
- **0.0.5** (16.11.2026): Anhangsvorschläge zu Überschreibungsketten, numerischen und Haus-Markierungen, Abfragereihenfolge, Schaden versus Gesundheit, Sonden, zusätzlichen Kandidatenereignissen, Fehlermodell, benannten Benachrichtigungen und Festkommaformat geklärt. Beliebige Abfragen aus Haus-Perspektive und direkte Kommunikation zwischen Clients abgelehnt.
- **0.0.4** (16.11.2026): API-Katalog-Anhang hinzugefügt.
- **0.0.3** (16.11.2026): Reihenfolge, nach Deaktivierung eines Moduls erhaltener Zustand, eigener Modul-RNG, Spielstände, Replays und Wiederverbindung, Clientbefehle und -speicher, Abfragen, KI-Teams, Erzeugen von Projektilen und `Override.Fire` hinzugefügt.
- **0.0.2** (16.11.2026): Beschränkungen und abgefragte Ereignisse, atomare Aktionen, dauerhafte Effekte und Markierungen, Prinzipien der API-Granularität und einen UI-Baum mit INI-Layouts hinzugefügt.
- **0.0.1** (16.11.2026): Erster Entwurf.
