---
layout: default
title: "RFC 0001 Anhang: Funktionen und Tabellen"
lang: de
---

# RFC 0001 Anhang: Funktionen und Tabellen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Referenzanhang zu [RFC 0001](0001-wasm-extension-modules.md), Version 0.0.20, überarbeitet im selben Commit wie der Haupttext, der Vorrang hat. Regeln werden nur im Haupttext angegeben. Der Inhalt der Version 1 befindet sich in [section 9](#9-version-1-inventory) und den Ebenenspalten.

## Inhalt

- [Conventions](#conventions)
- [1. Simulation ABI](#1-simulation-abi)
- [2. Client ABI](#2-client-abi)
- [3. SDK mappings](#3-sdk-mappings)
- [4. Event kinds](#4-event-kinds)
- [5. Action kinds](#5-action-kinds)
- [6. AI teams](#6-ai-teams)
- [7. Properties](#7-properties)
- [8. Name kinds, search scopes and other enums](#8-name-kinds-search-scopes-and-other-enums)
- [9. Version 1 inventory](#9-version-1-inventory)

## Konventionen <a id="conventions"></a>

<a id="references"></a>
### Referenzen

Ein `i64` unter 2^53. Null bedeutet „keine“. Die Bits 48 bis 52 kodieren die Art. Die niedrigen 48 Bit kodieren die Nutzlast. Das SDK packt und entpackt Referenzen.

| Freundlich | Name | Nutzlast | Läuft ab |
| --- | --- | --- | --- |
| 0 | Simulationsobjekt-Handle | Schöpfungsserie (1 bis 2^48 − 1). Einheiten, Gebäude, Projektile, Häuser, Teams, Auslöser, Tags, Modifikatoren und Superwaffen teilen sich einen Zähler. | Wenn das Objekt entfernt wird. Häuser verfallen nie. |
| 1 | Typreferenz | `name kind << 32 \| ID` (8.1). ID `0xFFFFFFFF` ist der Platzhalter für diese Namensart, gültig nur im `Types`-Bereich von `find`. | Niemals |
| 2 | Zellreferenz | `x << 16 \| y`, in Zellen | Niemals |
| 3 | Wegpunktreferenz | Wegpunktnummer. Funktionen, die Zellen akzeptieren, lösen sie in ihre Zelle auf oder geben `NotFound` zurück. | Niemals |
| 4 | Referenz zu globalen Regeln | 0 für das Szenario und die globalen Regeln (7.8) | Niemals |
| 5 | Client-Knoten-Handle | Lokaler Knoten seriell, getrennt vom Erstellungszähler | Wenn der Knoten entfernt wird oder die Match-Benutzeroberfläche geschlossen wird |
| 6 | Globale Clientsreferenz | 1 Kamera, 2 lokale Einstellungen, 3 Cursor (7.10) | Niemals |

TypeScript verwendet `i64`-Aliase und Rust verwendet neue Typen. `NO_HANDLE = 0`.

<a id="ids"></a>
### IDs

`lookup(kind, name)` gibt eine stabile `i32` ID zurück, oder `(−1, NotFound)` für keine Übereinstimmung. Das Übergeben von −1 (`NO_ID`) gibt `NotFound` zurück. Andere außerhalb des gültigen Bereichs liegende IDs sind ungültige Argumente. Siehe [8.1](#81-name-kinds-lookup) für Namensarten.

**Variablen-IDs** ([RFC 6e](0001-wasm-extension-modules.md#6e-variables))

| ID | Variable |
| --- | --- |
| 0..99 | Roter Alarm 2 lokale Variablen 0..99 |
| 100..149 | Roter Alarm 2 globale Variablen 0..49 |
| Ab 1000 | Variablen in `vera.vars`, in der Ladereihenfolge (zuerst Mod, dann Map), dann Deklarationsreihenfolge |

Namen sind innerhalb der Ereignis-, Aktions-, Clientaktions- und Eigenschaftstabellen eindeutig. Eigenschaften mit einem Namen haben eine gemeinsame ID und Werttyp und Einheiten folgen der Referenzart. Eigenschaften, Ereignisse und Aktionen behalten Bestandsnummern. Neue Ereignisse und Aktionen verwenden die in ihren Tabellen angegebenen Zahlen (100000..199999), nur angehängt. Die Zeilenreihenfolge ist keine Identität.

### Werte <a id="values"></a>

Eigenschaftswerte, Variablen und Ganzzahldatensatznutzlasten verwenden `i64`. Interpretieren Sie sie nach Werttyp.

| Werttyp | Bedeutung |
| --- | --- |
| `int` | Ganze Zahl. Die Simulations-API verwendet kein Gleitkomma. |
| `bool` | 0 oder 1. Das Schreiben eines Werts ungleich Null setzt 1. |
| `fixed` | Roh `I16F16` (`SimFixed`). `65536` steht für `1.0`. Wird für Multiplikatoren verwendet. |
| `lepton` | Koordinaten oder Entfernung. 1 Zelle = 256 Leptonen. |
| `frames` | Logikrahmen, 15 pro Spielsekunde |
| `enum` | Mitglied einer Enumeration in 8.3 |
| `mask` | Bitmaske. Die einzelnen Bits finden Sie in der Eigenschaft. |
| `ref` | Referenz |
| `id` | ID innerhalb einer Namensart |
| `string` | String-ID. Lesen mit `name_of(String, id, ...)` (das SDK gibt direkt einen String zurück). Schreiben Sie mit `client_set_bytes`. |
| `bytes` | Bytes im für die Eigenschaft angegebenen Layout. Schreiben Sie mit `client_set_bytes`. |

### Strings und Puffer

- Übergeben Sie Zeichenfolgen und Bytepuffer als Zeiger in den Modulspeicher und eine Länge. Zeichenfolgen verwenden UTF-8. Jede Schnittstelle gibt ihr Byte-Layout an. Namen verwenden einen ASCII-Vergleich ohne Berücksichtigung der Groß- und Kleinschreibung ([RFC 4](0001-wasm-extension-modules.md#4-determinism)).
- Zählrückgabefunktionen schreiben in einen Modulpuffer (`out`, `cap`) und schreiben die durch ihren nachgestellten Zeiger geschriebene Zahl.
- `len` zählt immer Bytes. Bei Zeichenfolgen und Bytes zählt `cap` Bytes. Für Referenzpuffer (`out` in `find` und `client_find`) werden `i64` Einträge gezählt. Die geschriebene Zählung verwendet dieselbe Einheit. Die Ausgabe von `get_many` und `client_get_many` muss mindestens `n × m` Einträge vom Typ `i64` enthalten.
- `name_of`, `rules_get` und `client_storage_read` schreiben die volle Länge an `len_out` und schreiben nichts an `out`, wenn sie `cap` überschreitet.
- Ein ausgelagerter Anruf gibt seinen Status zurück und schreibt `count` und `next` in ein `FindResult` (feste Layouts). Beginnen Sie mit `after=0`. Verwenden Sie die Abfrage auf nachfolgenden Seiten erneut und berücksichtigen Sie dabei nur Einträge mit dem Sortierschlüssel ≥ `after`. [8.2](#82-search-scopes-find) gibt die Erstellungsserie, den Haus- oder Zellenindex, die Typ-ID oder die Einfügungsserie des stabilen Modifikators an. Wenn das Scan-Limit pro Aufruf (Haupttext 15.4) die Seite beendet, ist `next` der erste Schlüssel, der nicht untersucht wird, und `count` liegt möglicherweise unter der Kapazität oder bei 0. Auf einer vollständigen Seite können `next=last key+1` und die folgende Seite leer sein. Ansonsten `next=0`. Nur `next=0` markiert die letzte Seite. Eine gültige Abfrage ohne Kapazität schreibt `count=0`, `next=0` und gibt `Ok` zurück, ohne zu scannen.

### Status

```rust
enum Status {
    Ok = 0,
    Gone = 1,         // Reference is 0 or the object no longer exists
    NotFound = 2,     // No matching name or ID, or missing waypoint
    Refused = 3,      // Owner refused: occupied cell, property currently unwritable, or quota full
    Unsupported = 4,  // Disabled in this match, unknown entry, or unavailable here (initializer or decision handler)
}
```

- Host-Importe geben höchstens einen Wert zurück, da stabiles Rust und AssemblyScript keine Funktionen mit mehreren Ergebnissen importieren können (Rust setzt ein zurückgegebenes Paar auf einen versteckten Ergebniszeiger herab). Ein Import, der einen Wert liest oder ein Handle erstellt, gibt `status: i32` zurück und schreibt den Wert über einen nachgestellten Zeiger in den Modulspeicher, in Little Endian: ein `i32` oder `i64` wie in der Signatur angegeben, oder ein `FindResult` für ausgelagerte Aufrufe. Pure schreibt den Rückgabestatus. `frame` und `client_frame` können nicht fehlschlagen und geben die Rahmennummer direkt zurück. Erfolg ist `Ok`. Jede Schnittstelle definiert ihren leeren Wert bei einem Fehler, und der Host schreibt diesen leeren Wert über den Out-Zeiger bei jedem Nicht-`Ok`-Status. Ein Out-Zeiger, dessen Ziel außerhalb des Modulspeichers liegt, ist ein ungültiges Argument. In diesem Anhang benennt `(value, Status)` den über den Out-Zeiger geschriebenen Wert und den zurückgegebenen Status.
- Innerhalb von Modulen ([RFC 3](0001-wasm-extension-modules.md#3-loading-and-validation)) bleiben mehrere Rückgabewerte zulässig. Nur Host-Importe vermeiden sie.
- Das SDK kann den Wert allein oder sowohl Wert als auch Status zurückgeben. Aktionen ohne Handle geben den Status direkt zurück. Hot Paths verwenden Skalare oder vom Aufrufer bereitgestellte Puffer.
- Außerhalb des Bereichs liegende IDs oder Indizes, negative Zählungen oder Kapazitäten, ungültige Enumerationen (Probes geben 0 für unbekannte Einträge zurück), falscher Variablenbereich, ungültige Aktionsparameter oder Filterklauseln und Schreibvorgänge während `on_decide` deaktivieren das Modul.

### Zufallszahlen

Die RNG-Spalte verwendet diese Begriffe ([RFC 4](0001-wasm-extension-modules.md#4-determinism)).

| Wert | Bedeutung |
| --- | --- |
| `module` | Modul RNG-Stream (`random`, ein abgeleiteter Substream in Entscheidungshandlern) |
| `native` | Nativer Code bezieht sich auf die übliche Weise aus dem nativen Stream |
| `none` | Kein Unentschieden |

### Anmerkungen zum Eintrag

**Stufen:** `v1` (Einfrierkandidat für Version 1, vorbehaltlich [Process](0001-wasm-extension-modules.md#process) Schritt 5), `preview` (in der Vorschau ohne Kompatibilitätsgarantie verfügbar) und `later` (nicht in Version 1). Für einen Eintrag außerhalb von Version 1 meldet `has_kind` 0 und die Verwendung gibt `Unsupported` zurück. Tabellennamen sind API-Namen. Zahlen sind die Identität.

<a id="fixed-layouts"></a>
### Feste Layouts

Little Endian, mit natürlicher Feldausrichtung. Zahlen in Kommentaren sind Byte-Offsets.

**Ereignisdatensatz**. In einem `on_events` Stapel einlesen.

```rust
struct EventRecord {      // 112 bytes
    key: i32,             // 0   Dispatch key for the module action or decision handler
    kind: i32,            // 4   Event kind (section 4)
    trigger: i64,         // 8   Trigger that fired, always set
    holder: i64,          // 16  Tag holder: object whose tag holds the trigger, bound object, or CellTag cell reference. Otherwise 0
    subject: i64,         // 24  Object to which the trigger is attached. May be 0 or already gone
    other: i64,           // 32  Attacker, target, transport, producer, etc. May be 0
    house: i64,           // 40  House involved (retained house for events 1, 24, 25, 26, 59). Defaults to the trigger's house for this firing
    projectile: i64,      // 48  May be 0
    modifier: i64,        // 56  May be 0
    cell: i64,            // 64  Cell reference where listed under "cell", otherwise 0
    value: i64,           // 72  Damage, weapon index, stack count, frame, etc.
    value2: i64,          // 80  Second integer where listed
    id: i32,              // 88  Type ID where listed (weapon, warhead, superweapon type), otherwise -1
    frame: i32,           // 92  Frame when event occurred
    x: i32,               // 96  Position of event in leptons where listed
    y: i32,               // 100
    z: i32,               // 104
    reserved: i32,        // 108 0
}
```

Jeder Datensatz setzt `key`, `kind`, `trigger`, `holder` und `frame`. In Abschnitt 4 weggelassene Referenzfelder sind 0 (außer `house`, wie oben). Nicht aufgeführte ganzzahlige Nutzlastfelder sind −1. `reserved` ist immer 0.

**Entscheidungsdatensatz**. Lesen und schreiben Sie an Ort und Stelle in `on_decide` ([RFC 6f](0001-wasm-extension-modules.md#6f-decidable-events)).

```rust
struct DecideRecord {     // 152 bytes
    event: EventRecord,   // 0    As above
    native: i64,          // 112  Engine's own result
    previous: i64,        // 120  Previous link's result, or native value for first link
    result: i64,          // 128  Written by handler
    handled: i32,         // 136  Handler sets to 1. Zero preserves previous link's result
    area: i32,            // 140  Result area in module memory, or 0 if unused by this kind
    area_cap: i32,        // 144  Bytes available in result area
    previous_len: i32,    // 148  Size in bytes of previous link's result, already copied into area
}
```

**Filterklausel**. Wird in Ereignisdefinitionen und Abfragen verwendet ([RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions)).

```rust
struct Clause {           // 16 bytes
    subject: u8,          // 0  0 Subject, 1 Other, 2 House (trigger's house), 3 Var. In queries Subject is the candidate. Other and House are invalid
    op: u8,               // 1  Op (8.3)
    scope: u8,            // 2  Var only: VarTarget (8.3). Queries allow only 0 Global and 1 Subject
    reserved: u8,         // 3  0
    prop: i32,            // 4  Property ID, or variable ID for Var
    value: i64,           // 8  Constant to compare against
}
```

**Abfrage**. Eingabe in `find`.

```rust
struct Query {            // 64 bytes followed by clause_count Clause records
    scope: i32,           // 0   Search scope (8.2)
    area: i32,            // 4   0 whole map, 1 cell and radius, 2 rectangle
    cell: i64,            // 8   Area 1 center or area 2 top left (cell reference)
    radius: i32,          // 16  Area 1 radius in leptons, area 2 width in cells
    height: i32,          // 20  Area 2 height in cells
    type: i64,            // 24  Type reference. Types requires a kind wildcard or concrete type (8.2). For other scopes 0 allows any type
    owner: i64,           // 32  House reference, 0 for any
    viewpoint: i64,       // 40  House for viewpoint-dependent properties (section 7), 0 for none
    after: i64,           // 48  Pagination: next returned by previous page, 0 for first page
    clause_count: i32,    // 56  at most 16
    reserved: i32,        // 60  0
}
```

**Triggerdefinition**. Eingabe in `trigger_create`.

```rust
struct TriggerDef {       // 32 bytes, then event_count EventDef records (each followed by its clauses), then action_count ActionDef records
    house: i64,           // 0   0 takes the subject's current house each time the trigger fires, or the map's Neutral house if there is no subject
    repeat: i32,          // 8   TagRepeat (8.3)
    difficulty: i32,      // 12  Bitmask: bit 0 Easy, bit 1 Normal, bit 2 Hard. 0b111 means all, 0 is invalid
    flags: i32,           // 16  Bit 0 starts disabled, bit 1 allowWin (stock action 15), bit 2 transferOnCapture (TriggerType item 8)
    decide_key: i32,      // 20  Decision handler dispatch key, -1 for none. Any other value requires exactly one event with decision support
    event_count: i32,     // 24  At least one. All must hold (AND), as in stock
    action_count: i32,    // 28  Zero or more. At least one action or decision handler is required
}
struct EventDef {         // 32 bytes followed by clause_count Clause records
    kind: i32,            // 0   Event kind
    op: i32,              // 4   Polling events: Op comparing reading to value
    interval: i32,        // 8   Polling events: frames between checks
    id: i32,              // 12  Property, type, variable or TeamType ID argument, -1 for none
    value: i64,           // 16  Numeric argument (house index, waypoint, seconds, threshold, etc.)
    clause_count: i32,    // 24  at most 16
    reserved: i32,        // 28  0
}
struct ActionDef {        // 8 bytes followed by ActionParams
    kind: i32,            // 0   Action kind (section 5)
    target: i32,          // 4   ActionTarget (5.1)
}
```

**Aktionsparameter**. Wird von `action` und Aktionen in Triggern verwendet.

```rust
struct ActionParams {     // 72 bytes
    id: i32,              // 0   Type ID (weapon, warhead, superweapon, animation, unit type, sound, TeamType, etc.)
                          //     Property ID for SetProperty and Modify, variable ID for SetVar, dispatch key for Module
    arg: i32,             // 4   Small enum where listed: Blocked, ModifierOp, Mission, Outcome, etc.
    arg2: i32,            // 8   Modifier group where listed
    reserved: i32,        // 12  0
    value: i64,           // 16  Amount, damage, score, weapon slot, rank, ammo, value to write, etc.
    value2: i64,          // 24  Second value, e.g. frame count
    cell: i64,            // 32  Cell or waypoint reference, 0 for none
    house: i64,           // 40  House target, new house for SetOwner, house of created object, or implicit house for a stock action
                          //     0 means the trigger's house inside a trigger and is invalid in a direct call
    other: i64,           // 48  Second object: source, passenger, team, trigger, tag. Taken from the event inside a trigger (5.1)
    text: i32,            // 56  String argument (CSF entry, music, EVA name, country, log text). Copied by trigger_create
    text_len: i32,        // 60
    extra: i32,           // 64  Variable-length data where listed (module code only)
    extra_len: i32,       // 68
}
```

Weder `value` noch `value2` verfügt über einen Sentinel für fehlende Werte. Arten, die sie nicht verwenden, ignorieren sie. Null ist ein regulärer Wert.

**Client-Ereignisdatensatz**. Vor Ort in einem `client_on_events` Stapel einlesen.

```rust
struct ClientEventRecord { // 32 bytes
    kind: i32,             // 0   Client event kind (4.6)
    source: i32,           // 4   Notify: sender module's source, 0 mod or 1 map. Otherwise 0
    ref: i64,              // 8   Node for Click, Hover, Dismiss. Cell reference for MapClick. Otherwise 0
    id: i32,               // 16  Hotkey ID for Hotkey, notification ID for Notify, otherwise -1
    value: i32,            // 20  Hover: 1 enter, 0 leave. Click: List row number or CameoGrid item index, otherwise −1
                           //     MapClick: 0 left, 1 right
    data: i32,             // 24  Notify: data in the delivery area
    data_len: i32,         // 28
}
```

**Andere Layouts**

```rust
struct PropValue {        // 16 bytes: initial property for client_node_create
    prop: i32,            // 0  Property ID
    reserved: i32,        // 4  0
    value: i64,           // 8
}
struct FindResult {       // 16 bytes: written by find and client_find
    count: i32,           // 0  Entries written to out
    reserved: i32,        // 4  0
    next: i64,            // 8  Continuation position, 0 on the last page
}
struct Order {            // 24 bytes followed by count unit handles (i64): input to order and client_send_order
    kind: i32,            // 0   Command (8.3)
    count: i32,           // 4   Number of units following
    target: i64,          // 8   Object or cell reference, 0 for none
    value: i64,           // 16  Type reference where listed in the command table (8.3), otherwise 0
}
struct ProjectileSpec {   // 48 bytes: variable data for CreateProjectile and one entry in a Fire shot plan
    type: i32,            // 0   Projectile type ID
    weapon: i32,          // 4   Weapon ID supplying damage and warhead, -1 for none
    target: i64,          // 8   Object or cell reference. In a Fire plan, 0 takes this shot's target
                          //     In CreateProjectile, 0 takes the origin object's current Target (Refused if none)
    data: [u8; 16],       // 16  Initial module data (Data0 bytes 0..7, Data1 bytes 8..15), saved and hashed
    flags: i32,           // 32  Bit 0 set: absolute origin. When clear, origin is an offset from the starting point
    origin: [i32; 3],     // 36  x, y, z in leptons. The starting point for Fire is the native firing position
                          //     For CreateProjectile it is the center of the target object or target cell
}
struct PathSpec {         // 32 bytes followed by point_count points: Launch result area
    kind: i32,            // 0   PathKind (8.3)
    point_count: i32,     // 4   Number of points following
    speed: i64,           // 8   Fixed-point speed (16 fractional bits) in leptons per frame
    param: [i64; 2],      // 16  Kind-specific parameters, e.g. spiral radius and period or parabolic apex height
}                         //     Each point is three i64 values x, y, z in leptons, 24 bytes total
struct ProjectileStep {   // 56 bytes: ProjectileFrame result area
    flags: i32,           // 0   Bit 0 detonate, bit 1 set velocity, bit 2 set position, bit 3 set module data
    reserved: i32,        // 4   0
    velocity: [i32; 3],   // 8   New x, y, z velocity, fixed point (16 fractional bits), leptons per frame
    reserved2: i32,       // 20  0
    position: [i32; 3],   // 24  New x, y, z position in leptons
    reserved3: i32,       // 36  0
    data: [u8; 16],       // 40  New module data (Data0 bytes 0..7, Data1 bytes 8..15)
}
```

Der `out` Puffer in `get_many` und `client_get_many` enthält `n × m` zeilengroße `i64` Einträge. Die Eigenschaft `j` der Referenz `i` liegt bei `out[i * m + j]`. Eine Null- oder Weggang-Referenz schreibt 0 in die Zeile mit dem Status `Gone`. Jeder Eintrag verwendet den leeren Wert und Status des entsprechenden Skalar-Lesevorgangs. Schreiben Sie die Anzahl der geschriebenen Slots (einschließlich leerer Werte) in `count_out` und geben Sie den ersten Nicht-`Ok`-Status in Zeilenreihenfolge zurück, oder `Ok`, wenn alles erfolgreich war. Ein gültiger leerer Stapel gibt `(0, Ok)` zurück.

<a id="custom-sections"></a>
### Benutzerdefinierte Abschnitte

Das SDK gibt gepackte Little-Endian-Abschnitte ohne Ausrichtungsauffüllung aus. Jedes beginnt mit einem Formatversionsbyte. Jeder Name besteht aus einer Bytelänge von `u16`, gefolgt von ASCII-Bytes, wobei die ASCII-Groß-/Kleinschreibung ([RFC 12](0001-wasm-extension-modules.md#12-versions-and-abi)) ist. Lehnen Sie das Modul zum Zeitpunkt des Ladens wegen einer unbekannten Formatversion, abgeschnittenem Inhalt, nachgestellten Bytes, Nicht-ASCII-Namen oder doppeltem Namen innerhalb eines Abschnitts ab.

```rust
// vera.actions
format: u8,               // 1
count: u32,
[{ name_len: u16, name: [u8; name_len], key: i32 }; count]

// vera.notify
format: u8,               // 1
count: u32,
[{ name_len: u16, name: [u8; name_len] }; count]

// vera.vars (simulation modules only)
format: u8,               // 1
count: u32,
[{ name_len: u16, name: [u8; name_len], scope: u8, visibility: u8, default: i64 }; count]   // Scope, Visibility (8.3)

// vera.delivery
format: u8,               // 1
offset: u32,              // Delivery area offset in module memory
bytes: u32,               // Size of delivery area in bytes
```

INI-Aktionen und `lookup(ModuleAction, name)` Versand über `vera.actions`. Überprüfen Sie `vera.notify` beim Laden auf Namens-Hash-Kollisionen. Für `vera.vars.scope` bedeutet 0 global, 1 Haus und 2 Objekt. Zur Sichtbarkeit siehe 8.3. Ereignisse, Entscheidungen und deren Ergebnisbereiche, Nachrichten und Benachrichtigungen teilen `vera.delivery`. Eine einzelne Nachricht muss in den Zustellbereich passen.

<a id="ini-keys"></a>
### INI-Tasten

Siehe [RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions) für Regeln und [RFC 15.4](0001-wasm-extension-modules.md#154-preview-values) für Werte.

| Datei und Abschnitt | Schlüssel | Wert | Standard |
| --- | --- | --- | --- |
| Karte `[Basic]` | `VeraMinVersion` | Mindestspielversion. Erforderlich auf Karten mit Modulen. | Kein Standard |
| Karte `[VeraWasm]` | `Api` | `major.minor` for both `vera:sim` and `vera:client` | Erforderlich bei Modulen |
| Karte `[VeraWasm]` | `RulesSize`, `UISize` | Unkomprimierte Bytelänge des jeweiligen Moduls | Weglassen, wenn Modul fehlt |
| Karte `[VeraWasm]` | `StorageId` | ASCII-Name | Kartendateiname |
| Karte `[VeraWasmRulesPack]`, `[VeraWasmUIPack]` | `1`, `2`, …  | Standard Base64, 70 Zeichen pro Wert (Leser akzeptieren bis zu 127 Byte). Schlüssel sind aufeinanderfolgende Dezimalzahlen ab 1 ohne führende Nullen. Beitreten nach Nummer, nicht nach Dateireihenfolge. Ein wiederholter, fehlender oder nicht numerischer Schlüssel oder ein überlanger Wert verweigert die Übereinstimmung. Dekomprimieren Sie als Chunked LZO im `IsoMapPack5`-Format. | — |
| Mod `rulesmd.ini` `[VeraWasm]` | `Api` | `major.minor`, passend zur Importversion des Mod-Moduls | Erforderlich bei Modulen |
| Mod `rulesmd.ini` `[VeraWasm]` | `Budget`, `MapBudget` | Budgets pro Frame für Mod- bzw. Kartenmodule | Motorstandard und Obergrenze |
| Mod `rulesmd.ini` `[VeraWasm]` | `MapWasm` | `yes`, `no` | `yes` |
| Mod `rulesmd.ini` `[VeraWasm]` | `MapUI` | `overlay`, `full`, `no` | `overlay` |
| Mod `rulesmd.ini`, Abschnitt TechnoType, Waffe, Sprengkopf oder Projektil | `Vera.Tags` | Durch Kommas getrennte Tag-Abschnittsnamen | Keine |
| Mod `rulesmd.ini` `[VeraVars]` | Variablenname | `Scope,Visibility,Default` (Namen aus 8.3) | Keine |
| Karte `[VeraUI]`, `[VeraUI.<part>]` | `Parts`, Teileschlüssel | Wie hinzugefügt `veraui.ini` Teile (7.10) | Keine |
| Karte `[Actions]` | Aktionsart 100036 | `100036,4,name,0,0,0,0,A`. The name may have `mod.` or `map.` | haben — |
| Tag-Bereich | `Trigger` | Durch Kommas getrennte Triggerabschnittsnamen | — |
| Trigger-Bereich | `Event`, `Event<n>` | `name` oder `name(op,interval,id,value)` (`EventDef` Felder, nachgestellte Argumente optional). Alle Ereignisse müssen stattfinden. | Mindestens ein |
| Trigger-Bereich | `Where<n>`, `Event<k>.Where<n>` | Filterklausel ([RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions)). `Where<n>` gehört zum ersten Ereignis. | Keine |
| Trigger-Bereich | `Action`, `Action<n>` | `Wasm:name` für eine Modulaktion. Ansonsten `name(target,params…)`, mit einem `ActionTarget` Namen und Parametern in der Tabellenreihenfolge von Abschnitt 5. | Keine |
| Trigger-Bereich | `Decide` | `Wasm:name`, ein Entscheidungsbearbeiter | Keine |
| Trigger-Bereich | `House` | Ländername | 0 (aktuelles Haus des Subjekts oder Neutral ohne Subjekt) |
| Trigger-Bereich | `Difficulty` | Durch Kommas getrenntes `Easy`, `Normal`, `Hard` | Alle |
| Trigger-Bereich | `Repeat` | `TagRepeat` name: `OneTimeOr`, `OneTimeAnd`, `Repeating` | `OneTimeOr` |
| `veraui.ini` | `[Layouts]`, Layoutabschnitte `Version`, `<layout>.<part>` Abschnitte | Siehe [interface layout](../interface-layout.md) und 7.10 für Teilschlüssel | — |

## 1. Simulations-ABI <a id="1-simulation-abi"></a>

Schnittstelle `vera:sim@1`. Der Name des Importmoduls ist `vera:sim@<major>.<minor>` (mindestens erforderliche Version, identisch für alle Importe eines Moduls und passend zu `Api=`). Import- und Exportnamen sind die Funktionsnamen unten. Signaturen verwenden Kern-Wasm-Typen. Sowohl `ptr` als auch `len` sind `i32`. Siehe Schnittstellendefinition für Kosten ([RFC 4](0001-wasm-extension-modules.md#4-determinism)).

<a id="11-imports"></a>
### 1.1 Importe

In der Verfügbarkeitsspalte bedeutet `init` `vera_init`, `rules` bedeutet `on_rules`, `decide` bedeutet `on_decide` (das Aufrufen anderer Funktionen deaktiviert das Modul) und `all` bedeutet andere Aufrufe. Nicht verfügbare Funktionen in `init` oder `rules` geben `Unsupported` zurück.

| # | Funktion | Signatur | Semantik | Erhältlich in |
| --- | --- | --- | --- | --- |
| 1 | `frame` | `() -> i32` | Aktuelle Bildnummer. Kann nicht fehlschlagen, daher wird der Wert ohne Status zurückgegeben. | alle, entscheiden |
| 2 | `random` | `(lo: i32, hi: i32, out: ptr) -> i32` | Schreiben Sie eine `i32` Ganzzahl in `[lo, hi]`, die aus dem Modulstream stammt. Verwenden Sie in `on_decide` einen Substream, der vom Schlüssel der aktuellen Anfrage ([RFC 4](0001-wasm-extension-modules.md#4-determinism)) abgeleitet ist, ohne den Hauptstream voranzutreiben. `lo > hi` ist ungültig. | alle, entscheiden |
| 3 | `log` | `(ptr, len)` | Schreibe eine Zeile in das In-Game-Log | init, Regeln, alle, entscheiden |
| 4 | `has_kind` | `(table: i32, id: i32) -> i32` | 1, wenn `id` in `table` (`Table`) verfügbar ist, 0, wenn unbekannt oder in diesem Spiel deaktiviert | init, Regeln, alle, entscheiden |
| 5 | `lookup` | `(kind: i32, ptr, len, out: ptr) -> i32` | Lösen Sie einen Namen auf und schreiben Sie seine `i32` ID (8.1) in `out` oder −1 und `NotFound` | init, Regeln, alle, entscheiden |
| 6 | `name_of` | `(kind: i32, id: i32, out: ptr, cap: i32, len_out: ptr) -> i32` | Schreiben Sie den Namen der ID in `out` und ihre Länge (`i32`) in `len_out` | init, Regeln, alle, entscheiden |
| 7 | `get` | `(ref: i64, prop: i32, out: ptr) -> i32` | Schreiben Sie den effektiven Eigenschaftswert (`i64`), einschließlich Modifikatoren | alle, entscheiden, Regeln (nur Referenzen zu Typen und globalen Regeln) |
| 8 | `get_many` | `(refs: ptr, n: i32, props: ptr, m: i32, out: ptr, count_out: ptr) -> i32` | Lesen Sie `m` Eigenschaften von `n` Referenzen und schreiben Sie die Anzahl der geschriebenen Werte (`i32`) in `count_out` | alle, entscheiden, Regeln (nur Referenzen zu Typen und globalen Regeln) |
| 9 | `set` | `(ref: i64, prop: i32, value: i64) -> i32` | Schreiben Sie eine Eigenschaft über ihren Eigentümer und geben Sie den Status zurück | alle, Regeln (nur Referenzen auf Typ und globale Regeln) |
| 10 | `modify` | `(ref: i64, prop: i32, op: i32, value: i64, frames: i32, source: i64, group: i32, out: ptr) -> i32` | Fügen Sie einen Modifikator (`ModifierOp`) hinzu und schreiben Sie sein Handle (`i64`). Negativ `frames` bedeutet unbegrenzte Dauer. Ein `group` von 0 bedeutet nicht gruppiert. | alle |
| 11 | `unmodify` | `(modifier: i64) -> i32` | Entfernen Sie einen Modifikator. Gibt `Gone` zurück, wenn abgelaufen. | alle |
| 12 | `rules_get` | `(sec: ptr, sec_len, key: ptr, key_len, out: ptr, cap: i32, len_out: ptr) -> i32` | Roher String für einen Schlüssel. Schreiben Sie seine Länge (`i32`) in `len_out` oder −1 und `NotFound` für einen fehlenden Schlüssel. | alles, entscheiden, Regeln |
| 13 | `rules_set` | `(sec: ptr, sec_len, key: ptr, key_len, val: ptr, val_len) -> i32` | Schreiben Sie einen Schlüssel in `on_rules` (außer dem AI-Dokument, [RFC 6d](0001-wasm-extension-modules.md#6d-ai)). Während eines Spiels immer `Refused` in Version 1 ([RFC 8](0001-wasm-extension-modules.md#8-changing-rules)). | alle, Regeln |
| 14 | `var_get` | `(scope: i64, var: i32, out: ptr) -> i32` | Lesen Sie eine Variable (`i64`). `scope` ist 0 für global oder eine Referenz auf ein Haus oder Objekt. | alle, entscheiden |
| 15 | `var_set` | `(scope: i64, var: i32, value: i64) -> i32` | Schreiben Sie eine Variable und setzen Sie die Timer der darauf wartenden Trigger zurück | alle |
| 16 | `find` | `(query: ptr, len, out: ptr, cap: i32, res: ptr) -> i32` | Führen Sie ein `Query` aus, schreiben Sie Verweise auf `out` und ein `FindResult` (Zählung, als nächstes) auf `res` und geben Sie den Status zurück. Siehe „Strings und Puffer“. | alle, entscheiden |
| 17 | `trigger_create` | `(def: ptr, len, out: ptr) -> i32` | Erstellen Sie einen Trigger (`TriggerDef`) und schreiben Sie dessen Handle (`i64`). Ein fehlender Wegpunkt gibt 0 und `NotFound` zurück. Ein deaktiviertes Ares-Ereignis (4.2) gibt (0, nicht unterstützt) zurück. | alle |
| 18 | `trigger_remove` | `(t: i64) -> i32` | Entfernen Sie den Trigger und alle seine Instanzen (verzögert) | alle |
| 19 | `trigger_bind` | `(t: i64, ref: i64) -> i32` | An ein Objekt, einen Typ, eine Waffe, einen Sprengkopf- oder Projektiltyp oder an eine Zelle binden (nur Ereignisse, die in 4.1 mit „Zellbindung“ gekennzeichnet sind) | alle |
| 20 | `trigger_unbind` | `(t: i64, ref: i64) -> i32` | Entfernen Sie eine Bindung | alle |
| 21 | `action` | `(kind: i32, target: i64, params: ptr, len, out: ptr) -> i32` | Führen Sie eine Aktion aus (Abschnitt 5, `ActionParams`). Schreiben Sie das erstellte Objekt (`i64`), sonst 0. | alle |
| 22 | `send_notify` | `(to: i64, id: i32, ptr, len) -> i32` | Benachrichtigen Sie die Spieler des Hauses `to` oder die Beobachter, wenn `to` 0 ist. Bei Überschreitung der Größen- oder Anzahlanzahl pro Frame wird `Refused` zurückgegeben. | alle |
| 23 | `order` | `(house: i64, ptr, len) -> i32` | Stellen Sie einen Standard-Spielerbefehl (`Order`) für das Computerhaus `house` in die Warteschlange. Es führt den nächsten Frame aus, validiert wie die Spielereingabe dieses Hauses ([RFC 6g](0001-wasm-extension-modules.md#6g-house-orders)). | alle |

- In `on_rules` entspricht `set` bei Typ- und globalen Regelverweisen `rules_set` mit dem Wert in INI-Textform. `get` liest die bis zu diesem Punkt verarbeiteten Werte in der aktuellen Ebene. Trigger-, Aktions-, Variablen-, Modifikator- und `find`-Aufrufe sowie Lese- oder Schreibvorgänge für andere Referenzen geben `Unsupported` zurück.
- Schreibfunktionen sind `set`, `modify`, `unmodify`, `rules_set`, `var_set`, `trigger_create`, `trigger_remove`, `trigger_bind`, `trigger_unbind`, `action`, `send_notify` und `order`.

<a id="12-exports"></a>
### 1.2 Exporte

Exportieren Sie Funktionen nach Bedarf. Informationen zum Timing finden Sie unter [RFC 5](0001-wasm-extension-modules.md#5-execution-model). Ein Modul, das Speicher definiert, muss ihn als `memory` ([RFC 3](0001-wasm-extension-modules.md#3-loading-and-validation)) exportieren.

| Exportieren | Signatur | Wann | Stufe |
| --- | --- | --- | --- |
| `vera_init` | `()` | Wird vom SDK aus Code der obersten Ebene generiert (kein `start`-Abschnitt). Wird einmal vor dem ersten anderen Aufruf ausgeführt. | v1 |
| `on_rules` | `()` | Einmal auf der Ebene des Moduls in der Regelverarbeitung | v1 |
| `on_scenario_start` | `()` | Sobald das Szenario beginnt | v1 |
| `on_frame` | `()` | Jeder Frame am Ende der Modulphase. Das SDK führt Rückrufe aus, die mit `onFrame(new Every(N), fn)` registriert sind. | v1 |
| `on_events` | `(ptr, count: i32)` | Jeder Frame in der Modulphase nach `on_message`. Stellt in der Warteschlange befindliche Datensätze der Reihe nach über einen oder mehrere Anrufe hinweg bereit, jeweils mit `count` Einträgen vom Typ `EventRecord`. | v1 |
| `on_decide` | `(ptr, count: i32)` | Wird synchron aufgerufen, wenn die Engine an einem Entscheidungspunkt ein Ergebnis festschreibt. `count` Einträge vom Typ `DecideRecord`, immer 1 in Version 1. | v1 |
| `on_message` | `(sender: i64, ptr, len)` | Einmal pro eingehender Client-Nachricht desselben Ursprungs. `sender` ist das Haus des Absenders. `ptr` zeigt in den Lieferbereich. | v1 (Phase 2) |

Es gibt kein `on_load`. Projektilpfade nutzen die Entscheidungsereignisse `Launch` und `ProjectileFrame` (4.5) ohne zusätzliche Exporte.

## 2. Clients-ABI <a id="2-client-abi"></a>

Schnittstelle `vera:client@1`, Importmodulname `vera:client@<major>.<minor>`, mit den Versionsregeln aus Abschnitt 1. Alle Namen beginnen mit `client_`. Gleitkomma ist verfügbar. Informationen zu Importbeschränkungen und Budgets finden Sie unter [RFC 1](0001-wasm-extension-modules.md#1-two-worlds) und [RFC 3](0001-wasm-extension-modules.md#3-loading-and-validation).

### 2.1 Importe

Lesevorgänge machen nur sichtbar, was die Benutzeroberfläche des aktuellen Players anzeigen kann (Spalte „Client“ in Abschnitt 7).

| # | Funktion | Signatur | Semantik |
| --- | --- | --- | --- |
| 1 | `client_frame` | `() -> i32` | Zuletzt fertiggestellter Simulationsrahmen. Kann nicht fehlschlagen, daher wird der Wert ohne Status zurückgegeben. |
| 2 | `client_random` | `(lo: i32, hi: i32, out: ptr) -> i32` | Schreiben Sie ein lokales zufälliges `i32` nur zur Präsentation |
| 3 | `client_log` | `(ptr, len)` | Schreiben Sie an die In-Game-Konsole |
| 4 | `client_has_kind` | `(table: i32, id: i32) -> i32` | Als `has_kind` |
| 5 | `client_lookup` | `(kind: i32, ptr, len, out: ptr) -> i32` | Als `lookup`. Variablen- und Benachrichtigungsnamen stammen aus Simulationsmoduldeklarationen für diese Übereinstimmung. |
| 6 | `client_name_of` | `(kind: i32, id: i32, out: ptr, cap: i32, len_out: ptr) -> i32` | Als `name_of` |
| 7 | `client_get` | `(ref: i64, prop: i32, out: ptr) -> i32` | Eine Eigenschaft lesen (`i64`). Ein unsichtbares Objekt ergibt `Gone`. Eine unsichtbare Eigenschaft gibt ihren leeren Wert und `Refused` zurück. |
| 8 | `client_get_many` | `(refs: ptr, n: i32, props: ptr, m: i32, out: ptr, count_out: ptr) -> i32` | Layout und Chargenstatus wie bei `get_many`, mit `client_get` Sichtbarkeitsprüfungen für jeden Eintrag |
| 9 | `client_find` | `(query: ptr, len, out: ptr, cap: i32, res: ptr) -> i32` | Als `find`, beschränkt auf Einträge, die für den aktuellen Spieler sichtbar sind |
| 10 | `client_var_get` | `(scope: i64, var: i32, out: ptr) -> i32` | Lesen Sie eine Variable (`i64`), vorbehaltlich der Sichtbarkeit ([RFC 6e](0001-wasm-extension-modules.md#6e-variables)) |
| 11 | `client_set` | `(ref: i64, prop: i32, value: i64) -> i32` | Schreiben Sie eine Eigenschaft einer kundeneigenen Referenz (Knoten, Kamera, Cursor, lokale Einstellungen). Das Schreiben eines Knotens ohne Erlaubnis gibt `Refused` ([RFC 10](0001-wasm-extension-modules.md#10-client-modules)) zurück. |
| 12 | `client_set_bytes` | `(ref: i64, prop: i32, ptr, len) -> i32` | Schreiben Sie eine Zeichenfolge oder Byte-Eigenschaft (`Label`, `Art`, `Items`, `ItemProgress` usw.). Das Schreiben eines Knotens ohne Erlaubnis gibt `Refused` zurück. |
| 13 | `client_node_create` | `(kind: i32, parent: i64, props: ptr, len, out: ptr) -> i32` | Erstellen Sie einen Knoten (`NodeKind`) und schreiben Sie sein Handle (`i64`) mit anfänglichen Eigenschaften aus einem `PropValue`-Array. Ein `parent` von 0 bedeutet höchste Ebene. |
| 14 | `client_node_remove` | `(node: i64) -> i32` | Entfernen Sie einen Knoten und seine Nachkommen. Das Entfernen eines Knotens ohne Erlaubnis gibt `Refused` zurück. |
| 15 | `client_node_find` | `(ptr, len, out: ptr) -> i32` | Suchen Sie einen Knoten bei `Name` und schreiben Sie sein Handle (`i64`) (7.10, Teilname im aktiven Layout für INI-Knoten). Durchsuchen Sie zuerst die eigene Quelle des Moduls. Innerhalb einer Gruppe gleicher Namen wird der zuerst erstellte zurückgegeben. Keine Übereinstimmung gibt zurück (0, NotFound). |
| 16 | `client_action` | `(kind: i32, target: i64, params: ptr, len) -> i32` | Eine lokale Aktion ausführen (5.4, `ActionParams`) |
| 17 | `client_send_order` | `(ptr, len) -> i32` | Geben Sie einen Standard-Spielerbefehl (`Order`) aus, validiert wie die Spielereingabe |
| 18 | `client_send_message` | `(ptr, len) -> i32` | Platzieren Sie eine Nachricht im Befehlsstream für `on_message` des Simulationsmoduls gleichen Ursprungs. Beobachter erhalten `Refused`. Es gelten Größen- und Ratenbeschränkungen ([RFC 11](0001-wasm-extension-modules.md#11-multiplayer)). |
| 19 | `client_storage_read` | `(key: ptr, key_len, out: ptr, cap: i32, len_out: ptr) -> i32` | Lesespeicher für den Ursprung dieses Moduls. Schreiben Sie die Länge (`i32`) in `len_out` oder −1 und `NotFound` für keinen Eintrag ([RFC 10](0001-wasm-extension-modules.md#10-client-modules)). |
| 20 | `client_storage_write` | `(key: ptr, key_len, data: ptr, data_len) -> i32` | Schreibspeicher. `data_len` von 0 löscht den Schlüssel. ASCII-Schlüssel von 1..64 Byte, Werte ≤ 16 KiB, ≤ 256 Schlüssel und ≤ 256 KiB Gesamtschlüssel plus Werte pro Ursprung. Das Überschreiten eines Grenzwerts gibt `Refused` zurück und spart Speicherplatz. |

Nur `client_lookup`, `client_name_of`, `client_has_kind` und `client_log` sind in `client_init` verfügbar.

<a id="22-exports"></a>
### 2.2 Exporte

Alle sind v1 (Phase 2).

| Exportieren | Signatur | Wann |
| --- | --- | --- |
| `client_init` | `()` | SDK-generiert aus Top-Level-Code. Einmal vor dem ersten weiteren Anruf. |
| `client_on_start` | `()` | Sobald die Match-Benutzeroberfläche erstellt und das INI-Layout geladen ist. Für einen wiedereintretenden Spieler einmal nach dem Aufholen. |
| `client_on_render` | `(dt: f32, alpha: f32)` | Einmal pro Renderframe. `dt` und `alpha` dienen nur der Präsentation. |
| `client_on_events` | `(ptr, count: i32)` | Einmal pro Renderframe vor `client_on_render`. Verwendet `ClientEventRecord` (4.6). |

## 3. SDK-Zuordnungen <a id="3-sdk-mappings"></a>

Die Tabelle verwendet TypeScript. Rust verwendet Newtypes und Snake Case (`where_prop`). Namen sind vorläufig.

| Zweck | TypeScript | Host-Anruf |
| --- | --- | --- |
| Eine Eigenschaft lesen | `Techno.health(t)`, `House.money(h)`, `Cell.landType(c)` | `get` |
| Schreiben Sie eine Eigenschaft | `Techno.setOwner(t, h)`, `Techno.setMission(t, Mission.Hunt)`, `Trigger.setEnabled(t, false)` | `set` |
| Stapellesen | `Techno.read(list, [Prop.Health, Prop.Owner])` | `get_many` |
| String-Eigenschaft | `House.name(h)` returns `string` | `get` plus `name_of` |
| Modifikatoren | `Modifier.multiply(t, Prop.SpeedMultiplier, fixed(0.5), 150)`. Mit `Modifier.add` hinzufügen, mit `Modifier.override` überschreiben, mit `Modifier.remove(m)` vorzeitig entfernen. | `modify`, `unmodify` |
| Aktionen | Eine Funktion pro Art, z.B. `Action.nukeStrike(cell, house)`, `Action.launchSuperWeapon(house, type, cell)`, `Action.createObject(cell, type, house)`, `Action.addMoney(house, amount)` | `action` |
| Hausreihenfolgen | `House.order(h, Order.queueProduction(Rules.technoType("HTNK")))`, `House.order(h, Order.attackMove(units, cell))`. `Client.order` nimmt die gleichen Builder | `order` |
| Aktionen auslösen | `ActionDef.damage(Target.Other, warhead, 50)`, `ActionDef.setVar(Target.Subject, v, 1)` only construct an `ActionDef` | — |
| Auslöser | `Trigger.on(event).bind(ref).immediate(def).enqueue(fn).done()`, `.decideSync(fn)` | `.decideSync` and `.done` call `trigger_create`, then `trigger_bind` for each `.bind` |
| Immobilienumfrage | `Trigger.onProperty(prop, op, value, interval)` | Konstruiert ein `EventDef` für `PropertyPoll` (4.4) |
| Bindungen | `Trigger.bind(t, ref)`, `Trigger.unbind(t, ref)`, `Trigger.remove(t)`, `Trigger.bindAllTypes(t, NameKind.TechnoType)` | `trigger_bind`, `trigger_unbind`, `trigger_remove`. `bindAllTypes` ruft `find` mit dem Gültigkeitsbereich `Types` und einem Art Platzhalter auf, dann `trigger_bind` einmal pro Typ. |
| Variablen | Deklarationen erzeugen `Wave.get()`, `Panicked.get(unit)`, `ReinforcementsBought.set(house, 1)`. Bestandsvariablen verwenden `Var.local(n).get()`, `Var.global(n).set(value)`. | Cache `lookup` bei der Initialisierung (Bestands-IDs sind festgelegt). Ein `var_get` oder `var_set` pro Zugriff. Clients haben nur `client_var_get`. |
| Namen | `Rules.technoType("E1")`, `Rules.weapon("RedEye2")`, `Rules.superWeaponType("NukeSpecial")` geben Referenzen zurück, ebenso wie `Rules.country(name)` für einen Ländernamen | Codieren Sie die Typreferenz bei erfolgreichem `lookup`. Bei einem Fehler gibt das SDK `NO_HANDLE` zurück und behält `NotFound` bei. |
| Regeln | `Rules.get(section, key)`, `Rules.set(section, key, value)` | `rules_get`, `rules_set` |
| Suchen | `.first()` oder `.page(buffer, after)`. `.country(americans)` filtert nach Land. | Ein `find` pro `.page` Anruf. Verwendet zuerst Kapazität 1, ruft erneut von `next` auf, bis eine Übereinstimmung oder `next=0` vorliegt, und gibt dann 0 für keine Übereinstimmung zurück. „country“ nimmt einen aufgelösten Ländertypverweis und generiert eine Ländergleichheitsklausel. |
| Andere | `Cell.at(x, y)`, `Waypoint.cell(n)` only encode references. `Notify.id(name)`, `Notify.send(to, id, data)` | Kein Aufruf zur Einreichung von Referenzen. Benachrichtigungen verwenden `lookup`, `send_notify`. |
| Registrierung | Oberste Ebene `onScenarioStart(fn)`, `onFrame(new Every(N), fn)`, `onMessage(fn)`, `namedAction(name, fn)`. Client `onStart(fn)`, `onRender(fn)`, `onClientEvent(ClientEvent.Click, fn)` | SDK-generierte Exporte |
| Client | `Ui.find(name)`, `Ui.create(NodeKind.Text, parent)`, `Node.setLabel(n, text)`, `Node.setVisible(n, v)`, `Client.viewer()`, `Client.sendMessage(data)`, `Client.order(...)`, `Storage.read(key)`, `Node.setItems(n, items)` | Jeweils ein `client_*` Anruf. `Storage.read` ruft zweimal auf, wenn der Wert seinen Puffer überschreitet. `Node.setItems` verbindet Einträge mit `\n` und ruft `client_set_bytes` auf. |

- Ereignisansichten sind nur während ihres Rückrufs gültig. Benannte Felder lesen die ABI-Felder unten an Ort und Stelle, mit denselben Einheiten und leeren Werten. Gemeinsame Felder behalten ihre Namen. Entscheidungsansichten lesen das eingebettete Ereignis. `setResult(v)` schreibt `result` und setzt `handled=1`.
- Siehe 5.1, 8.3 und 8.1 für `Target`, `VarTarget` bzw. `NameKind`. `.once()` wählt das einmalige Verhalten aus. `.house(h)` stellt das Haus ein. `.where`, `.whereOther` und `.whereHouse` prüfen die Eigenschaften des Subjekts, des anderen Objekts bzw. des Hauses.
- `.immediate(def)` und `.enqueue(fn)` können sich wiederholen. Ersteres wird am Triggerpunkt ausgeführt, letzteres liefert während der Modulphase. `.done()` schließt die Definition ab. Für Ereignisse, die Entscheidungen unterstützen, legt `.decideSync(fn)` einen synchronen Entscheidungshandler fest und schließt die Definition ab.
- `namedAction(name, fn)` erfordert einen String-Literalnamen, der zur Build-Zeit in `vera.actions` geschrieben wird.

| SDK-Ansicht | Benanntes Feld → Datensatzfeld |
| --- | --- |
| `TakeDamageEvent` | `victim → subject`, `attacker → other`, `damage → value`, `warhead → id` |
| `FireEvent` | `shooter → subject`, `target → other`, `targetCell → cell`, `weaponSlot → value`, `weapon → id` |
| `TargetChangedEvent` | `newTarget → other` |
| `ClickEvent` (Client) | `node → ref`, `itemIndex → value` |

## 4. Ereignissarten <a id="4-event-kinds"></a>

Siehe [RFC 5](0001-wasm-extension-modules.md#5-execution-model), [RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions), [RFC 6f](0001-wasm-extension-modules.md#6f-decidable-events) und [RFC 7](0001-wasm-extension-modules.md#7-runtime-triggers-and-tags).

**Felder** listet ausgefüllte `EventRecord` Felder auf. **Binding** schränkt ein, welche Subjekte ein Ereignis auslösen. Unter „Objekt“ versteht man ein Objekt mit einem Trigger, der direkt, nach Typ oder Tag, gebunden ist. Typ bedeutet einen gebundenen Typ. Zelle bezeichnet eine Zelle mit einem CellTag oder einer Zellbindung. Global erfordert keine Bindung. **Ergebnisslot** beschreibt `result` (auch die Bedeutung von `native`). Jede Ereignisart hat eine feste Ergebnisbereichsgröße ([RFC 15.4](0001-wasm-extension-modules.md#154-preview-values)). Haus-Tag-Ereignisse werden alle 8 Frames abgefragt. Logik-Tag-Ereignisse fragen jeden Frame ab.

<a id="41-stock-events-061"></a>
### 4.1 Originalereignisse 0..61

Die Klasse `R` wird geliefert, `H` fragt ein Haus-Tag ab und `L` fragt ein Logik-Tag ab. Die Felder `S`, `O` und `Hs` bezeichnen Betreff, Sonstiges und Haus. „Persistent“ bedeutet, dass das Ereignis einen dauerhaften Status schreibt. H und L sind global. R verwendet standardmäßig die Objektbindung, mit Ausnahmen in der Tabelle. Alle sind `v1` außer `later` Ereignisse 0, 2, 3, 24, 31, 33, 51, 53, 54 und 59 und haben keine Entscheidungsform.

| # | API-Name | Argumente | Klasse | Felder | Verbindliche Ausnahmen und Hinweise |
| --- | --- | --- | --- | --- | --- |
| 0 | — | — | — | — | Privat, niemals wahr |
| 1 | `EnteredBy` | `value` Hausindex (−1 für alle) | R | S, O, behaltenes Hs | Dauerhaft |
| 2 | `SpiedBy` | Ignored | R | S, O |  |
| 3 | `ThievedBy` | `value` house index | R | S, Hs |  |
| 4 | `DiscoveredByPlayer` | Ignored | R | S, O |  |
| 5 | `HouseDiscovered` | `value` house | H | Hs |  |
| 6 | `AttackedByAnyHouse` | Ignored | R | S, O |  |
| 7 | `DestroyedByAnyHouse` | Ignoriert | R | S, O | Erfordert eine Kill-Quelle |
| 8 | `AnyEvent` | — | H | S |  |
| 9 | `AllUnitsDestroyed` | `value` house | H | Hs |  |
| 10 | `AllBuildingsDestroyed` | `value` house | H | Hs |  |
| 11 | `AllDestroyed` | `value` house | H | Hs |  |
| 12 | `CreditsExceed` | `value` credits | H | Hs |  |
| 13 | `ElapsedTime` | `value` seconds (×15 frames) | L | — |  |
| 14 | `MissionTimerExpired` | — | L | — |  |
| 15 | `BuildingsDestroyedCount` | `value` count | H | Hs |  |
| 16 | `UnitsDestroyedCount` | `value` count | H | Hs |  |
| 17 | `NoFactoriesLeft` | — | H | Hs |  |
| 18 | `CiviliansEvacuated` | — | H | Hs |  |
| 19 | `BuildBuildingType` | `value` BuildingType-Index | H | Hs | Persistent, akzeptiert auch `id` |
| 20 | `BuildUnitType` | `value` VehicleType-Index | H | Hs | Als 19 |
| 21 | `BuildInfantryType` | `value` Infanterietypindex | H | Hs | Als 19 |
| 22 | `BuildAircraftType` | `value` AircraftType-Index | H | Hs | Als 19 |
| 23 | `TeamLeavesMap` | `id` Teamtyp | R | — | Globale Bindung |
| 24 | `ZoneEntryBy` | `value` house (−1 for any) | R | S, O, retained Hs |  |
| 25 | `CrossesHorizontalLine` | Als 24 | R | O, behaltenes Hs | Zellbindung |
| 26 | `CrossesVerticalLine` | Als 24 | R | O, behaltenes Hs | Zellbindung |
| 27 | `GlobalIsSet` | `value` 0..49 | L | — |  |
| 28 | `GlobalIsClear` | `value` 0..49 | L | — |  |
| 29 | `DestroyedByAnythingNotInfiltrate` | Ignored | R | S, O |  |
| 30 | `LowPower` | `value` house | H | Hs |  |
| 31 | `BridgeDestroyed` | Ignoriert | R | `cell` | Zellbindung |
| 32 | `BuildingExists` | `value` BuildingType-Index | H | Hs | Dauerhaft |
| 33 | `SelectedByPlayer` | Ignoriert | R | S | Online deaktiviert. Clientsformular: `SelectionChanged` (4.6) |
| 34 | `ComesNearWaypoint` | `value` Wegpunkt | R | S | Innerhalb von 0x500 Leptonen |
| 35 | `EnemyInSpotlight` | Ignored | R | S |  |
| 36 | `LocalIsSet` | `value` 0..99 | L | — |  |
| 37 | `LocalIsClear` | `value` 0..99 | L | — |  |
| 38 | `FirstDamagedCombat` | Ignoriert | R | S, O | Erfordert eine Schadensquelle |
| 39 | `HalfHealthCombat` | Ignored | R | S, O |  |
| 40 | `QuarterHealthCombat` | Ignored | R | S, O |  |
| 41 | `FirstDamagedAny` | Ignored | R | S, O (may be 0) |  |
| 42 | `HalfHealthAny` | Ignored | R | S |  |
| 43 | `QuarterHealthAny` | Ignored | R | S |  |
| 44 | `AttackedByHouse` | `value` Haus-Array-Index | R | S, O | Ares übersetzt Player@X |
| 45 | `AmbientLightBelow` | `value` | L | — | Wird überprüft, wenn sich das Umgebungslicht ändert |
| 46 | `AmbientLightAbove` | `value` | L | — | Als 45 |
| 47 | `ElapsedScenarioTime` | `value` seconds | L | — |  |
| 48 | `DestroyedByAnything` | Ignored | R | S, O (may be 0) |  |
| 49 | `PickupCrate` | Ignored | R | S |  |
| 50 | `PickupCrateAny` | Ignoriert | L | — | Wird bei der Abholung einer Kiste überprüft |
| 51 | `RandomDelay` | `value` Sekunden | L | — | RNG-nativ |
| 52 | `CreditsBelow` | `value` credits | H | Hs |  |
| 53 | `SpyAsHouse` | `value` Haus | R | S, Hs | Dauerhaft |
| 54 | `SpyAsInfantry` | `value` Infanterietyp-Index | R | S | Dauerhaft |
| 55 | `NavalUnitsDestroyed` | `value` house | H | Hs |  |
| 56 | `LandUnitsDestroyed` | `value` house | H | Hs |  |
| 57 | `BuildingDoesNotExist` | `value` BuildingType index | H | Hs |  |
| 58 | `PowerFull` | `value` house | H | Hs |  |
| 59 | `EnteredOrOverflownBy` | As 1 | R | S, O, retained Hs |  |
| 60 | `TechTypeExists` | `id` type, `value` count | L | — |  |
| 61 | `TechTypeDoesNotExist` | `id` type | L | — |  |

### 4.2 Ares-Ereignisse 62..88

Nur mit `rules.ares_form()` verfügbar. Andernfalls gibt `trigger_create` 0 zurück und `Unsupported` und `has_kind` gibt 0 zurück. Die Ereignisse 62..86 sind `v1`, 87 und 88 `later`, alle ohne Entscheidungsform. R-Ereignisse bevölkern `subject` und binden an Objekte. H und L sind global.

| # | API-Name | Argumente | Klasse |
| --- | --- | --- | --- |
| 62 | `UnderEmp` | — | R |
| 63 | `UnderEmpByHouse` | `value` Haus | R |
| 64 | `RemovedFromEmp` | — | R |
| 65 | `RemovedFromEmpByHouse` | `value` Haus | R |
| 66 | `InSpotlight` | — | R |
| 67 | `DriverKilled` | — | R |
| 68 | `DriverKilledByHouse` | `value` Haus | R |
| 69 | `VehicleTaken` | — | R |
| 70 | `VehicleTakenByHouse` | `value` Haus | R |
| 71 | `Abducted` | — | R |
| 72 | `AbductedByHouse` | `value` Haus | R |
| 73 | `AbductsSomething` | — | R |
| 74 | `AbductsSomethingOfHouse` | `value` Haus | R |
| 75 | `SuperWeaponActivated` | `value` Superwaffentypindex | H |
| 76 | `SuperWeaponDeactivated` | `value` Superwaffentypindex | H |
| 77 | `SuperWeaponNearWaypoint` | `id` Superwaffentyp, `value` Wegpunkt (5 Zellen) | H |
| 78 | `HouseReverseEngineeredType` | `id` Typ | H |
| 79 | `SomethingReverseEngineered` | — | R |
| 80 | `TypeReverseEngineered` | `id` Typ | R |
| 81 | `HouseOwnsAtLeast` | `id`, `value` | H |
| 82 | `HouseOwnsAtMost` | `id`, `value` | H |
| 83 | `AttackedOrDestroyedByAnybody` | — | R |
| 84 | `AttackedOrDestroyedByHouse` | `value` Haus | R |
| 85 | `DestroyedByHouse` | `value` Haus | R |
| 86 | `TypeCountAtMost` | `id`, `value` | L |
| 87 | `HouseNoKeepAliveObjects` | `value` Haus | H |
| 88 | `HouseNoKeepAliveBuildings` | `value` Haus | H |

<a id="43-new-delivered-events"></a>
### 4.3 Neu ausgelieferte Ereignisse

Modifikatorereignisse werden nach Ziel gebunden. Binden Sie für ein Objekt dieses Objekt. Für ein Haus ist das Ereignis global und setzt `house`.

Diese Ereignisse werden an sicheren Punkten ausgelöst. **Objekt + Waffe** ermöglicht auch die Bindung an Waffen-, Sprengkopf- oder Projektiltypen ([RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions)). Die Stufe gilt für das gelieferte Formular. Von den Entscheidungsformularen ist nur `TakeDamage` `v1`. Die von `Fire`, `FatalDamage` und `TargetChanged` sind `later`. 100037 und 100038 sind reserviert (`OnBehavior`, `OnBehaviorExpire`).

| # | Ereignis | Felder | Wenn angehoben | Bindung | Entscheidungspunkt → Ergebnis (— bedeutet keine Entscheidung) | Stufe |
| --- | --- | --- | --- | --- | --- | --- |
| 100000 | `TakeDamage` | `other` Quelle (kann 0 sein), `value` positiver Schaden, nach Rüstungsmultiplikatoren, Immunitäten, Abfall, den Versen der betroffenen Rüstung, der Obergrenze, dem Gebäudeminimum und Ares-Keulung. Zugestellte Aufzeichnungen halten es vor dem Treffer gesund, Entscheidungen sehen es entfesselt. `id` Sprengkopf, `x`, `y`, `z` Subjektposition in Leptonen | Nach Schadensersatz | Objekt | Bevor Schaden entsteht, nur wenn dieser Wert über 0 liegt → endgültiger Schaden vor der Gesundheitsbegrenzung (begrenzt auf 0..2^31−1). Nullschaden und Heilung sind nicht gefragt. | v1 |
| 100001 | `HitByWarhead` | `id` Sprengkopf, `value` Endschaden, `other` Quelle, `x`, `y`, `z` Subjektposition in Leptonen | Nachdem der Schaden akzeptiert wurde, ausgenommen Immuntreffer | Objekt | — | später |
| 100002 | `AttackedBy` | `other` Angreifer, `value` Waffenslot (−1 für keine), `projectile` (kann 0 sein) | Am Ziel nach Schussschritt | Objekt | — | v1 |
| 100003 | `FatalDamage` | `other` Angreifer (kann 0 sein), `value` Schaden, `id` Sprengkopf, `x`, `y`, `z` Subjektposition in Leptonen | Nach der Begehung eines tödlichen Schadens, vor der Todesbearbeitung, die erneut überprüft wird | Objekt | Während der Todesverarbeitung → Todesergebnis: Bits 0–31 Todeswaffen-ID plus 1 (0 für keine), Bit 32 spawnen Überlebende, Bit 33 hinterlassen Wrack | v1 |
| 100004 | `Killed` | `other` Killer (kann 0 sein), `id` tödlicher Sprengkopf (−1 für keinen), `x`, `y`, `z` Todesposition in Leptonen | Nach der Aufnahme töten | Objekt | — | v1 |
| 100005 | `Fire` | `other` Ziel (kann 0 sein), `cell` Zielzelle (immer gesetzt), `value` Waffenslot, `id` Waffe, `projectile` (kann 0 sein) | Nach Abschluss des Schusses | Objekt + Waffe | Vor dem Schuss → Anzahl der Einträge im Schussplan. Der Ergebnisbereich enthält ein `ProjectileSpec`-Array ([RFC 9](0001-wasm-extension-modules.md#9-example-projectile-trajectories)). | v1 |
| 100006 | `SpawnFire` | `other` erzeugte Flugzeuge, `value` Waffenplatz, `projectile`. Ziel in `cell` oder der `Target`-Eigenschaft des erzeugten Flugzeugs | Nach ausgelösten Flugzeugbränden | Objekt | — | später |
| 100007 | `HitTarget` | `other` target, `value` damage, `id` weapon, `projectile` | Auf Schütze nach Schadensersatz | Objekt + Waffe | — | später |
| 100008 | `TargetChanged` | `other` neues Ziel (0, wenn gelöscht) | Nach dem Festlegen oder Löschen des Ziels | Objekt | Bevor das Ziel während der Drehung des Objekts festgelegt wird. Paralleles spekulatives Targeting löst kein Ereignis aus → ausgewählte Zielreferenz (0 für keine). Ein nicht angreifbares Ziel greift auf das native Ergebnis zurück. Verwenden Sie `find` für Kandidaten. | später |
| 100009 | `ProjectileIncoming` | `projectile`, `other` Feuerer (kann 0 sein) | Nach Projektilaufnahme | Objekt | — | später |
| 100010 | `Detonated` | `projectile` (bei Lieferung bereits verschwunden), `cell`, `other` Quelle (kann 0 sein), `id` Gefechtskopf, `x`, `y`, `z` Detonationsposition in Leptonen | Nach der Detonation | Objekt + Waffe | — | später |
| 100011 | `Birth` | `other` Produzent (kann 0 sein), `value` Produktionszeit (−1 für keine) | Nach der Objektplatzierung (Produktion, Verstärkung, Spawnen) | Objekt | — | v1 |
| 100012 | `TransportEntered` | Auf Beifahrer (`subject`). `other` Transport oder Gebäude, `value` besetzter Raum, `value2` 1 Garnison / 0 Transportpassagier | Nach Abschluss der Eingabe | Objekt | — | v1 |
| 100013 | `TransportExited` | Als `TransportEntered` | Nach Abschluss des Beendens | Objekt | — | v1 |
| 100014 | `PassengerAdded` | Beim Transport oder Bauen (`subject`). `other` Passagier, `value` besetzter Raum, `value2` Garnisonsflagge | Als `TransportEntered` | Objekt | — | v1 |
| 100015 | `PassengerRemoved` | Als `PassengerAdded` | Als `TransportExited` | Objekt | — | v1 |
| 100016 | `Commanded` | Am Gerät (`subject`). `value` Befehl (`Command`), `other` Zielobjekt (kann 0 sein), `cell` Zielzelle (kann 0 sein), `value2` Befehlsserie, die von Einheiten geteilt wird, die mit einem Klick denselben Befehl erhalten | Nachdem die Simulation einen Spieler- oder KI-Befehl für das gebundene Objekt ausgeführt hat | Objekt | — | später |
| 100017 | `Crushed` | `other` Brecher, `x`, `y`, `z` Position in Leptonen | Nach dem Zerkleinern | Objekt | — | später |
| 100018 | `HouseTransfer` | `house` neues Haus, `value` 1 für Gedankenkontrolle | Vor der Übertragung, die erneut überprüft | Objekt | — | später |
| 100019 | `HouseTransferred` | `house` altes Haus, `value` 1 für Gedankenkontrolle | Nach der Übertragung | Objekt | — | v1 |
| 100020 | `ModifierStart` | `modifier`, `value` Eigenschafts-ID, `other` Quelle (kann 0 sein) | Nach dem Hinzufügen des Modifikators | Modifikatorziel | — | v1 |
| 100021 | `ModifierExpire` | `modifier` (liest sich nach Lieferung als verschwunden), `value` Eigenschafts-ID | Nach Ablauf oder Entfernung | Modifikatorziel | — | v1 |
| 100022 | `ModifierStacks` | `modifier`, `value` Anzahl der Modifikatoren der Gruppe 0 des Subjekts mit demselben Ursprung und derselben Eigenschaft | Nach dem Hinzufügen eines Modifikators der Gruppe 0, wenn diese Zahl 1 | überschreitet Modifikatorziel | — | v1 |
| 100023 | `Timer` | `value` Bild des letzten Schusses | Alle `interval` Frames | Global | — | v1 |
| 100024 | `SuperWeaponLaunched` | `id` Superwaffentyp, `house`, `cell` Ziel | Nach dem Start der Superwaffe | Global | — | v1 |
| 100025 | `ProductionCancelled` | `house`, `id` Typ, `value` Credits zurückerstattet | Nachdem der Spieler oder die KI den Eintrag in die Produktionswarteschlange abgebrochen hat | Geben Sie | ein — | später |

### 4.4 Neue Wahlereignisse

Alle sind `v1` ohne Entscheidungsform. Siehe [RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions) für Abtastintervalle, Relay-Serverung und Triggerflanken. Standardmäßig vergleicht `op` den Messwert mit `EventDef.value`. `value` des Datensatzes ist der tatsächliche Messwert. Hausereignisse sind global und auf `house` festgelegt. Objektereignisse gesetzt `subject`.

| # | Ereignis | Lesen |
| --- | --- | --- |
| 100026 | `PropertyPoll` | `EventDef.id` ist eine Eigenschafts-ID. `op`, `value` und `interval` geben Vergleich, Schwellenwert und Intervall an. Akzeptiert für ein gebundenes Objekt nur `Health`, `HealthPercent`, `Ammo`, `PassengerCount`, `TransportSpaceLeft`, `Storage`, `Mission`, `Moving` und `LandType`. `Money` liest das Haus des Triggers (globales Ereignis). Andere Eigenschaften bei der Erstellung ablehnen. Das SDK-Feld `reading` lautet `EventRecord.value`. |
| 100027 | `HousePowerPoll` | Leistungsabgabe minus Verbrauch |
| 100028 | `ModifierCountPoll` | Anzahl der Modifikatoren für das Thema in der Gruppe `id` vom Ursprung dieses Moduls |
| 100029 | `DistancePoll` | Abstand zu einer Zelle in Leptonen. `EventDef.value` ist eine Zell- oder Wegpunktreferenz. `op` vergleicht die Entfernung mit `id` (Leptonen). |
| 100030 | `VariablePoll` | Variable `id`, liest je nach Deklaration das Subjekt, das Haus des Triggers oder den globalen Gültigkeitsbereich. Durch Schreiben der Variablen wird der Timer zurückgesetzt. |

### 4.5 Nur-Entscheidungsereignisse

Erfordern einen Trigger mit einem Entscheidungshandler. Diese Ereignisse haben keine ausgelieferte Form.

| # | Ereignis | Felder | Entscheidungspunkt | Bindung | Ergebnisslot | Stufe |
| --- | --- | --- | --- | --- | --- | --- |
| 100031 | `ProductionAllowed` | `house`, `id` Typ | Einmal pro Rahmen für jedes Haus und jeden gebundenen Typ in einem festen Schritt. Seitenleiste und KI lesen das zwischengespeicherte Ergebnis. | Geben Sie | ein 1 erlauben, 0 nicht zulassen | Vorschau |
| 100032 | `ProductionQueued` | `house`, `id` Typ, `subject` 0 | Wenn der Spieler oder die KI den Typ zur Produktionswarteschlange hinzufügt, ausgenommen fortgesetzte oder erzwungene erneute Warteschlangen. Bei der Ablehnung eines Computerhauses lässt die Engine es erneut wählen | Geben Sie | ein 1 erlauben, 0 ablehnen. Bei einer Ablehnung bleibt der Gegenstand aus der Warteschlange und es werden keine Credits ausgegeben. | v1 |
| 100033 | `Defeat` | `house` | Wenn der Defeat-Check des Motors dabei ist, dieses Haus zu besiegen. `EndFor` und Originalgewinn-/-verlustaktionen umgehen die Prüfung. | Global | 1 Niederlage, 0 Veto gegen diese Prüfung und erneute Frage bei der nächsten Prüfung | v1 |
| 100034 | `CommandAllowed` | `subject`, `value` Befehl (`Command`), `other` Zielobjekt, `cell` Zielzelle | Bei der Simulation führt jeder Spieler- oder KI-Befehl einen gebundenen Gegenstand aus. Cursorvorschauen erhöhen es nicht. | Objekt | 1 erlauben, 0 ablehnen | Vorschau |
| 100035 | `Launch` | `projectile`, `subject` Schütze, `other` Ziel, `cell` Zielzelle | Einmal, wenn jedes Projektil eines gebundenen Typs abgefeuert wird | Objekt + Waffe | Größe von `PathSpec` in Bytes (32 + 24 × Punktanzahl). Der Ergebnisbereich enthält ein `PathSpec`. | später |
| 100036 | `ProjectileFrame` | `projectile`, `value` verstrichene Flugframes | Jedes Bild, während das Triebwerk die Projektile in der Befehl des Triebwerks vorantreibt, nach der Zielauflösung und der Bildverschmelzung, bevor die Kandidatenposition berechnet wird, einmal pro gebundenem Projektil, das dieses Bild bewegt | Projektiltyp | Unbenutzt. Der Ergebnisbereich enthält ein `ProjectileStep`. `handled` von 0 nutzt native Weiterentwicklung. | später |
| 100039 | `DamageIncoming` | `subject`, `other` Quelle (kann 0 sein), `id` Gefechtskopf, `value` signierter eingehender Schaden, `value2` `previous` durch Falloff geführt, die Verse der Panzerung im `EventDef.id` des Abzugs (−1 für das Subjekt) und die Kappe mit dem Zeichen von `previous`. Wenn Bit 0 von `EventDef.value` gesetzt ist, wird ein positiver Wert zunächst durch das Produkt der Rüstungsmultiplikatoren des Subjekts geteilt und in Richtung Null gekürzt. `x`, `y`, `z` Subjektposition in Leptonen | Eintrag für Techno-Schadensempfang, nach Infanterieanfällig, dem Parasitenpräfix und dem eigenen Schild des Motors, vor Todesverhütung, Subjektpanzerung und dem Minimum von 1. Es wird nicht nach null eingehendem Schaden, Ignorier-Verteidigungstreffern, psychedelischen oder temporalen Sprengköpfen oder Treffern gefragt, die Immunität, Eiserner Vorhang oder Loyalität ablehnen würden. Null Verse gegen die Rüstung des Subjekts verhindern die Anfrage nicht. | Objekt | Eingehender Schaden setzt sich im natürlichen Fluss fort. Es muss 0 sein oder das Vorzeichen `previous` haben, sonst bleibt das vorherige Ergebnis bestehen. Berechnen Sie `value2` aus dem `previous` jedes Links neu. Ein Ergebnis von 0 unterdrückt das Minimum von 1. | Vorschau |

### 4.6 Arten von Clientsereignissen

Lieferung in Render-Frame-Batches an `client_on_events` (`ClientEventRecord`). Alle sind `v1` (Phase 2).

| Freundlich | Felder | Wann | Zustand |
| --- | --- | --- | --- |
| `Click` | `ref` Knoten, `value` nullbasierte `List` Zeile oder `CameoGrid` Elementindex, −1 für andere Knoten | Klicken Sie auf Knoten. Der Klick erreicht die Karte nicht. | Knoten `Clickable` ist 1 |
| `Hover` | `ref` Knoten, `value` 1 Eintreten / 0 Verlassen | Der Cursor betritt oder verlässt den Knoten | Knoten `Hoverable` ist 1 |
| `Hotkey` | `id` Hotkey-ID | Registrierter Hotkey gedrückt | Registriert bei lokaler Aktion `RegisterHotkey` (5.4). Ein an dieselbe Taste gebundener Spiel-Hotkey hat Vorrang und wird alleine ausgeführt. |
| `Dismiss` | `ref` Knoten | Maus außerhalb des Knotens gedrückt oder Esc gedrückt | Knoten sichtbar und `Dismissable` ist 1 |
| `MapClick` | `ref` Zelle, `value` 0 links / 1 rechts | Kartenklick, ausgenommen Klicks, die `Click` oder `Dismiss` | generiert haben Stets. Wenn der Cursor `CaptureMapClick` 1 ist, erreicht der Klick das Spiel nicht. |
| `SelectionChanged` | — | Lokale Auswahländerungen. Lesen Sie mit `client_find` und einer `Selected=1`-Klausel. | Immer |
| `Notify` | `source`, `id` notification ID, `data`, `data_len` | An dieses Gerät gerichtete Benachrichtigung kommt an ([RFC 10](0001-wasm-extension-modules.md#10-client-modules)) | Immer |

## 5. Aktionsarten <a id="5-action-kinds"></a>

<a id="51-using-actions"></a>
### 5.1 Aktionen verwenden

Siehe [RFC 5](0001-wasm-extension-modules.md#5-execution-model), [RFC 6b](0001-wasm-extension-modules.md#6b-actions) und [RFC 2](0001-wasm-extension-modules.md#2-module-sources-mods-and-maps).

```rust
enum ActionTarget { Subject = 0, Other = 1, TagHolder = 2, Projectile = 3, House = 4, Cell = 5 }   // Trigger targets default to Subject
```

- Bei Triggern ist das Ziel ein `ActionTarget`. Das Ereignis liefert `other` und die Engine ignoriert `ActionParams.other`. Direktaufrufe nehmen eine Zielreferenz an und verwenden `ActionParams.other` für das zweite Objekt (Quelle, Passagier, Team, Auslöser oder Tag).
- In der Spalte „Ziel“ akzeptiert *object* `Subject`, `Other` oder einen Objektwert `TagHolder` (ein Objekthandle in direkten Aufrufen). *Cell* akzeptiert `Cell` oder die Zelle eines Objektziels, einschließlich `Projectile` (eine Zelle, einen Wegpunkt oder eine Objektreferenz in direkten Aufrufen). `House` wählt ein Haus aus. Ein Strich bedeutet kein Ziel. Nicht aufgeführte Zieltypen sind ungültige Argumente.
- *live* markiert Originalaktionen, die auf den Tag-Inhaber wirken. Ihr Standard-Triggerziel ist `TagHolder`.
- Wenn Ares aktiviert ist, gelangen Originalaktionen zuerst in den Ares-Zweig. Sofern nicht anders angegeben, sind diese Aktionen `v1` und verwenden `native` RNG, wenn native Logik ausgeführt wird.

### 5.2 Originalaktionen 0..145

Parameter sind Felder von `ActionParams`. Wenn Bestandsaktionen einen Wegpunkt annehmen, akzeptiert die API eine Zell- oder Wegpunktreferenz in `cell`.

Siehe [section 9](#9-version-1-inventory) für Version 1-Stufen.

| # | API-Name | Ziel | Parameter | Notizen |
| --- | --- | --- | --- | --- |
| 0 | — | — | — | Keine Operation |
| 1 | `DeclareWinner` | — | `text` Land | Beeinflusst den Spieler unabhängig vom Triggerhaus |
| 2 | `DeclareLoser` | — | `text` country |  |
| 3 | `BeginProduction` | `House` | — |  |
| 4 | `CreateTeam` | `House` | `id` Teamtyp | Unterliegt dem Teamlimit. Haus 0 nutzt das Haus des Teamtyps. Gibt ein Team-Handle oder 0 zurück. Nur Trigger-Aufrufe fügen den Platzierungsbereich des Originalobjekts hinzu |
| 5 | `DestroyTeams` | — | `id` TeamType |  |
| 6 | `AllToHunt` | `House` | — |  |
| 7 | `Reinforce` | — | `id` Teamtyp | Verwendet den TeamType-eigenen Wegpunkt |
| 8 | `DropZoneFlare` | Cell | — |  |
| 9 | `FireSale` | `House` | — |  |
| 10 | `PlayMovie` | — | `value` Filmnummer | Für jeden Spieler |
| 11 | `ShowText` | — | `text` CSF entry name |  |
| 12 | `DestroyTrigger` | — | `other` Trigger oder `text` Trigger-ID | Verschiebt das Entfernen der laufenden Instanz, wie in `trigger_remove` |
| 13 | `BeginAutocreate` | `House` | — |  |
| 14 | `ChangeHouse` | Objekt (*live*) | `house` neuer Besitzer | Identisch mit `SetOwner` |
| 15 | `AllowWin` | — | — | Nur Flag (Bit 1 von `TriggerDef.flags`), ohne Ausführungszweig |
| 16 | `RevealAll` | — | — |  |
| 17 | `RevealAround` | Cell | — |  |
| 18 | `RevealZone` | Cell | — |  |
| 19 | `PlaySound` | — | `id` sound |  |
| 20 | `PlayTheme` | — | `text` theme |  |
| 21 | `PlaySpeech` | — | `text` EVA name |  |
| 22 | `ForceTrigger` | — | `other` Trigger oder `text` Trigger-ID | Brände ohne Akteur und mit einer Nullzelle |
| 23 | `TimerStart` | — | — |  |
| 24 | `TimerStop` | — | — |  |
| 25 | `TimerExtend` | — | `value` seconds |  |
| 26 | `TimerShorten` | — | `value` seconds |  |
| 27 | `TimerSet` | — | `value` seconds |  |
| 28 | `SetGlobal` | — | `value` 0..49 | Außerhalb des gültigen Bereichs ist ein ungültiges Argument, wie in `var_set` |
| 29 | `ClearGlobal` | — | `value` 0..49 |  |
| 30 | `AutoBaseBuilding` | `House` | `value` on/off |  |
| 31 | `GrowShroud` | — | — |  |
| 32 | `DestroyObject` | Objekt (*live*) | — | Es gelten die Überlebensregeln von Ares, wie in `Kill` |
| 33 | `OneTimeSuperWeapon` | `House` | `id` superweapon type |  |
| 34 | `RepeatingSuperWeapon` | `House` | `id` superweapon type |  |
| 35 | `PreferredTarget` | `House` | `value` |  |
| 36 | `AllChangeHouse` | `House` | `house` new owner |  |
| 37 | `MakeAlly` | `House` | `house` anderes Haus | Bidirektional |
| 38 | `MakeEnemy` | `House` | `house` anderes Haus | Bidirektional |
| 39 | — | — | — | Nicht verfügbar |
| 40 | `SetVisibleMapArea` | Cell (top left) | `value` width, `value2` height |  |
| 41 | `PlayAnimAt` | Zelle | `id` Animation | Ares `MakeInfantry=` Eigentumsregeln |
| 42 | `DetonateWeaponAt` | Zelle | `id` Waffe | Identisch mit `DetonateWeapon` ohne Quelle |
| 43 | `PlayVoxelAnimAt` | Cell | `id` voxel animation |  |
| 44 | `IonStormStart` | — | `value` Dauer | `Refused` wenn ein Sturm im Gange ist |
| 45 | `IonStormStop` | — | — | `Refused` wenn kein Sturm im Gange ist |
| 46 | `LockInput` | — | — |  |
| 47 | `UnlockInput` | — | — |  |
| 48 | `CenterCamera` | Zelle | `value` Geschwindigkeit | Die Kamera jedes Spielers. Siehe 5.4 für das Clientsformular |
| 49 | — | — | — | Vergrößern, nicht verfügbar |
| 50 | — | — | — | Verkleinern, nicht verfügbar |
| 51 | `Reshroud` | `House` | — |  |
| 52 | `SpotlightBehavior` | Object (*live*, building) | `value` |  |
| 53 | `EnableTrigger` | — | `other` Trigger oder `text` Trigger-ID | Überprüft den Schwierigkeitsgrad und setzt den Timer zurück, wie beim Schreiben von `Enabled` |
| 54 | `DisableTrigger` | — | `other` trigger or `text` trigger ID |  |
| 55 | `RadarEvent` | Cell | `value` `RadarEventType` |  |
| 56 | `SetLocal` | — | `value` 0..99 |  |
| 57 | `ClearLocal` | — | `value` 0..99 |  |
| 58 | `MeteorShower` | Cell | `value` intensity |  |
| 59 | `ReduceOre` | Cell | — |  |
| 60 | `SellBuilding` | Object (*live*, building) | — |  |
| 61 | `TurnOffBuilding` | Objekt (*leben*, bauen) | — | Identisch mit dem Schreiben von 0 an `Online` |
| 62 | `TurnOnBuilding` | Object (*live*, building) | — |  |
| 63 | `DamageBridgeAt` | Cell | — |  |
| 64 | `LightFlashSmall` | Zelle | — | Blitz für einen 50-Schaden-Treffer |
| 65 | `LightFlashMedium` | Zelle | — | 100 Schaden |
| 66 | `LightFlashLarge` | Zelle | — | 300 Schaden |
| 67 | `AnnounceWin` | — | — |  |
| 68 | `AnnounceLose` | — | — |  |
| 69 | `EndScenario` | — | — |  |
| 70 | `DestroyTag` | — | `other` Tag oder `text` Tag-ID | Stoppt die bereits laufende Zustellung |
| 71 | `SetAmbientStep` | — | `value` |  |
| 72 | `SetAmbientRate` | — | `value` |  |
| 73 | `SetAmbientLight` | — | `value` |  |
| 74 | `AiTriggersOn` | `House` | — | Identisch mit dem Schreiben von `AiTriggersActive` |
| 75 | `AiTriggersOff` | `House` | — |  |
| 76 | `RatioAiTriggers` | `House` | `value` |  |
| 77 | `RatioAircraft` | `House` | `value` |  |
| 78 | `RatioInfantry` | `House` | `value` |  |
| 79 | `RatioUnits` | `House` | `value` |  |
| 80 | `ReinforceAt` | Cell | `id` TeamType |  |
| 81 | `WakeUp` | Objekt (*live*) | — | Schaltet schlafende oder harmlose Objekte auf Guard um |
| 82 | `WakeSleepers` | `House` | — | Weckt schlafende Objekte außerhalb dieses Hauses |
| 83 | `WakeHarmless` | `House` | — | Weckt harmlose Gegenstände, die zu diesem Haus gehören |
| 84 | `WakeGroup` | — | `value` group |  |
| 85 | `VeinGrowth` | — | `value` |  |
| 86 | `OreGrowth` | — | `value` |  |
| 87 | `IceGrowth` | — | `value` |  |
| 88 | `CreateParticleSystem` | Cell | `id` particle system |  |
| 89 | `RemoveParticleSystems` | Cell | — |  |
| 90 | `LightningStrike` | Cell | — |  |
| 91 | `GoBerserk` | Object (*live*, infantry) | — |  |
| 92 | `FirestormOn` | `House` | — | `Unsupported` wenn Ares deaktiviert ist |
| 93 | `FirestormOff` | `House` | — | Wie oben |
| 94 | `IonCannonStrike` | Cell | — |  |
| 95 | `NukeStrike` | Cell | — |  |
| 96 | `ChemStrike` | Cell | — |  |
| 97 | `ToggleTrainCargo` | — | — |  |
| 98 | `PlaySoundAtRandomWaypoint` | — | `id` Ton | Ares-Variante, nativer RNG |
| 99 | `PlaySoundAt` | Zelle | `id` Ton | Spielt im Zellzentrum |
| 100 | `PlayRadarMovie` | — | `value` movie |  |
| 101 | `ReshroudAt` | Cell | — |  |
| 102 | `LightningStormStrike` | Zelle | — | Verwendet das Triggerhaus |
| 103 | `TimerText` | — | `text` CSF entry name |  |
| 104 | `FlashTeam` | — | `id` TeamType or `other` team, `value` frames |  |
| 105 | `TalkBubble` | — | `other` team (may be 0), `value` frames |  |
| 106 | `SetTechLevel` | — | `id` Typ, `value` Ebene | Siehe auch 7.7 |
| 107 | `ReinforceByChrono` | Cell | `id` TeamType |  |
| 108 | `CreateCrate` | Zelle | `value` Art (20 für zufällig) | Zufällige Auswahl verwendet natives RNG |
| 109 | `IronCurtainAt` | Cell | — |  |
| 110 | `PauseGame` | — | `value` duration |  |
| 111 | `EvictOccupants` | Object (*live*, building) | — |  |
| 112 | `JumpCamera` | Cell | — |  |
| 113 | `Cheer` | `House` | — |  |
| 114 | `SetSidebarTab` | — | `value` 0..3 |  |
| 115 | `FlashCameo` | — | `id` type, `value` duration |  |
| 116 | `StopSoundsAt` | Cell | — |  |
| 117 | `PlayRadarMovieAndPause` | — | `value` movie |  |
| 118 | `ClearSmudges` | — | — |  |
| 119 | `DestroyAll` | `House` | — |  |
| 120 | `DestroyAllBuildings` | `House` | — |  |
| 121 | `DestroyAllLandUnits` | `House` | — |  |
| 122 | `DestroyAllNavalUnits` | `House` | — |  |
| 123 | `MindControlBase` | `House` | `house` controlled house |  |
| 124 | `RestoreMindControlledBase` | `House` | `house` controlled house |  |
| 125 | `CreateBuildingAt` | Zelle | `id` Gebäudetyp | zurück |
| 126 | `RestoreStartingTechnos` | `House` | — |  |
| 127 | `ChronoScreenEffect` | — | `value` duration |  |
| 128 | `TeleportAll` | `House` | `cell` destination |  |
| 129 | `SuperWeaponSetCharge` | `House` | `id` Superwaffentyp, `value` Prozentsatz | Identisch mit dem Schreiben von `ChargePercent` |
| 130 | `RestoreStartingBuildings` | `House` | — |  |
| 131 | `FlashBuildings` | `House` | `id` type, `value` duration |  |
| 132 | `SuperWeaponSetRecharge` | `House` | `id` superweapon type, `value` frames |  |
| 133 | `SuperWeaponResetRecharge` | `House` | `id` superweapon type |  |
| 134 | `SuperWeaponReset` | `House` | `id` superweapon type |  |
| 135 | `SetPreferredTargetCell` | `House` | `cell` |  |
| 136 | `ClearPreferredTargetCell` | `House` | — |  |
| 137 | `SetAlternateBase` | `House` | `cell` |  |
| 138 | `ClearAlternateBase` | `House` | — |  |
| 139 | `RadarBlackout` | `House` | `value` frames |  |
| 140 | `SetDefensiveTargetCell` | `House` | `cell` |  |
| 141 | `ClearDefensiveTargetCell` | `House` | — |  |
| 142 | `RetintRed` | — | `value` |  |
| 143 | `RetintGreen` | — | `value` |  |
| 144 | `RetintBlue` | — | `value` |  |
| 145 | `HomeCamera` | — | — |  |

Ares-Aktionen geben `Unsupported` zurück, wenn Ares deaktiviert ist.

| # | API-Name | Ziel | Parameter |
| --- | --- | --- | --- |
| 146 | `AddAuxPower` | `House` | `value` Leistung |
| 147 | `KillDrivers` | `House` | — |
| 148 | `SetEvaVoice` | — | `value` |
| 149 | `SetGroup` | Objekt | `value` Gruppe |

### 5.3 Atomare Aktionen <a id="53-atomic-actions"></a>

Nummern dienen der Identität und werden nur angehängt. 100041 ist reserviert (`ApplyEffect`). Nur-Code-Aktionen übergeben Daten variabler Länge über `action`. Aktionen, die nicht als Rückgabe eines Handles dokumentiert sind, geben den Wert 0 an, und der Status wird durch denselben Aufruf zurückgegeben. In Version 1 gelten `Modify` und `RemoveModifiers` nur für Objekte.

| # | Name | Ziel | Parameter | Wirkung und Ergebnis ungleich Null | RNG | Stufe |
| --- | --- | --- | --- | --- | --- | --- |
| 100000 | `FireWeapon` | Objekt (Schütze) | `id` weapon, or −1 to use slot `value` (default 0, primary). Aim at `cell`, then `other`, then the current target in that order. No target gives `Gone` | Wird ausgelöst oder gibt `Refused` zurück, wenn es jetzt nicht ausgelöst werden kann | einheimisch | v1 |
| 100001 | `LaunchSuperWeapon` | `House` | `id` Superwaffentyp, `cell` (erforderlich, Auslassung ist ein ungültiges Argument) | Startet die Superwaffe dieses Hauses | einheimisch | v1 |
| 100002 | `SpawnAnim` | Zelle | `id` Animation | Erstellt eine Animation | einheimisch | v1 |
| 100003 | `AttachAnim` | Objekt | `id` Animation, `value2` Frames (negativ bedeutet, bis entfernt) | Hängt die Animation an das Objekt | an einheimisch | später |
| 100004 | `Remove` | Objekt | — | Entfernt ohne Todes-, Überlebens- oder Tötungsgutschrift | keine | v1 |
| 100005 | `Kill` | Objekt | `other` optionale Quelle | Tötet über den Schadenspfad mit Schaden in Höhe der aktuellen Gesundheit und ignoriert die Verteidigung. Führt Todesanimationen und Überlebenslogik aus und nennt dabei die Quelle | einheimisch | v1 |
| 100006 | `Damage` | Objekt | `id` Sprengkopf, `value` Schaden, `other` optionale Quelle | Wendet Sprengkopf- und Panzerungsregeln mit Tötungs- und Erfahrungspunkte an | einheimisch | v1 |
| 100007 | `Heal` | Objekt | `value` Gesundheitspunkte | Stellt Gesundheit wieder her, ohne Tötungsguthaben | keine | v1 |
| 100008 | `CreateObject` | Zellen- oder Fabrikgebäude | `id` Typ, `house` Besitzer, `arg` erste Mission (`Mission`, 255 für Standard). Kopieren Sie das Tag von `other`, wenn es ungleich Null ist | Gibt bei Erfolg das neue Objekt zurück. In einer Fabrik öffnet sich die Tür und die Einheit geht zum Sammelpunkt hinaus und wartet, falls sie blockiert wird. Eine inkompatible Fabrik oder eine besetzte Zielzelle ergibt (0, abgelehnt) | einheimisch | v1 |
| 100009 | `SetMission` | Objekt | `arg` Mission, `cell` oder `other` Missionsziel | Stellt eine Mission wie einen Spielerbefehl in die Warteschlange. `Move` mit einer Zelle bewegt sich dorthin | keine | v1 |
| 100010 | `Teleport` | Objekt | `cell` Ziel, `arg` Richtlinie für besetzte Zellen (`Blocked`) | Chronoshift-Uhrwerk. `Nearby` wählt eine nahe gelegene Zelle, `Fail` lehnt ab | einheimisch | v1 |
| 100011 | `ClearTarget` | Objekt | — | Löscht das aktuelle Ziel | keine | v1 |
| 100012 | `ClearDisguise` | Objekt | — | Entfernt die Verkleidung eines Spions oder eines Mirage-Panzers | keine | v1 |
| 100013 | `ClearMindControl` | Objekt | — | Gibt die Gedankenkontrolle frei und stellt den ursprünglichen Besitzer wieder her | keine | v1 |
| 100014 | `AddExperience` | Objekt | `value` Erfahrungspunkte | Fügt Erfahrung hinzu | keine | v1 |
| 100015 | `AddMoney` | `House` | `value` Betrag (kann negativ sein) | Passt Geld an | keine | v1 |
| 100016 | `AllowType` | `House` | `id` Typ, `value` 1 zum Erlauben oder 0 zum Verbieten | Aktualisiert die erstellbare Liste | keine | v1 |
| 100017 | `SetOwner` | Objekt | `house` neuer Besitzer | Überträgt das Eigentum, wie beim Schreiben von `Owner` | keine | v1 |
| 100018 | `AddAmmo` | Objekt | `value` Munition | Fügt Munition hinzu | keine | v1 |
| 100019 | `AddPassenger` | Objekt (Transport) | `other` Passagier | Steigt in den Passagier ein | einheimisch | v1 |
| 100020 | `RemovePassenger` | Objekt (Transport) | `other` Passagier | Entlädt den Passagier | einheimisch | später |
| 100021 | `SetProperty` | Objekt, `House` oder Zelle | `id` Eigenschaft, `value` neuer Wert | Schreibt eine beschreibbare Eigenschaft, wie in `set` | keine | v1 |
| 100022 | `Modify` | Objekt oder `House` | `id` Eigenschaft, `arg` Operation (`ModifierOp`), `arg2` Gruppe, `value` Operand, `value2` Frames, `other` optionale Quelle | Fügt einen Modifikator hinzu und gibt ihn zurück, wie in `modify` | keine | v1 |
| 100023 | `RemoveModifiers` | Objekt oder `House` | `arg2` Gruppe, beschränkt auf Eigenschaft `id`, sofern nicht −1 | Entfernt die Modifikatoren dieses Modulursprungs in der Gruppe | keine | v1 |
| 100024 | `SetVar` | Objekt, `House` oder – | `id` Variable, `value` neuer Wert | Schreibt wie in `var_set`. Der Objektbereich verwendet das Zielobjekt. Der Hausbereich verwendet das Ziel `House` (0 wird wie bei `ActionParams.house` aufgelöst). Der globale Bereich ignoriert das Ziel | keine | v1 |
| 100025 | `DetonateWeapon` | Zelle | `id` Waffe, `other` optionale Quelle | Detoniert die Waffe in der Zellenmitte, ohne ein Projektil zu erzeugen | einheimisch | v1 |
| 100026 | `DetonateWarhead` | Zelle | `id` Sprengkopf, `value` Schaden, `other` optionale Quelle | Verursacht Flächenschaden durch Sprengköpfe | einheimisch | v1 |
| 100027 | `CreateProjectile` | Objekt oder Zelle (Ursprung) | `extra` eine `ProjectileSpec`, `other` Quelle für Tötungs- und Erfahrungspunkte (kann 0 sein) | Erstellt ein Projektil und gibt es an der durch `origin` angegebenen Position zurück, oder 0 bei Fehler. Nur Code | einheimisch | später |
| 100028 | `DetonateProjectile` | `Projectile` | — | Detoniert sofort | einheimisch | später |
| 100029 | `RemoveProjectile` | `Projectile` | — | Entfernt ohne zu explodieren | keine | später |
| 100030 | `EndFor` | `House` | `arg` Ergebnis (`Outcome`) | Lässt dieses Haus gewinnen oder verlieren | keine | v1 |
| 100031 | `SetScore` | `House` | `value` Partitur | Legt die Punktzahl fest | keine | v1 |
| 100032 | `AddScore` | `House` | `value` Partitur | Fügt der Partitur hinzu | keine | v1 |
| 100033 | `Log` | — | `text` | Schreibt eine Zeile in das In-Game-Protokoll | keine | v1 |
| 100034 | `Convert` | Objekt | `id` Typ, `value2` Frames (0 für dauerhaft, positiv, um bei Ablauf wiederherzustellen) | Ändert den Typ mithilfe der Ares-Konvertierungsregeln. Gegenseitig ausschließend mit Teleportation und Zwangsbewegung | einheimisch | v1 |
| 100035 | `Push` | Objekt | `cell` Richtungsziel, `value` Kraft | Schiebt oder schleudert das Objekt zusätzlich zu seiner Bewegung. Sich gegenseitig ausschließend mit Konvertierung und Teleportation | einheimisch | später |
| 100036 | `Module` | Irgendein | `id` Versandschlüssel | Stellt eine Modulaktion für die Modulphase in die Warteschlange. INI-Schreibweise ist `Action=Wasm:name` in benannten Abschnitten, Aktion 100036 in Karten | keine | v1 |
| 100037 | `CreateTeamUnlimited` | `House` | `id` Teamtyp | Startet ein Team und gibt es zurück, ohne Max zu überprüfen, wie Skriptaktion 18 | einheimisch | später |
| 100038 | `DisbandTeam` | — | `other` Team | Zerstört das Team, zeichnet das Ergebnis des KI-Auslösers auf und gibt seine Mitglieder frei | keine | später |
| 100039 | `AddTeamMember` | Objekt | `other` Team | Tritt einem Team bei, das einer Zulassungskontrolle unterliegt | keine | später |
| 100040 | `RemoveTeamMember` | Objekt | — | Verlässt das aktuelle Team | keine | später |

### 5.4 Arten von Client-Aktionen

Mit `client_action(kind, target, params, len)` ausführen. Betrifft nur den lokalen Computer und verwendet `ActionParams`. Alle sind `v1` (Phase 2), außer `HomeCamera`, das `later` ist.

| Name | Ziel | Parameter | Wirkung |
| --- | --- | --- | --- |
| `PlaySound` | Zelle oder 0 | `id` Ton | Spielt lokal. Ziel 0 deaktiviert den Positionston |
| `PlaySpeech` | — | `text` EVA-Name | Spielt eine lokale EVA-Rede ab |
| `CenterCamera` | Zelle | `value` Geschwindigkeit | Bewegt die lokale Kamera wie in Aktion 48 |
| `JumpCamera` | Zelle | — | `Camera.jumpTo(cell)` springt zur lokalen Kamera. Die Kartenaktion 112 behält ihren ursprünglichen Lieferumfang |
| `HomeCamera` | — | — | Identisch mit Aktion 145 |
| `Select` | — | `extra` Array von Objekthandles, `value` 1 zum Anhängen | Wählt lokal aus und akzeptiert nur Objekte, die dieser Spieler auswählen kann |
| `FlashObject` | Objekt | `value` Rahmen | Flasht das Objekt lokal |
| `ShowMessage` | — | `text` Name oder Literal des CSF-Eintrags, `value` Farbe | an |
| `RegisterHotkey` | — | `text` hotkey name, `extra` default key chord as text, e.g. `Ctrl+Alt+K`, with modifiers and key name separated by `+` | Registriert den Hotkey. Holen Sie sich seine ID mit `client_lookup(Hotkey, name)`. Wenn ein Spiel-Hotkey bereits den Standardakkord verwendet, ist die Registrierung ohne Bindung des Akkords erfolgreich und gibt `Refused` zurück. Spiel-Hotkeys haben Priorität |

## 6. KI-Teams <a id="6-ai-teams"></a>

Siehe [RFC 6d](0001-wasm-extension-modules.md#6d-ai). Zu den Teamaktionen gehören 4, 5, 7, 80 und 107 in 5.2 und die Teamaktionen in 5.3. Der Teamstatus wird durch Eigenschaften (7.9) offengelegt.

### 6.1 Definitionen

Siehe [RFC 6d](0001-wasm-extension-modules.md#6d-ai) für die Lese- und Schreibebenen des AI-Dokuments. Verwenden Sie zur Laufzeit die von `lookup(TeamType, name)`, `lookup(ScriptType, name)` und `lookup(AiTrigger, name)` zurückgegebenen IDs und die entsprechenden Typreferenzen.

| Abschnitt | Inhalt | Notizen |
| --- | --- | --- |
| `[TaskForces]` und jede Task Force-Sektion | `Name`, `Group` and entries such as `0=count,type` | Bis zu 6 Einträge |
| `[ScriptTypes]` und jeder Skriptabschnitt | `Name` and entries such as `0=action,argument` | Bis zu 50 Einträge. Aktionsnummern finden Sie in 6.2 |
| `[TeamTypes]` und jeder Teamtyp-Abschnitt | `Name`, `Script`, `TaskForce`, `Priority`, `Max`, `Group`, `House`, `VeteranLevel`, `Waypoint`, `TransportWaypoint`, `IsBaseDefense`, `Suicide`, `Aggressive`, `UseTransportOrigin`, `Full`, `Whiner`, `Autocreate`, `AreTeamMembersRecruitable`, `Reinforce`, `AvoidThreats`, `OnTransOnly`, `Recruiter`, `Annoyance`, `GuardSlower`, `TransportsReturnOnUnload`, `MindControlDecision`, `Droppod`, `OnlyTargetHouseEnemy`, `Loadable`, `Tag` | Die Vorgaben stammen vom Reader |
| `[AITriggerTypes]` | 18 Felder pro Zeile, einschließlich Name, Hauptmannschaft, Haus, Zustand, Objekttyp, Anzahl, Vergleich, Start-/Mindest-/Höchstgewicht, Mehrspieler, Seite, Nebenmannschaft und einfache/normale/schwere Flaggen | Schreiben setzt das aktuelle Gewicht auf das Anfangsgewicht zurück |

- Der Leser akzeptiert `Whiner`, aber es hat keine Auswirkung. Es ignoriert `TechLevel`, `Prebuild`, `LooseRecruit` und `IonImmune`. Die AI-Triggerfelder 3, 11 und 13 sind unbenutzt.
- KI-Auslösebedingungen: -1 immer wahr, 0 Feind besitzt N dieses Typs, 1 Dieses Haus besitzt sie, 2 Feindlicher Machtüberschuss unter 100, 3 unter 0, 4 Feindgeld vergleichen, 5 eigener Eiserner Vorhang fast fertig, 6 eigene Chronosphäre fast fertig, 7 ziviles Haus besitzt den Typ. Die Komparatoren 0..5 folgen `Compare` (8.3). Andere Werte stimmen nie überein.
- Laufzeitänderungen an den AI-Triggergewichten sind `later`.

<a id="62-team-script-actions"></a>
### 6.2 Team-Skriptaktionen

Aktionsnummern für Zeilen in `[ScriptTypes]`. Alle sind `v1` als Daten. Die entsprechende Spalte gibt die Operation für ein einzelnes Objekt an.

| # | `ScriptAction` | Parameter | Äquivalent |
| --- | --- | --- | --- |
| 0 | `AttackQuarry` | Zielkategorie (2..11) | `SetMission` (`Hunt`) |
| 1 | `AttackWaypoint` | Wegpunkt | `SetMission` (`Attack`, Zelle) |
| 2 | `GoBerserk` (konventioneller Name) | Kein Vorgang, wird nie abgeschlossen | — |
| 3 | `MoveToWaypoint` | Wegpunkt | `SetMission` (`Move`, Zelle) |
| 4 | `MoveToCell` | Gepackte Zelle (x = arg%128, y = arg/128) | `SetMission` (`Move`, Zelle) |
| 5 | `Guard` | `arg*15` Rahmen | `SetMission` (`Guard`) |
| 6 | `JumpToLine` | Eins-basierte Zeilennummer | Eigentum des Teams `Cursor` |
| 7 | `PlayerWins` | — | `EndFor` |
| 8 | `Unload` | 1, 2, 3 | `RemovePassenger` |
| 9 | `Deploy` | — | — |
| 10 | `FollowFriendlies` | — | — |
| 11 | `DoMission` | Missions-ID | `SetMission` |
| 12 | `SetGlobal` | Index | `SetVar` (globale Variable) |
| 13 | `IdleAnimation` | Animation | — |
| 14 | `LoadOntoTransport` | — | `AddPassenger` |
| 15 | `SpyOnBuildingAtWaypoint` | Wegpunkt | — |
| 16 | `PatrolToWaypoint` | Wegpunkt | `SetMission` (`Patrol`) |
| 17 | `ChangeScript` | ScriptType-Index | Eigentum des Teams `Script` |
| 18 | `ChangeTeam` | TeamType-Index | — |
| 19 | `Panic` | — | — |
| 20 | `ChangeHouse` | Länderindex | `SetOwner` |
| 21 | `Scatter` | — | — |
| 22 | `GoToNearbyShroud` | Außerhalb des Einzelspielermodus abgelehnt | — |
| 23 | `PlayerLoses` | — | `EndFor` |
| 24 | `PlaySpeech` (konventioneller Name) | Geht nur zur nächsten Zeile vor | — |
| 25 | `PlaySound` | SOUNDMD-Index | Originalaktion 19 |
| 26 | `PlayMovie` | Film | Originalaktion 10 |
| 27 | `PlayMusic` | Musikthema | Originalaktion 20 |
| 28 | `ReduceOre` | — | Originalaktion 59 |
| 29 | `BeginProduction` | — | Originalaktion 3 |
| 30 | `FireSale` | — | Originalaktion 9 |
| 31 | `SelfDestruct` | — | `Kill` |
| 32 | `IonStormStart` | Dauer | Originalaktion 44 |
| 33 | `IonStormEnd` | — | Originalaktion 45 |
| 34 | `CenterCamera` | Geschwindigkeit | Originalaktion 48 |
| 35 | `ReshroudMap` | — | Originalaktion 51 |
| 36 | `RevealMap` | — | Originalaktion 16 |
| 37 | `DeleteMembers` | — | `Remove` |
| 38 | `ClearGlobal` | Index | `SetVar` (globale Variable) |
| 39 | `SetLocal` | Index | `SetVar` (lokale Variable) |
| 40 | `ClearLocal` | Index | `SetVar` (lokale Variable) |
| 41 | `Unpanic` | — | — |
| 42 | `ForceFacing` | Gegenüber | — |
| 43 | `WaitUntilFullyLoaded` | — | — |
| 44 | `TruckUnload` | — | `Convert` |
| 45 | `TruckLoad` | — | `Convert` |
| 46 | `AttackEnemyBuilding` | Geben Sie `arg&0xFFFF` ein, Modus `arg>>16` | — |
| 47 | `MoveToEnemyBuilding` | Wie oben | — |
| 48 | `ScoutHouses` | — | — |
| 49 | `RegisterSuccess` | Fördert und kennzeichnet das Team als erfolgreich | Team-Eigenschaft `Succeeded` (schreibgeschützt) |
| 50 | `Flash` | Rahmen | Originalaktion 104 |
| 51 | `PlayAnimation` | Niedrige 16 Bits sind die Animation, hohe 16 Bits die Schleifenanzahl | `SpawnAnim` |
| 52 | `TalkBubble` | Rahmen | Originalaktion 105 |
| 53 | `GatherAtEnemyBase` | Ares: + `AISafeDistance` | — |
| 54 | `RegroupAtBase` | Ares: + `AIFriendlyDistance` | — |
| 55 | `IronCurtain` | Ares: `SW.Group` | `LaunchSuperWeapon` |
| 56 | `ChronoshiftToBuilding` | Wie 46 | `Teleport` |
| 57 | `ChronoshiftToQuarry` | Zielkategorie | `Teleport` |
| 58 | `MoveToOwnBuilding` | Typ, Modus | — |
| 59 | `AttackBuildingAtWaypoint` | Wegpunkt | — |
| 60 | `EnterGrinder` | — | — |
| 61 | `OccupyTankBunker` | — | — |
| 62 | `EnterBioReactor` | — | — |
| 63 | `OccupyBattleBunker` | — | — |
| 64 | `GarrisonNearest` | — | — |
| 65, 66 | — | Unused | — |
| 67 | `AresSeekVehicle` | Ares. Teilt einen Zweig mit 64, aber die Schrittprüfung macht ihn nicht erreichbar | — |
| 68 | `AresConvert` | Nur Ares | `Convert` |

## 7. Eigenschaften <a id="7-properties"></a>

Eigenschaften werden nach Referenztyp gruppiert. Für die Spalten gelten die folgenden Konventionen.

- **Wert** verwendet das [value types](#values).
- **Zugriff:** `R` ist schreibgeschützt. `W` schreibt über den Besitzer. `W(rules)` schreibt nur in `on_rules` (`set` auf Typ- oder globale Regelreferenzen entspricht `rules_set`). In Version 1 sind Typen und globale Regeln während eines Matches ([RFC 8](0001-wasm-extension-modules.md#8-changing-rules)) nicht schreibbar. Eine nicht beschreibbare Eigenschaft gibt `Refused` zurück.
- **Client** ([RFC 10](0001-wasm-extension-modules.md#10-client-modules)): `all` verwendet Simulationssemantik. `own` deckt das lokale Haus und seine Objekte ab und gibt einen leeren Wert und `Refused` für andere zurück. `seen` umfasst alle eigenen Objekte und derzeit sichtbaren Fremdobjekte, die RFC 10 unterliegen. Andere Objekte scheinen nicht vorhanden zu sein. `sim` dient nur der Simulation und gibt einen leeren Wert und `Unsupported` auf dem Client zurück.
- **Viewpoint**-Eigenschaften hängen von einem Haus ab: dem Triggerhaus für Filterklauseln, `viewpoint` für Abfragen und dem lokalen Player auf dem Client. Direkt `get` gibt `Unsupported` ([RFC 6c](0001-wasm-extension-modules.md#6c-objects-properties-and-modifiers)) zurück. **Abgeleitete** Eigenschaften werden berechnet und sind schreibgeschützt. Diejenigen, die mit „abgeleitet, hoch“ gekennzeichnet sind, erfordern eine Suche oder Bereichsprüfung, die dem Budget des besitzenden Moduls belastet wird, wenn sie in einer Filterklausel ([RFC 15](0001-wasm-extension-modules.md#15-performance)) ausgewertet wird. Andere abgeleitete Eigenschaften kosten genauso viel wie das Lesen eines Felds.

### 7.1 Objekte

Eigenschaften eines `Techno`. Nur die letzte Zeile unterstützt Modifikatoren.

| Eigentum | Wert | Zugriff | Client | Stufe | Notizen |
| --- | --- | --- | --- | --- | --- |
| `Type` | ref (Typ) | R | gesehen (verkleidete Feinde enthüllen den Verkleidungstyp) | v1 | Ändern Sie den Typ mit `Convert` |
| `Owner` | ref (Haus) | W | gesehen (verkleidete Feinde enthüllen das Verkleidungshaus) | v1 | Das Schreiben entspricht `SetOwner` |
| `Category` | enum `Category` | R | seen | v1 |  |
| `Health` | int | W | gesehen | v1 | Schreiben setzt Gesundheit ohne Tötungskredit |
| `Strength` | int | R | gesehen | v1 | Maximale Gesundheit |
| `HealthPercent` | int | R (derived) | seen | v1 |  |
| `X`, `Y`, `Z` | lepton | R | seen | v1 |  |
| `Cell` | ref (cell) | R | seen | v1 |  |
| `Layer` | enum `Layer` | R | own | v1 |  |
| `LandType` | Aufzählung `LandType` | R (abgeleitet) | besitzen | v1 | Geländetyp der aktuellen Zelle |
| `Mission` | Aufzählung `Mission` | W | besitzen | v1 | Das Schreiben stellt eine ungezielte Mission wie einen Spielerbefehl dar |
| `Target` | ref | R | besitzen | v1 | Objekt oder Zelle. Löschen mit `ClearTarget` |
| `Rank` | Aufzählung `Rank` | W | besitzen | v1 | Schreiben bestimmt den Rang |
| `Experience` | int | R | besitzen | v1 | Erhöhen Sie mit `AddExperience` |
| `Ammo` | int | W | own | v1 |  |
| `Storage` | int | R | besitzen | v1 | Erz getragen |
| `Transport` | ref | R | besitzen | v1 | Enthält Transport oder Gebäude oder 0. Finden Sie Passagiere mit einer `Transport = t`-Klausel |
| `PassengerCount` | int | R | own | v1 |  |
| `TransportSpaceLeft` | int | R (derived) | own | v1 |  |
| `Team` | ref (Team) | R | sim | später | Mit Teamaktionen beitreten und gehen |
| `Tag` | ref (Tag) | W | sim | später | Das Schreiben eines vorhandenen Tags ersetzt das alte Tag ([RFC 7](0001-wasm-extension-modules.md#7-runtime-triggers-and-tags)) |
| `DisguiseType`, `DisguiseOwner` | ref | R | besitzen | v1 | Die Simulation liest den Ist-Zustand. 0 wenn unverkleidet |
| `Cloaked` | bool | R | own | later |  |
| `Moving` | bool | R | own | v1 |  |
| `Facing` | int 0..255 | R | besitzen | v1 | Körperausrichtung, in den gleichen Einheiten wie Karteneinheitenausrichtung und die `ForceFacing` Skriptaktion |
| `TurretFacing` | int 0..255 | R | besitzen | v1 | Turmausrichtung in `Facing` Einheiten. `Unsupported` ohne Turm |
| `Armor` | id (`Armor`) | R | own | later |  |
| `Online` | bool | W | besitzen | v1 | Gebäude, äquivalent zu den Originalaktionen 61 und 62 |
| `Selected` | bool | R | Nur Client | v1 (Phase 2) | Lokale Auswahl. `Unsupported` in der Simulation |
| `Relation` | Aufzählung `Relation` | R (Standpunkt) | besitzen | v1 | Beziehung zum Aussichtspunkt Haus |
| `NearbyEnemyCount` | int | R (abgeleitet, hoch) | besitzen | später | Anzahl der feindlichen Objekte in Sichtweite (`Sight`) |
| `TargetInRange` | bool | R (abgeleitet, hoch) | besitzen | später | Das aktuelle Ziel befindet sich innerhalb der Reichweite der Primärwaffe |
| `CanFireAtTarget` | bool | R (abgeleitet, hoch) | besitzen | später | Kann jetzt auf das aktuelle Ziel schießen |
| `DoorOpen` | bool | W | gesehen | später | Ob die Werksausgangstür geöffnet ist. `Unsupported` für Gebäude ohne Ausgangstür und für andere Objekte. Durch Schreiben wird der angezeigte Zustand geändert, ohne dass die Produktion gestartet oder eine Einheit versendet werden muss |
| `Animating` | bool | W | gesehen | später | Ob die Arbeitsanimation des Gebäudes aktiv ist. `Unsupported` für andere Objekte. Durch Schreiben wird der angezeigte Zustand geändert, ohne dass die Produktion gestartet oder eine Einheit versendet werden muss |
| Veränderbare Eigenschaften | Siehe 7.2 |  |  |  | Modifizierbar |

<a id="72-modifiable-properties"></a>
### 7.2 Veränderbare Eigenschaften

Basiswerte stammen vom Typ oder einem Standardwert. Modifikatoren bestimmen den Effektivwert ([RFC 6c](0001-wasm-extension-modules.md#6c-objects-properties-and-modifiers)). Eigenschaften mit einem Phobos-Schlüssel verwenden die Phobos-Kompositionsregeln. Schreiben Sie nur mit `modify` (`set` gibt `Refused` zurück). Sofern nicht anders angegeben, lautet der Clientzugriff `own`.

| Eigentum | Wert | Basiswert | Zulässige Vorgänge | Bedeutung | Phobos-Schlüssel | Stufe |
| --- | --- | --- | --- | --- | --- | --- |
| `ArmorMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Eingehender Schadensmultiplikator | `ArmorMultiplier` (Sprengkopffilter wie `.AllowWarheads` und `.DisallowWarheads` gelten nur für Phobos-Effekttypen) | v1 |
| `TargetArmor` | ID (`Armor`) | Rüstung des Typs | Überschreiben | Rüstung, die zur Zielauswahl, Bedrohungsbewertung, Waffenauswahl und Feuererlaubnis verwendet wird. Hat keinen Einfluss auf die Schadensregulierung. | — | Vorschau |
| `FirepowerMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Feuerkraftmultiplikator | `FirepowerMultiplier` | v1 |
| `SpeedMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Geschwindigkeitsmultiplikator | `SpeedMultiplier` | v1 |
| `ROFMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Feuerratenmultiplikator | `ROFMultiplier`, `ROFMultiplier.ApplyOnCurrentTimer` | v1 |
| `WeaponRangeMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Reichweite | `WeaponRange.Multiplier` | v1 |
| `WeaponRangeExtra` | Lepton | 0 | Addieren, multiplizieren, überschreiben | Reichweite | `WeaponRange.ExtraRange` | v1 |
| `TargetPriorityMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Zielprioritätsmultiplikator (verwendet mit `TargetChanged`) | — | später |
| `CritMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Kritischer Treffer | `Crit.Multiplier` | später |
| `CritExtraChance` | behoben | 0 | Addieren, multiplizieren, überschreiben | Kritischer Treffer | `Crit.ExtraChance` | später |
| `DamageReceivedExtra` | int | 0 | Addieren, multiplizieren, überschreiben | Flache Anpassung des eingehenden Schadens | — | später |
| `ReflectDamagePercent` | behoben | 0 | Hinzufügen | Reflektierter Schaden | `ReflectDamage`, `ReflectDamage.*` | später |
| `RevengeWeapon` | id (Waffe) | −1 | Überschreiben | Rachewaffe | `RevengeWeapon`, `RevengeWeapon.*` | später |
| `PrimaryWeapon`, `SecondaryWeapon` | id (Waffe) | Waffe des Typs | Überschreiben | Ersatzwaffe | — | später |
| `Unkillable` | bool | 0 | Überschreiben | Verhindert den Tod | `Unkillable` | später |
| `Cloakable` | bool | Typ ist `Cloakable` | Überschreiben | Tarnung | `Cloakable` | v1 |
| `ForceDecloak` | bool | 0 | Überschreiben | Tarnung | `ForceDecloak` | v1 |
| `DisableWeapons` | bool | 0 | Überschreiben | Deaktiviert das Feuern | `DisableWeapons` | v1 |
| `DisableTargeting` | bool | 0 | Überschreiben | Stoppt die Zielerfassung | — | später |
| `Selectable` | bool | 1 | Überschreiben | 0 verhindert Auswahl | — | später |
| `IgnoreOrders` | bool | 0 | Überschreiben | Ignoriert Spielerbefehle | — | später |
| `Targetable` | bool | 1 | Überschreiben | 0 verhindert Targeting | — | später |
| `PenetratesForceShield` | bool | 0 | Überschreiben | Durchdringt Kraftschilde | `PenetratesForceShield` | später |
| `ImmunityFlags` | Maske | Immunitäten des Typs | Überschreiben | Immunitätsbits: 0 Gedankenkontrolle, 1 Strahlung, 2 Gift, 3 Hellseher, 4 Chrono, 5 EMP, 6 Berserker | — (Ein Nullmultiplikator mit `ArmorMultiplier.AllowWarheads` deckt einige Fälle ab) | später |
| `TintColor` | int (RGB) | 0 | Überschreiben | Tint, Clientzugriff `seen` | `Tint.Color` | später |
| `TintIntensity` | behoben | 0 | Hinzufügen | Tint, Clientzugriff `seen` | `Tint.Intensity`, `Tint.Cumulative` | später |
| `LaserTrailType` | id | −1 | Überschreiben | Laserspur, Clientszugang `seen` | `LaserTrail.Type` | später |
| `PowerOutage` | bool | 0 | Überschreiben | Stromausfall im Haus (Hauseigentum, 7,5) | — | später |

Angehängte Animationen, zeitgesteuerte Konvertierungen, Stöße und Teleportation finden Sie unter `AttachAnim`, `Convert`, `Push` und `Teleport` in [5.3](#53-atomic-actions).

**Phobos AttachEffect-Schlüssel** sind schreibgeschützt, wenn Phobos aktiviert ist, folgen der Implementierung beim Phobos-Commit `31ae9f85` und werden pro Instanz vom AttachEffect-Eigentümer behandelt. Sie sind keinen Modifikatoren zugeordnet.

| Phobos-Schlüssel | Bedeutung |
| --- | --- |
| `Duration`, `AttachEffect.DurationOverrides` | Instanzdauer, negativ für unbegrenzt. Bei einer Aktualisierung ohne Überschreibung bleibt die Instanz erhalten. Zählt herunter, wenn das Objekt an der Reihe ist, und pausiert außerhalb der Karte, eingefroren oder in einem Transportmittel. |
| `Cumulative=no`, `AttachEffect.ReplaceLongerDuration` | Eine Instanz pro Typ. Aktualisieren Sie, wenn die neue Dauer nicht kürzer ist oder ein Ersatz zulässig ist. |
| `Cumulative`, `Cumulative.MaxCount` | Stapel pro Typ, standardmäßig unbegrenzt. Wenn die Instanz voll ist, aktualisieren Sie die berechtigte Instanz mit der kürzesten verbleibenden Zeit. |
| `AttachEffect.CumulativeSourceMaxCount` | Stapel pro (Aufrufer, Quellsprengkopf oder Objekt) |
| `AttachEffect.CumulativeRefreshAll`, `.OnAttach`, `AttachEffect.CumulativeRefreshSameSourceOnly` | Aktualisieren Sie alle berechtigten Instanzen. Mit `.OnAttach` aktualisieren und sogar unterhalb der Obergrenze hinzufügen. Standardmäßig wird nur die gleiche Quelle aktualisiert. |
| `AttachEffect.Delays`, `AttachEffect.InitialDelays`, `AttachEffect.RecreationDelays` | Erholungsverzögerung nach Ablauf, anfängliche Verzögerung und Erholungsverzögerung nach Entfernung. Keine ist eine Abklingzeit. |
| `Groups`, `RemoveTypes`, `RemoveGroups` | Beschriftungen und Entfernung, keine Modifikator-Ausschlussgruppen. Sprengköpfe werden vor dem Entfernen befestigt. |
| `RequiredGroups`, `DisallowedGroups`, `IgnoreFromSameSource`, `SameSourceOnly` | Waffenzielfilter, die sich nicht auf die Anwendung auswirken |
| `AllowTransfer`, `AllowTransfer.Convert`, `AttachEffects.AttachOnOwnerChange` | Betrifft nur Phobos-Effekte |
| `PenetratesIronCurtain`, `Powered`, `DiscardOn`, `DiscardOn.*` | Instanzaufnahme, Aktivität und Entfernung |
| `ExpireWeapon*`, `Animation*`, `CumulativeAnimations*` | Instanzenablaufwaffen und Animationen |

Eigenschaften mit einem Bindestrich in der Phobos-Spalte werden verfügbar, wenn die Modulfunktion aktiviert ist ([RFC 14](0001-wasm-extension-modules.md#14-project-contract)).

### 7.3 Modifikatoren

Das von `modify` zurückgegebene Handle läuft bei Entfernung oder Ablauf ab. Alle Eigenschaften sind `R`, Client `sim`, Ebene `v1`. Listen Sie Modifikatoren in der Einfügereihenfolge mit `find` auf (Geltungsbereich `Modifiers`, Klausel `Target = ref`).

| Eigentum | Wert | Notizen |
| --- | --- | --- |
| `Target` | ref | Geändertes Objekt oder Haus |
| `Property` | int | Eigenschafts-ID |
| `Op` | enum `ModifierOp` |  |
| `Value` | int | Wert wie angegeben |
| `Remaining` | Rahmen | Verbleibende Frames, −1 für unbegrenzt |
| `Source` | ref | Quellobjekt, möglicherweise 0 |
| `Group` | int | 0 bedeutet nicht gruppiert |
| `Origin` | Aufzählung `Source` | Sein Ursprung: Mod-, Map- oder INI-Verhalten. Phobos-Effekte sind keine Modifikatoren. |

### 7.4 Projektile

Alle sind `later`.

| Eigentum | Wert | Zugriff | Client |
| --- | --- | --- | --- |
| `Type` | ref (Projektiltyp) | R | gesehen |
| `Category` | Aufzählung `Category`, immer `Projectile` | R | gesehen |
| `X`, `Y`, `Z` | Lepton | R | gesehen |
| `VX`, `VY`, `VZ` | feste Geschwindigkeit mit 16 Bruchbits, in Leptonen pro Frame | R | besitzen |
| `Source` | ref | R | besitzen |
| `Target` | ref | R | besitzen |
| `Data0`, `Data1` | int, 16 Byte Moduldaten. `Data0` enthält die Bytes 0..7 und `Data1` die Bytes 8..15, Little-Endian. Gespeichert und in den Hash aufgenommen | W | sim |

### 7,5 Häuser

| Eigentum | Wert | Zugriff | Client | Stufe | Notizen |
| --- | --- | --- | --- | --- | --- |
| `Name` | string | R | all | later |  |
| `Country` | ref (Ländertyp) | R | alle | v1 | Mehrere Häuser können sich ein Land teilen. Seitenverzeichnis nach Haus |
| `Side` | int | R | all | later |  |
| `Index` | int | R | alle | v1 | Haus-Array-Index |
| `Money` | int | R | besitzen | v1 | Ändern Sie mit `AddMoney` |
| `PowerOutput`, `PowerDrain` | int | R | own | v1 |  |
| `LowPower` | bool | R | own | v1 |  |
| `TechLevel` | int | R | own | v1 |  |
| `IsDefeated`, `IsHuman`, `IsCivilian` | bool | R | all | v1 |  |
| `Kills`, `Losses` | int | R | besitzen | später | Statistik |
| `AiTriggersActive` | bool | W | sim | später | Wie die Originalaktionen 74 und 75 |
| `Relation` | Aufzählung `Relation` | R (Standpunkt) | alle | v1 | Beziehung zum Betrachterhaus |
| `PowerOutage` | bool | R | besitzen | später | Modifizierbar (7.2) |

### 7,6 Zellen

| Eigentum | Wert | Zugriff | Client | Stufe | Notizen |
| --- | --- | --- | --- | --- | --- |
| `LandType` | enum `LandType` | R | all | v1 |  |
| `Height` | int | R | all | v1 |  |
| `Overlay` | ref (Overlay-Typ) | R | gesehen (derzeit sichtbare Zellen) | v1 | 0 wenn nicht vorhanden |
| `Ore` | int | R | seen | v1 |  |
| `Passable.<SpeedType>` | bool | R | gesehen | v1 | Nur Gelände, Objekte und Überlagerungen werden ignoriert. Einer pro `SpeedType`, z.B. `Passable.Foot`, `Passable.Track` |
| `Revealed` | bool | R (Standpunkt) | besitzen | v1 | Ob das Aussichtspunkthaus die Zelle enthüllt hat |
| `Placeable` | bool | R (Standpunkt) | besitzen | v1 | Ob das Betrachterhaus den `type` der Abfrage hier platzieren kann. Gültig in `find` und `client_find`. Andernorts wird `Unsupported` zurückgegeben |
| `CellTag` | ref (Tag) | R | sim | v1 | 0 wenn nicht vorhanden |
| `Waypoint` | int | R | alle | v1 | Wegpunktnummer in dieser Zelle oder −1, falls nicht vorhanden |

<a id="77-types-and-rules"></a>
### 7.7 Typen und Regeln

Typisierte Formen allgemeiner INI-Schlüssel (geparste Werte). Verwenden Sie `rules_get` für andere ([RFC 8](0001-wasm-extension-modules.md#8-changing-rules)). Der Client-Zugriff ist `all`. Alle sind während eines Spiels in Version 1 schreibgeschützt. Siehe [section 9](#9-version-1-inventory) für Stufen.

| Eigentum | Wert | Geben Sie | ein Zugriff |
| --- | --- | --- | --- |
| `Name` | Zeichenfolge | Jeder Typ | R |
| `Category` | Aufzählung `Category` | TechnoType | R |
| `Buildable` | bool | TechnoType | R (Standpunkt), das Aussichtspunkthaus erfüllt die Voraussetzungen |
| `Enabled` | bool | KI-Trigger | W, aktivieren oder deaktivieren |

In den nächsten beiden Tabellen haben Schlüssel mit einem Werttyp während einer Übereinstimmung eine Eigenschaft mit demselben Namen, `R`. Listen- und Zeichenfolgenschlüssel verwenden nur `rules_get` und `rules_set`.

**Spätere Zulassungslistenkandidaten** (schreibgeschützt in Version 1, jeder Schlüssel muss zuerst die Bedingungen in [RFC 8](0001-wasm-extension-modules.md#8-changing-rules) erfüllen):

| Geben Sie | ein Eigenschaft (Schlüssel) | Vorhandene Objekte | Notizen |
| --- | --- | --- | --- |
| Weapon | `Damage` int, `ROF` frames, `Burst` int, `MinimumRange` lepton | Use the new value on next use |  |
| Waffe | `Range` Lepton | Wie oben | Nur für Projektile mit `ROT>0`. Bei `ROT=0` sind Schreibvorgänge auf `on_rules` beschränkt |
| Sprengkopf | `Verses` | Wie oben | Liste, schreiben Sie nur über `rules_set` |
| Sprengkopf | `CellSpread` Lepton, `PercentAtMax` fest, `Wall`, `Wood`, `Sparky`, `Fire`, `Conventional`, `Rocker` bool, `InfDeath` int | Wie oben | `AnimList` uses only `rules_set` |
| TechnoType | `BuildTime`-class multipliers fixed | Computed on demand |  |
| TechnoType | `Speed` int (INI-Wert) | Konvertieren bei Bedarf | Überprüfen Sie den Zustand jeder Fortbewegungsart |
| TechnoType | `Soylent` int, `Selfhealing`, `Explodes` bool, `VeteranAbilities`, `EliteAbilities` | Gleich | Fähigkeitslisten verwenden nur `rules_set` |
| TechnoType | `Power` int | Berechnen Sie die Leistung für jedes Haus neu, das den Typ | besitzt |
| Global | Numerische Felder in `[General]`, `[CombatDamage]` und `[AudioVisual]` | Wie oben | Globale Regeln verweisen auf Eigenschaften oder `rules_set`. Ganzzahlen verwenden int, feste Dezimalzahlen, Zellabstände Lepton und Zeitrahmen. Wiederholen Sie jede Frame-Konvertierung |

**Bei der Erstellung auf jedes Objekt kopiert** (schreibgeschützt, bis eine Richtlinie für vorhandene Objekte für die Zulassungsliste angegeben wird)

| Schlüssel | Erforderliche Richtlinie |
| --- | --- |
| `Cost` int | Bezahlte Produktion läuft und Rückerstattungen: Andernfalls wird durch eine Stornierung nach einer Preisänderung Geld generiert |
| `ROT` int | Aktualisieren Sie den gegenüberliegenden Controller jedes Objekts |
| `Crushable` bool | Aktualisieren Sie die Kopie jedes Objekts |
| `Strength` int | Gesundheitspunkte oder Gesundheitsanteil erhalten |
| `Sight` int (Zellen) | Aktualisieren Sie jedes Objekt und seinen angezeigten Bereich |
| `Ammo`, `InitialAmmo` int | Ändern Sie die Kapazität jedes Objekts |
| `Storage` int | Kapazität aktualisieren |
| `Passengers`, `SizeLimit` int | Kapazität aktualisieren und Überlaufbehandlung definieren |
| Phobos `AttachEffect.*` auf einem Typ | Betrifft nur neue Objekte |

**Nur in `on_rules`** (`W(rules)`)

| Schlüssel | Alternative im Spiel |
| --- | --- |
| Weapon `Range`, `[General] Gravity`, projectile `ROT`, `Floater`, Phobos projectile `Gravity` |  |
| `Primary`, `Secondary`, `Weapon{n}`, `EliteWeapon{n}`, `OccupyWeapon`, weapon `Warhead`/`Projectile` | Verwenden Sie die Modifikatoren `PrimaryWeapon` und `SecondaryWeapon` für einzelne Objekte |
| `Prerequisite`, `PrerequisiteOverride`, `[General] Prerequisite*`, Ares `Prerequisite.List{n}` |  |
| `Owner`, `RequiredHouses`, `ForbiddenHouses` |  |
| Weapon `Report`, `Anim`, warhead `AnimList`, projectile `Inaccurate`, `Arcing`, `Shadow` |  |
| `Factory` |  |
| `Foundation`, `[AI] AIBaseSpacing`, `BuildConst`, `IsBaseDefense`, `UndeploysInto`, `Spawned`/`MissileSpawn` |  |
| `Spawns`, `SpawnsNumber`, mind-control and temporal weapon settings |  |
| `Armor` (name) |  |
| `Image`, art keys, `Sequence` |  |
| Ares `PoweredBy`, `PowersUnit`, `PoweredUnit` |  |
| List sections and any key referring to a new type |  |
| `[Colors]`, country `Color`, `Side`, `ParentCountry` |  |
| Sound and EVA keys |  |
| `TechLevel` | `SetTechLevel` (Aktion 106) |
| `[TaskForces]`, `[ScriptTypes]`, `[TeamTypes]`, `[AITriggerTypes]` | Auch `Refused` in `on_rules` in Version 1 ([RFC 6d](0001-wasm-extension-modules.md#6d-ai)) |

Ares- und Phobos-Schlüssel müssen noch klassifiziert werden.

### 7.8 Globale Referenzen

Globale Regelreferenz (Art 4) für Szenario und globalen Status.

| Eigentum | Wert | Zugriff | Client | Stufe |
| --- | --- | --- | --- | --- |
| `Frame` | int | R | alle | v1 |
| `Difficulty` | Aufzählung `Difficulty` | R | alle | v1 |
| `GameMode` | Zeichenfolge | R | alle | später |
| `PlayerCount` | int | R | alle | v1 |
| `MissionTimer` | Rahmen | R | alle | v1 (Änderung mit Standardaktionen 23 bis 27) |
| `MissionTimerRunning` | bool | R | alle | v1 |
| `AmbientLight` | int | R | alle | v1 |
| `IonStormActive` | bool | R | alle | v1 |
| `GameSpeed` | int | R | alle | v1 |
| Numerische globale Schlüssel | Siehe 7.7 | R | alle | später |

`GameSpeed` verwendet die Spielgeschwindigkeitsstufen der Spieloptionen. In Version 1 schreibgeschützt.

### 7.9 Auslöser, Tags, Teams und Superwaffen

Der Clientzugriff ist `sim` für Trigger, Tags und Teams und `own` für Superwaffen.

| Referenz | Eigentum | Wert | Zugriff | Stufe | Notizen |
| --- | --- | --- | --- | --- | --- |
| Auslöser | `Enabled` | bool | W | v1 | Das Schreiben von 1 entspricht der Standardaktion 53, das Schreiben von 0 für Aktion 54. Betrifft jede Instanz |
| Auslöser | `House` | ref | R | v1 | 0 wählt das Haus des Subjekts zum Schusszeitpunkt aus oder das neutrale Haus, wenn kein Subjekt vorhanden ist |
| Trigger | `Repeat` | enum `TagRepeat` | R | v1 |  |
| Auslöser | `MapId` | Zeichenfolge | R | später | Kartentrigger-ID. Suchen Sie nach einer `MapId`-Klausel in `find` |
| Tag | `MapId` | string | R | later |  |
| Tag | `Repeat` | enum `TagRepeat` | R | later |  |
| Team | `Type` | ref (TeamType) | R | later |  |
| Team | `House` | ref | R | later |  |
| Team | `Script` | ref (ScriptType) | W | später | Ändert das Skript des laufenden Teams |
| Team | `Cursor` | int | W | später | Skriptcursor. Das Schreiben springt zu dieser Zeile |
| Team | `Succeeded` | bool | R | later |  |
| Team | `MemberCount` | int | R | später | Listen Sie Mitglieder auf, die `find` mit einer `Team = t`-Klausel verwenden |
| Superweapon | `Type` | ref | R | later |  |
| Superweapon | `Owner` | ref | R | later |  |
| Superweapon | `Ready` | bool | R | later |  |
| Superwaffe | `ChargePercent` | int | W | später | Identisch mit Originalaktion 129 |
| Superwaffe | `RechargeTime` | Rahmen | W | später | Identisch mit Originalaktion 132 |

<a id="710-client-nodes"></a>
### 7.10 Client-Knoten

Referenzen nur für Clients, beschreibbar mit `client_set` und `client_set_bytes`. Sie haben keine Simulationsdarstellung.

**Knotenarten** (`NodeKind`). Version 1 kann `Text`, `Button`, `Row`, `Column`, `Image`, `Bar` und `List` erstellen. Nur INI erstellt ein `CameoGrid`: Module können es finden und lesen und seine gemeinsamen Eigenschaften und `ItemTooltips` schreiben, und `client_node_create(CameoGrid)` gibt `Unsupported` zurück. Koordinaten sind Seitenleistenpixel in der Seitenleiste und Bildschirmpixel im Schlachtfeld und Overlay.

| Freundlich | `Type` in `veraui.ini` | Stufe |
| --- | --- | --- |
| `Text` | `Text` | v1 |
| `Button` | `Button` | v1 |
| `Row`, `Column` | `Row`, `Column` | v1 |
| `CameoGrid` | `CameoGrid` | v1 |
| `List` | `List` (hinzugefügt durch diesen RFC) | v1 |
| `Image` | `Image` (von diesem RFC hinzugefügt) | v1 |
| `Bar` (Fortschrittsbalken) | `Bar` (von diesem RFC hinzugefügt) | v1 |
| `Decoration` | – Eigenschaften anzeigen, die einem Objekt zugeordnet sind | später |
| `MapMarker` | — Punkte, Linien oder Text auf der Minikarte oder Karte | später |

**Knoteneigenschaften** sind beschreibbar, sofern nicht anders angegeben. Verwenden Sie `client_set_bytes` für `string` und `bytes`.

| Eigentum | Wert | Gilt für | Notizen |
| --- | --- | --- | --- |
| `Name` | Zeichenfolge | Alle | Schreibgeschützter Name für `client_node_find`. Für einen `veraui.ini`-Knoten der Teilname nach dem Layout-Präfix im Abschnittsnamen |
| `Label` | Zeichenfolge | `Text`, `Button`, `Decoration` | Name oder Literal des CSF-Eintrags. Zeigt den CSF-Eintrag an, falls vorhanden, andernfalls den Literaltext |
| `Art` | Zeichenfolge | `Button`, `Image`, `Decoration` | Bildname, namentlich aufgelöst; die Engine entscheidet über das Format |
| `X`, `Y`, `Width`, `Height` | int | Alle | Pixel |
| `Hold` | enum `Hold` | All |  |
| `Gap` | int | `Row`, `Column` | Abstand zwischen Teilen in Pixel |
| `Visible` | bool | All |  |
| `Enabled` | bool | `Button`, `List` | Bei 0 deaktiviert gezeichnet und erzeugt kein `Click` |
| `Dismissable` | bool | Alle | Wenn 1 und sichtbar, gibt ein Mausdruck außerhalb des Knotens oder Esc `Dismiss` aus und verbraucht den Druck, bevor er die Karte erreicht |
| `Clickable` | bool | Alle | 1 sendet `Click`. INI `Button` ist standardmäßig auf 1, andere Arten auf 0 |
| `Hoverable` | bool | Alle | 1 sendet `Hover` |
| `Items` | Zeichenfolge | `List`, `CameoGrid` | Ein Eintrag pro Zeile, getrennt durch `\n`. `List` akzeptiert CSF-Eintragsnamen oder Literale. `CameoGrid` akzeptiert Typnamen nur für vom Modul erstellte Raster. Native Rasterelemente sind schreibgeschützt |
| `ItemProgress` | Bytes | `CameoGrid` | `later`. Ein `i32` pro Eintrag in der Befehl `Items`: 0..100, −1 für keine |
| `ItemTooltips` | Zeichenfolge | `CameoGrid` | Ein `typeName=extra text` pro Zeile, angehängt an den Tooltip des Typs. Auch auf nativen Grids beschreibbar |
| `Fill` | int | `Bar` | 0..100 |
| `Anchor` | ref (Objekt) | `Decoration` | Angehängtes Objekt. Verstecken Sie die Dekoration, wenn das Objekt unsichtbar ist |
| `Palette` | string | `Decoration` |  |
| `Tint`, `TintIntensity` | int | `Decoration` | Lokale Tönung (siehe 7.2 für Simulationstönung) |
| `Anim` | Zeichenfolge | `Decoration` | Angehängte Animation |
| `HideAnchor` | bool | `Decoration` | Versteckt das Objekt selbst lokal |
| `Number` | int | `Decoration` | Über dem Objekt angezeigte Zahl |

**INI-Layoutschlüssel.** `Type` übernimmt den INI-Namen in der Knotentyptabelle. `X`, `Y`, `Width`, `Height`, `Gap` und `Art` stimmen mit ihren Knoteneigenschaften überein. `Hold` nimmt eine der neun Positionen in [8.3](#83-enums) ein. INI `Label` gilt für Schaltflächen und Text.

| Nur-Layout-Schlüssel | Werte |
| --- | --- |
| `Parts` | Untergeordnete Elemente einer Zeile oder Spalte |
| `Command` | Name des Tastaturbefehls, z. B. `StopObject` oder `GuardObject` |
| `Value` | `Credits`, `Power`, `Drain`, `Name`, `Time`, `Kills`, `Losses` |
| `Tab`, `Columns`, `Rows` | Cameo-Gitter |

**Globale Clientsreferenzen** (Art 6)

| Referenz | Eigentum | Wert | Zugriff | Stufe |
| --- | --- | --- | --- | --- |
| Kamera | `Cell` | ref (Zelle) | R. `Camera.cell()` liest die aktuelle Zelle | v1 |
| Kamera | `X`, `Y` | Lepton | W: Kameramitte, springt beim Schreiben, an der Karte festgeklemmt | später |
| Lokale Einstellungen | `Viewer` | ref (Haus) | R. Lokales Haus oder 0 für Zuschauer | v1 |
| Lokale Einstellungen | `IsSpectator` | bool | R | v1 |
| Lokale Einstellungen | Andere lokale Einstellungen | — | Nicht verfügbar ([RFC 10](0001-wasm-extension-modules.md#10-client-modules)) | später |
| Cursor | `X`, `Y` | int | R. Bildschirmpixel im gleichen Koordinatensystem wie die Knoten `X` und `Y` | v1 (Phase 2) |
| Cursor | `Cell` | ref (Zelle) | R. Zelle unter dem Cursor oder 0 außerhalb der Karte | v1 (Phase 2) |
| Cursor | `CaptureMapClick` | bool | W. Bei 1 erreichen Kartenklicks nur das Modul als `MapClick`. Bei 0 (Standard) verarbeitet das Spiel den Klick normal und das Modul empfängt weiterhin `MapClick` | v1 (Phase 2) |

## 8. Namensarten, Suchbereiche und andere Aufzählungen <a id="8-name-kinds-search-scopes-and-other-enums"></a>

<a id="81-name-kinds-lookup"></a>
### 8.1 Namensarten (`lookup`)

| # | Freundlich | Suchziel oder spezieller Rückgabewert |
| --- | --- | --- |
| 0 | `TechnoType` | Infanterie-, Fahrzeug-, Flugzeug- und Gebäudetypen |
| 1 | `Weapon` | Waffe |
| 2 | `Warhead` | Sprengkopf |
| 3 | `Projectile` | Projektil (BulletType) |
| 4 | `Anim` | Animation |
| 5 | `VoxelAnim` | Voxel-Animation |
| 6 | `ParticleSystem` | Partikelsystem |
| 7 | `SuperWeapon` | Superwaffentyp |
| 8 | `Armor` | Rüstungsname |
| 9 | `Overlay` | Überlagerung |
| 10 | `Sound` | Ton |
| 11 | `Country` | Land (Haustyp) |
| 12 | `TeamType` | KI-Teamtyp |
| 13 | `ScriptType` | Teamskript |
| 14 | `AiTrigger` | KI-Trigger |
| 15 | `Variable` | Variable (`vera.vars`). Die Präfixe `mod.` und `map.` adressieren den anderen Ursprung. Gibt die Variablen-ID zurück |
| 16 | `Notify` | Benachrichtigung (`vera.notify`). Gibt den FNV-1a-Hash des kleingeschriebenen Namens zurück |
| 17 | `ModuleAction` | Modulaktion oder Entscheidungsbearbeiter in den `vera.actions` dieses Moduls. Keine Präfixe. Gibt den Dispatch-Schlüssel zurück |
| 18 | `String` | Zeichenfolgen, die die Engine bereits auf jeder Maschine identisch bereithält: von `string` zurückgegebene Zeichenfolgen, Eigenschaften, Musik, EVA-Namen, Kartentrigger und Tag-IDs. `NotFound` falls nicht vorhanden. Erstellt keine Zeichenfolgen. Die Simulation sucht niemals nach CSF- oder Übersetzungstabellen: CSF-Eintragsnamen werden unverändert als Textargumente übergeben und `lookup` prüft nicht, ob sie vorhanden sind. |
| 19 | `Property` | Eigenschaftsname. Gibt die Eigenschafts-ID zurück |
| 20 | `EventKind` | Name der Ereignisart |
| 21 | `ActionKind` | Name der Aktionsart |
| 22 | `Hotkey` | Von diesem Modul (Client) registrierter Hotkey |
| 23 | `VeraEffect` | Reserviert |

<a id="82-search-scopes-find"></a>
### 8.2 Suchbereiche (`find`)

| # | Geltungsbereich | Ergebnis | Bestellen | Client |
| --- | --- | --- | --- | --- |
| 0 | `Objects` | Einheiten-, Gebäude- und Projektilgriffe | Erstellungssequenz | gesehen |
| 1 | `Houses` | Hausgriffe | Befehl der Hausanordnung | alle |
| 2 | `Cells` | Zellverweise | Zellindex (zuerst y, dann x) | Für den lokalen Player sichtbare Zellen |
| 3 | `Types` | Ein Platzhalter `type` gibt jede Typreferenz dieser Namensart zurück. Ein bestimmter Typ gibt nur diesen Typ zurück. Null ist ein ungültiges Argument. Verwenden Sie eine `Buildable=1`-Klausel, um baubare Typen aufzulisten, oder eine `Category`-Klausel, um Infanterie, Fahrzeuge, Flugzeuge oder Gebäude auszuwählen | Typ-ID | alle |
| 4 | `Teams` | Teamgriffe | Erstellungssequenz | sim |
| 5 | `Triggers` | Abzugsgriffe | Erstellungssequenz | sim |
| 6 | `Tags` | Tag-Griffe | Erstellungssequenz | sim |
| 7 | `Modifiers` | Modifikatorgriffe | Anzeigenauftrag | sim |
| 8 | `SuperWeapons` | Superwaffengriffe | Erstellungssequenz | besitzen |

### 8.3 Aufzählungen <a id="83-enums"></a>

Wenn Zahlen weggelassen werden, weist die Schnittstellendefinition Werte in der Deklarationsreihenfolge zu.

| # | Aufzählung | Werte |
| --- | --- | --- |
| 0 | `Op` (Filterklausel) | 0 `Eq` (`=`), 1 `Ne` (`!=`), 2 `Lt` (`<`), 3 `Le` (`<=`), 4 `Gt` (`>`), 5 `Ge` (`>=`) |
| 1 | `Compare` (KI-Trigger) | 0 `Less`, 1 `LessEqual`, 2 `Equal`, 3 `GreaterEqual`, 4 `Greater`, 5 `NotEqual` (AI-Trigger-Komparatorbefehl) |
| 2 | `ModifierOp` | 0 `Add`, 1 `Multiply`, 2 `Override` |
| 3 | `Scope` (Variable) | 0 `Global`, 1 `House`, 2 `Object` |
| 4 | `VarTarget` (Filterklauselvariable) | 0 `Global`, 1 `Subject`, 2 `Other`, 3 `House`. Abfragen akzeptieren nur 0 und 1 |
| 5 | `Visibility` (Variable) | 0 `Private`, 1 `Allies`, 2 `InSight` (nur Objektbereich), 3 `Public` |
| 6 | `Source` | 0 `Mod`, 1 `Map`, 2 `PhobosEffect` (reserviert, in Version 1 nicht erzeugt), 3 `Behavior` (INI-Verhalten): der `Origin` eines Modifikators |
| 7 | `Table` (`has_kind`) | 0 Ereignisart, 1 Aktionsart, 2 Eigenschaft, 3 Namensart, 4 Suchbereich, 5 Knotenart, 6 Client-Ereignisart, 7 Client-Aktionsart, 8 andere Aufzählung (`id` ist die Aufzählungsnummer in 8,3 mal 256 plus dem Wert) |
| 8 | `Mission` | 0 `Sleep`, 1 `Attack`, 2 `Move`, 3 `QMove`, 4 `Retreat`, 5 `Guard`, 6 `Sticky`, 7 `Enter`, 8 `Capture`, 9 `Eaten`, 10 `Harvest`, 11 `AreaGuard`, 12 `Return`, 13 `Stop`, 14 `Ambush`, 15 `Hunt`, 16 `Unload`, 17 `Sabotage`, 18 `Construction`, 19 `Selling`, 20 `Repair`, 21 `Rescue`, 22 `Missile`, 23 `Harmless`, 24 `Open`, 25 `Patrol`, 26 `ParadropApproach`, 27 `ParadropOverfly`, 28 `Deliberate` (INI-Name `Wait`), 29 `AttackMove`, 30 `SpyplaneApproach`, 31 `SpyplaneOverfly`. `None` = 255. Zahlen entsprechen dem Kartenformat |
| 9 | `Relation` | 0 `Self`, 1 `Ally`, 2 `Enemy`, 3 `Neutral` (Zivil- oder Passivhaus) |
| 10 | `Category` | 0 `Infantry`, 1 `Vehicle`, 2 `Aircraft`, 3 `Building`, 4 `Projectile` |
| 11 | `Layer` | `Underground`, `Surface`, `Ground`, `Air`, `Top` (Wasseroberfläche ist ein Geländetyp) |
| 12 | `LandType` | `Clear`, `Road`, `Water`, `Rock`, `Wall`, `Tiberium`, `Beach`, `Rough`, `Ice`, `Railroad`, `Tunnel`, `Weeds` |
| 13 | `SpeedType` | Werte des INI-Schlüssels `SpeedType`. Jeder hat eine entsprechende `Passable.<SpeedType>` Zelleneigenschaft |
| 14 | `Difficulty` | `Easy`, `Normal`, `Hard` (globale Eigenschaft `Difficulty`). Der Trigger-Schwierigkeitsgrad verwendet die `TriggerDef.difficulty`-Maske |
| 15 | `TagRepeat` | 0 `OneTimeOr`, 1 `OneTimeAnd`, 2 `Repeating` (Lageretiketten-Wiedergabestypen) |
| 16 | `Rank` | 0 `Rookie`, 1 `Veteran`, 2 `Elite` |
| 17 | `Outcome` | 0 `Win`, 1 `Lose` |
| 18 | `Blocked` | 0 `Nearby`, 1 `Fail` |
| 19 | `SuperWeaponKind` | 0 `MultiMissile` … 11 `PsychicReveal`, plus Ares-Arten |
| 20 | `Command` | Siehe der Befehlstabelle unten |
| 21 | `Hold` | `TopLeft`, `Top`, `TopRight`, `Left`, `Middle`, `Right`, `BottomLeft`, `Bottom`, `BottomRight` (`Hold` Werte in `veraui.ini`) |
| 22 | `PathKind` | 0 `Bezier`, 1 `Parabola`, 2 `Spiral`, 3 `Waypoints` |

**Befehle** (`Command` und die Felder von `Order`, für `order` und `client_send_order`). Mit „-“ gekennzeichnete Felder sind Null. Eine Befehl, die gegen diese Tabelle verstößt, gibt `Refused` zurück. Informationen zu den Stufen finden Sie in Abschnitt 9.

| # | Befehl | `target` | `value` | Einheitenliste |
| --- | --- | --- | --- | --- |
| 0 | `Move` | Zelle | — | Einheiten |
| 1 | `MoveToObject` | Objekt | — | Einheiten |
| 2 | `Stop` | — | — | Einheiten |
| 3 | `Attack` | Objekt | — | Einheiten |
| 4 | `AttackMove` | Zelle | — | Einheiten |
| 5 | `Guard` | Objekt oder 0 (an Ort und Stelle) | — | Einheiten |
| 6 | `DeployMcv` | — | — | MCV |
| 7 | `UndeployBuilding` | — | — | Gebäude |
| 8 | `SetRally` | Zelle | — | Fabrikgebäude |
| 9 | `QueueProduction` | — | Typreferenz | Keine |
| 10 | `SuspendProduction` | — | Typreferenz | Keine |
| 11 | `CancelProductionByType` | — | Typreferenz | Keine |
| 12 | `PlaceReadyBuilding` | Zelle | Referenz zum Gebäudetyp | Keine |
| 13 | `SellBuilding` | — | — | Gebäude |
| 14 | `ToggleRepair` | — | — | Gebäude |
| 15 | `EjectBunker` | — | — | Gebäude |
| 16 | `UnloadPassengers` | — | — | Transport oder Bau |
| 17 | `CaptureBuilding` | Objekt (Gebäude) | — | Ingenieur |
| 18 | `PlantC4` | Objekt (Gebäude) | — | Einheiten |
| 19 | `LaunchSuperWeapon` | Zelle | Referenz zum Superwaffentyp | Keine |
| 20 | `ToggleInfantryDeploy` | — | — | Infanterie |
| 21 | `ForceAttackCell` | Zelle | — | Einheiten |
| 22 | `SellWallAtCell` | Zelle | — | Keine |
| 23 | `Scatter` | — | — | Einheiten |
| 24 | `TogglePrimaryFactory` | — | — | Fabrikgebäude |
| 25 | `Enter` | Objekt | — | Einheiten |

`Scatter` bewegt Einheiten ein kurzes Stück zur Seite, wie es die Scatter-Taste tut. `TogglePrimaryFactory` schaltet das primäre Flag einer Fabrik um, ebenso wie das Klicken auf eine Fabrik, die nicht primär ist. `Enter` steigt in einen Transporter ein oder betritt einen Bunker, ein Reparaturdepot, eine Raffinerie oder eine Mühle, genau wie das Klicken darauf.

## 9. Inventar der Version 1 <a id="9-version-1-inventory"></a>

Tabellen mit einer Stufenspalte folgen dieser Spalte. In diesem Abschnitt wird der Rest behandelt. Jeder Eintrag muss [Process](0001-wasm-extension-modules.md#process) Schritt 5 bestehen, bevor er einfriert.

| Tabelle | `v1` | `later` oder mit Phase 2 |
| --- | --- | --- |
| Simulationsimporte | Alle 22 außer `send_notify` | `send_notify` mit Phase 2 |
| Simulationsexporte | Alle außer `on_message` | `on_message` mit Phase 2 |
| Original- und Ares-Aktionen | 1, 2, 4, 5, 7, 8, 10..12, 14, 16..18, 20..35, 41..48, 51, 53..73, 76..80, 82..90, 92..97, 100..110, 112, 114..118, 125, 127..129, 131..145, 148, 149 | Der Rest |
| TechnoType-Eigenschaften | `Category`, `Strength`, `Cost`, `Soylent`, `Speed`, `ROT`, `Crushable`, `Selfhealing`, `Explodes`, `Power`, `Sight`, `Ammo`, `InitialAmmo`, `Storage`, `Passengers`, `SizeLimit`, `TechLevel` | Der Rest |
| Waffeneigenschaften | `Damage`, `ROF`, `Burst`, `MinimumRange`, `Range` | Der Rest |
| Sprengkopfeigenschaften | `CellSpread`, `PercentAtMax`, `Wall`, `Wood`, `Sparky`, `Fire`, `Conventional`, `Rocker`, `InfDeath` | Der Rest |
| Namensarten | `TechnoType`, `Weapon`, `Warhead`, `Projectile`, `Anim`, `VoxelAnim`, `ParticleSystem`, `SuperWeapon`, `Country`, `TeamType`, `Variable`, `ModuleAction`, `Property`, `ActionKind`. Phase 2: `Notify`, `Hotkey` | Der Rest. `Armor` Vorschauen mit `TargetArmor` |
| Suchbereiche | `Objects` (no projectiles), `Houses` (no area, type or owner filter), `Cells`, `Modifiers` | Der Rest |
| Befehle | Alles in 8.3 außer der rechten Spalte | `SuspendProduction`, `EjectBunker`, `Enter` |
| Eigenschaften des Clientknotens | Alles in 7.10 außer der rechten Spalte | Eigenschaften nur von `Decoration`, `ItemProgress`, Schreiben von `Items` eines `CameoGrid` |
