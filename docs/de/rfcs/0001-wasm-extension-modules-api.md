---
layout: default
title: "RFC 0001 Anhang: Funktionen und Tabellen"
lang: de
---

# RFC 0001 Anhang: Funktionen und Tabellen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Referenzanhang zu [RFC 0001](0001-wasm-extension-modules.md), Version 0.3.0, überarbeitet im selben Commit wie der Haupttext, der Vorrang hat. Regeln werden nur im Haupttext angegeben. Der Inhalt der Version 1 befindet sich in [section 9](#9-version-1-inventory) und den Ebenenspalten.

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

| Art | Name | Nutzlast | Läuft ab |
| --- | --- | --- | --- |
| 0 | Simulationsobjekt-Handle | Schöpfungsserie (1 bis 2^48 − 1). Einheiten, Gebäude, Projektile, Häuser, Teams, Tags und Superwaffen teilen sich einen Zähler. Ein Auslöser oder Modifikator ist Bit 45 über (Frame << 16) \| n, wobei n die in diesem Frame erzeugten Handles zählt: Eine Seriennummer für ihn würde jedes danach erzeugte Objekt umnummerieren, und so würde ein Modul, das nur zusieht, die Partie ändern. Ein Frame erzeugt höchstens 65.536; darüber hinaus und ab Frame 2^29 antworten `trigger_create` und `modify` mit `Refused`. | Wenn das Objekt entfernt wird. Häuser verfallen nie. |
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

Namen sind innerhalb der Ereignis-, Aktions-, Clientaktions- und Eigenschaftstabellen eindeutig. Eigenschaften mit einem Namen haben eine gemeinsame ID und Werttyp und Einheiten folgen der Referenzart. Eigenschaften, Ereignisse und Aktionen behalten Retail-nummern. Neue Ereignisse und Aktionen verwenden die in ihren Tabellen angegebenen Zahlen (1000..199999), nur angehängt. Die Zeilenreihenfolge ist keine Identität.

### Werte <a id="values"></a>

Eigenschaftswerte, Variablen und Ganzzahldatensatznutzlasten verwenden `i64`. Sie werden nach Werttyp interpretiert.

| Werttyp | Bedeutung |
| --- | --- |
| `int` | Ganze Zahl. Die Simulations-API verwendet kein Gleitkomma. |
| `bool` | 0 oder 1. Das Schreiben eines Werts ungleich Null setzt 1. |
| `fixed` | Roh `I16F16` (`SimFixed`). `65536` steht für `1.0`. Wird für Multiplikatoren verwendet. |
| `lepton` | Koordinaten oder Entfernung. 1 Zelle = 256 Leptonen. |
| `frames` | Logikrahmen, 15 pro Spielsekunde |
| `enum` | Mitglied einer Enumeration in 8.3 |
| `mask` | Bitmaske. Die einzelnen Bits stehen in der Eigenschaft. |
| `ref` | Referenz |
| `id` | ID innerhalb einer Namensart |
| `string` | String-ID. Lesen mit `name_of(String, id, ...)` (das SDK gibt direkt einen String zurück). Schreibt mit `client_set_bytes`. |
| `bytes` | Bytes im für die Eigenschaft angegebenen Layout. Schreibt mit `client_set_bytes`. |

### Strings und Puffer

- Übergibt Zeichenfolgen und Bytepuffer als Zeiger in den Modulspeicher und eine Länge. Zeichenfolgen verwenden UTF-8. Jede Schnittstelle gibt ihr Byte-Layout an. Namen verwenden einen ASCII-Vergleich ohne Berücksichtigung der Groß- und Kleinschreibung ([RFC 4](0001-wasm-extension-modules.md#4-determinism)).
- Zählrückgabefunktionen schreiben in einen Modulpuffer (`out`, `cap`) und schreiben die durch ihren nachgestellten Zeiger geschriebene Zahl.
- `len` zählt immer Bytes. Bei Zeichenfolgen und Bytes zählt `cap` Bytes. Für Referenzpuffer (`out` in `find` und `client_find`) werden `i64` Einträge gezählt. Die geschriebene Zählung verwendet dieselbe Einheit. Die Ausgabe von `get_many` und `client_get_many` muss mindestens `n × m` Einträge vom Typ `i64` enthalten.
- `name_of`, `rules_get` und `client_storage_read` schreiben die volle Länge an `len_out` und schreiben nichts an `out`, wenn sie `cap` überschreitet.
- Ein ausgelagerter Aufruf gibt seinen Status zurück und schreibt `count` und `next` in ein `FindResult` (feste Layouts). Beginnt mit `after=0`. Verwendet die Abfrage auf nachfolgenden Seiten erneut und wobei nur Einträge mit dem Sortierschlüssel ≥ `after`. [8.2](#82-search-scopes-find) gibt die Erstellungsserie, den Haus- oder Zellenindex, die Typ-ID oder die Einfügungsserie des stabilen Modifikators an. Wenn das Scan-Limit pro Aufruf (Haupttext 15.4) die Seite beendet, ist `next` der erste Schlüssel, der nicht untersucht wird, und `count` liegt möglicherweise unter der Kapazität oder bei 0. Auf einer vollständigen Seite können `next=last key+1` und die folgende Seite leer sein. Ansonsten `next=0`. Nur `next=0` markiert die letzte Seite. Eine gültige Abfrage ohne Kapazität schreibt `count=0`, `next=0` und gibt `Ok` zurück, ohne zu scannen.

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

- Host-Importe geben höchstens einen Wert zurück, da stabiles Rust und AssemblyScript keine Funktionen mit mehreren Ergebnissen importieren können (Rust setzt ein zurückgegebenes Paar auf einen versteckten Ergebniszeiger herab). Ein Import, der einen Wert liest oder ein Handle erstellt, gibt `status: i32` zurück und schreibt den Wert über einen nachgestellten Zeiger in den Modulspeicher, in Little Endian: ein `i32` oder `i64` wie in der Signatur angegeben, oder ein `FindResult` für ausgelagerte Aufrufe. Pure schreibt den Rückgabestatus. `frame` und `client_frame` können nicht fehlschlagen und geben die Frame-Nummer direkt zurück. Erfolg ist `Ok`. Jede Schnittstelle definiert ihren leeren Wert bei einem Fehler, und der Host schreibt diesen leeren Wert über den Out-Zeiger bei jedem Nicht-`Ok`-Status. Ein Out-Zeiger, dessen Ziel außerhalb des Modulspeichers liegt, ist ein ungültiges Argument. In diesem Anhang benennt `(value, Status)` den über den Out-Zeiger geschriebenen Wert und den zurückgegebenen Status.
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
struct EventRecord {      // 120 bytes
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
    args: i32,            // 108 String ID (name kind String): argument text of a module action, entry name of IniEntry, value of IniKey. Otherwise 0
    target: i32,          // 112 Target of a module action (ActionTarget, in 5.1 order). 0 for other records
    reserved: i32,        // 116 0
}
```

Jeder Datensatz setzt `key`, `kind`, `trigger`, `holder` und `frame`. In Abschnitt 4 weggelassene Referenzfelder sind 0 (außer `house`, wie oben). Nicht aufgeführte ganzzahlige Nutzlastfelder sind −1. `args` und `target` sind nur an den genannten Stellen ungleich 0. `reserved` ist immer 0.

**Entscheidungsdatensatz**. Lesen und schreibt an Ort und Stelle in `on_decide` ([RFC 6f](0001-wasm-extension-modules.md#6f-decidable-events)).

```rust
struct DecideRecord {     // 160 bytes
    event: EventRecord,   // 0    As above
    native: i64,          // 120  Engine's own result
    previous: i64,        // 128  Previous link's result, or native value for first link
    result: i64,          // 136  Written by handler
    handled: i32,         // 144  Handler sets to 1. Zero preserves previous link's result
    area: i32,            // 148  Result area in module memory, or 0 if unused by this kind
    area_cap: i32,        // 152  Bytes available in result area
    previous_len: i32,    // 156  Size in bytes of previous link's result, already copied into area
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
struct MissionStepResult { // 24 bytes: MissionStep result area. The first link receives the mission body's outcome
    target: i64,          // 0   Target: object or cell reference, 0 for none
    destination: i64,     // 8   Destination: object or cell reference, 0 for none
    mission: i32,         // 16  Mission to queue (Mission), -1 for none
    delay: i32,           // 20  Frames until the mission body runs again (>= 1)
}
struct MoveStep {         // 16 bytes: MoveFrame result area
    flags: i32,           // 0   Bit 0 take the frame and move by displacement, bit 1 turn to facing, bit 2 stop native movement (null destination)
    facing: i32,          // 4   Body facing 0..255 (as the Facing property)
    displacement: [i32; 2], // 8 x, y in leptons, each clamped to 2,048 either way
}
struct PathCell {         // 8 bytes: one cell of a PathFound result area (up to 24)
    x: i32,               // 0   Cell x
    y: i32,               // 4   Cell y
}
```

Der `out` Puffer in `get_many` und `client_get_many` enthält `n × m` zeilengroße `i64` Einträge. Die Eigenschaft `j` der Referenz `i` liegt bei `out[i * m + j]`. Eine Null- oder Weggang-Referenz schreibt 0 in die Zeile mit dem Status `Gone`. Jeder Eintrag verwendet den leeren Wert und Status des entsprechenden Skalar-Lesevorgangs. Schreibt die Anzahl der geschriebenen Slots (einschließlich leerer Werte) in `count_out` und gibt den ersten Nicht-`Ok`-Status in Zeilenreihenfolge zurück, oder `Ok`, wenn alles erfolgreich war. Ein gültiger leerer Stapel gibt `(0, Ok)` zurück.

<a id="custom-sections"></a>
### Benutzerdefinierte Abschnitte

Das SDK gibt gepackte Little-Endian-Abschnitte ohne Ausrichtungsauffüllung aus. Jedes beginnt mit einem Formatversionsbyte. Jeder Name besteht aus einer Bytelänge von `u16`, gefolgt von ASCII-Bytes, wobei die ASCII-Groß-/Kleinschreibung ([RFC 12](0001-wasm-extension-modules.md#12-versions-and-abi)) ist. Lehnt das Modul zum Zeitpunkt des Ladens wegen einer unbekannten Formatversion, abgeschnittenem Inhalt, nachgestellten Bytes, Nicht-ASCII-Namen oder doppeltem Namen innerhalb eines Abschnitts ab.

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

INI-Aktionen und `lookup(ModuleAction, name)` Versand über `vera.actions`. Überprüft `vera.notify` beim Laden auf Namens-Hash-Kollisionen. Für `vera.vars.scope` bedeutet 0 global, 1 Haus und 2 Objekt. Zur Sichtbarkeit siehe 8.3. Ereignisse, Entscheidungen und deren Ergebnisbereiche, Nachrichten und Benachrichtigungen teilen `vera.delivery`. Eine einzelne Nachricht muss in den Zustellbereich passen.

<a id="ini-keys"></a>
### INI-Tasten

Siehe [RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions) für Regeln und [RFC 15.4](0001-wasm-extension-modules.md#154-preview-values) für Werte.

| Datei und Abschnitt | Schlüssel | Wert | Standard |
| --- | --- | --- | --- |
| Karte `[Basic]` | `VeraMinVersion` | Mindestspielversion. Erforderlich auf Karten mit Modulen. | Kein Standard |
| Karte `[VeraWasm]` | `Api` | `major.minor` for both `vera:sim` and `vera:client` | Erforderlich bei Modulen |
| Karte `[VeraWasm]` | `RulesSize`, `UISize` | Unkomprimierte Bytelänge des jeweiligen Moduls | Weglassen, wenn Modul fehlt |
| Karte `[VeraWasm]` | `StorageId` | ASCII-Name | Kartendateiname |
| Karte `[VeraWasmRulesPack]`, `[VeraWasmUIPack]` | `1`, `2`, …  | Standard Base64, 70 Zeichen pro Wert (Leser akzeptieren bis zu 127 Byte). Schlüssel sind aufeinanderfolgende Dezimalzahlen ab 1 ohne führende Nullen. Beitreten nach Nummer, nicht nach Dateireihenfolge. Ein wiederholter, fehlender oder nicht numerischer Schlüssel oder ein überlanger Wert verweigert die Übereinstimmung. Dekomprimiert als Chunked LZO im `IsoMapPack5`-Format. | — |
| Mod `rulesmd.ini` `[VeraWasm]` | `Api` | `major.minor`, passend zur Importversion des Mod-Moduls | Erforderlich bei Modulen |
| Mod `rulesmd.ini` `[VeraWasm]` | `Budget`, `MapBudget` | Budgets pro Frame für Mod- bzw. Kartenmodule | Engine-Standard und Obergrenze |
| Mod `rulesmd.ini` `[VeraWasm]` | `MapWasm` | `yes`, `no` | `yes` |
| Mod `rulesmd.ini` `[VeraWasm]` | `MapUI` | `overlay`, `full`, `no` | `overlay` |
| Mod `rulesmd.ini`, Abschnitt TechnoType, Waffe, Sprengkopf oder Projektil | `Vera.Tags` | Durch Kommas getrennte Tag-Abschnittsnamen | Keine |
| Mod `rulesmd.ini` `[VeraVars]` | Variablenname | `Scope,Visibility,Default` (Namen aus 8.3) | Keine |
| Karte `[VeraUI]`, `[VeraUI.<part>]` | `Parts`, Teileschlüssel | Wie hinzugefügt `veraui.ini` Teile (7.10) | Keine |
| Karte `[Actions]` | Aktionsart 1036 | `1036,4,name,0,0,0,0,A`. The name may have `mod.` or `map.` | haben — |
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
| 2 | `random` | `(lo: i32, hi: i32, out: ptr) -> i32` | Schreibt eine aus dem Modulstream gezogene `i32`-Ganzzahl in `[lo, hi]`, auch wenn die Spanne den ganzen `i32`-Bereich umfasst. Verwendet in `on_decide` einen Substream, der vom Schlüssel der aktuellen Anfrage ([RFC 4](0001-wasm-extension-modules.md#4-determinism)) abgeleitet ist, ohne den Hauptstream voranzutreiben. `lo > hi` ist ungültig. | alle, entscheiden |
| 3 | `log` | `(ptr, len)` | Schreibe eine Zeile in das In-Game-Log | init, Regeln, alle, entscheiden |
| 4 | `has_kind` | `(table: i32, id: i32) -> i32` | 1, wenn `id` in `table` (`Table`) verfügbar ist, 0, wenn unbekannt oder in diesem Spiel deaktiviert | init, Regeln, alle, entscheiden |
| 5 | `lookup` | `(kind: i32, ptr, len, out: ptr) -> i32` | Löst einen Namen auf und schreibt seine `i32` ID (8.1) in `out` oder −1 und `NotFound` | init, Regeln, alle, entscheiden |
| 6 | `name_of` | `(kind: i32, id: i32, out: ptr, cap: i32, len_out: ptr) -> i32` | Schreibt den Namen der ID in `out` und ihre Länge (`i32`) in `len_out` | init, Regeln, alle, entscheiden |
| 7 | `get` | `(ref: i64, prop: i32, out: ptr) -> i32` | Schreibt den effektiven Eigenschaftswert (`i64`), einschließlich Modifikatoren | alle, entscheiden, Regeln (nur Referenzen zu Typen und globalen Regeln) |
| 8 | `get_many` | `(refs: ptr, n: i32, props: ptr, m: i32, out: ptr, count_out: ptr) -> i32` | Liest `m` Eigenschaften von `n` Referenzen und schreibt die Anzahl der geschriebenen Werte (`i32`) in `count_out` | alle, entscheiden, Regeln (nur Referenzen zu Typen und globalen Regeln) |
| 9 | `set` | `(ref: i64, prop: i32, value: i64) -> i32` | Schreibt eine Eigenschaft über ihren Eigentümer und gibt den Status zurück | alle, Regeln (nur Referenzen auf Typ und globale Regeln) |
| 10 | `modify` | `(ref: i64, prop: i32, op: i32, value: i64, frames: i32, source: i64, group: i32, out: ptr) -> i32` | Fügt einen Modifikator (`ModifierOp`) hinzu und schreibt sein Handle (`i64`). Negativ `frames` bedeutet unbegrenzte Dauer. Ein `group` von 0 bedeutet nicht gruppiert. | alle |
| 11 | `unmodify` | `(modifier: i64) -> i32` | Entfernt einen Modifikator. Gibt `Gone` zurück, wenn abgelaufen. | alle |
| 12 | `rules_get` | `(sec: ptr, sec_len, key: ptr, key_len, out: ptr, cap: i32, len_out: ptr) -> i32` | Roher String für einen Schlüssel. Schreibt seine Länge (`i32`) in `len_out` oder −1 und `NotFound` für einen fehlenden Schlüssel. | alles, entscheiden, Regeln |
| 13 | `rules_set` | `(sec: ptr, sec_len, key: ptr, key_len, val: ptr, val_len) -> i32` | Schreibt einen Schlüssel in `on_rules` (außer dem AI-Dokument, [RFC 6d](0001-wasm-extension-modules.md#6d-ai)). Während eines Spiels immer `Refused` in Version 1 ([RFC 8](0001-wasm-extension-modules.md#8-changing-rules)). | alle, Regeln |
| 14 | `var_get` | `(scope: i64, var: i32, out: ptr) -> i32` | Liest eine Variable (`i64`). `scope` ist 0 für global oder eine Referenz auf ein Haus oder Objekt. | alle, entscheiden |
| 15 | `var_set` | `(scope: i64, var: i32, value: i64) -> i32` | Schreibt eine Variable und setzt die Timer der darauf wartenden Trigger zurück | alle |
| 16 | `find` | `(query: ptr, len, out: ptr, cap: i32, res: ptr) -> i32` | Führt ein `Query` aus, schreibt Verweise auf `out` und ein `FindResult` (Zählung, als nächstes) auf `res` und gibt den Status zurück. Siehe „Strings und Puffer“. | alle, entscheiden |
| 17 | `trigger_create` | `(def: ptr, len, out: ptr) -> i32` | Erstellt einen Trigger (`TriggerDef`) und schreibt dessen Handle (`i64`). Ein fehlender Wegpunkt gibt 0 und `NotFound` zurück. Ein deaktiviertes Ares-Ereignis (4.2) gibt (0, nicht unterstützt) zurück. | alle |
| 18 | `trigger_remove` | `(t: i64) -> i32` | Entfernt den Trigger und alle seine Instanzen (verzögert) | alle |
| 19 | `trigger_bind` | `(t: i64, ref: i64) -> i32` | An ein Objekt, einen Typ, eine Waffe, einen Sprengkopf- oder Projektiltyp oder an eine Zelle binden (nur Ereignisse, die in 4.1 mit „Zellbindung“ gekennzeichnet sind) | alle |
| 20 | `trigger_unbind` | `(t: i64, ref: i64) -> i32` | Entfernt eine Bindung | alle |
| 21 | `action` | `(kind: i32, target: i64, params: ptr, len, out: ptr) -> i32` | Führt eine Aktion aus (Abschnitt 5, `ActionParams`). Schreibt das erstellte Objekt (`i64`), sonst 0. | alle |
| 22 | `send_notify` | `(to: i64, id: i32, ptr, len) -> i32` | Benachrichtigt die Spieler des Hauses `to` oder die Beobachter, wenn `to` 0 ist. Bei Überschreitung der Größen- oder Anzahlanzahl pro Frame wird `Refused` zurückgegeben. | alle |
| 23 | `order` | `(house: i64, ptr, len) -> i32` | Stellt einen Standard-Spielerbefehl (`Order`) für das Computerhaus `house` in die Warteschlange. Es führt den nächsten Frame aus, validiert wie die Spielereingabe dieses Hauses ([RFC 6g](0001-wasm-extension-modules.md#6g-house-orders)). | alle |
| 24 | `ini_register` | `(kind: i32, section: i32, name: ptr, len, key: i32, out: ptr) -> i32` | Registriert einen INI-Namen (`IniKind`, [RFC 6h](0001-wasm-extension-modules.md#6h-ini-registration)). `section` ist ein `IniSection` für `Key`, 0 für ein Objektereignis oder 1 für ein globales Ereignis bei `Event`, und 0 bei `Registry`. `key` ist der Dispatch-Schlüssel des Handlers (bei `Event` ignoriert). `out` erhält ein `i32`: die Ereignis-ID bei `Event`, sonst 0. Ein bereits registrierter oder mit `Vera.` beginnender Name gibt `Refused` zurück. Ein ungültiger Name, das Überschreiten des Anzahllimits oder ein Aufruf außerhalb der Initialisierungsfunktion ist ein ungültiges Argument. | init |

- In `on_rules` entspricht `set` bei Typ- und globalen Regelverweisen `rules_set` mit dem Wert in INI-Textform. `get` liest die bis zu diesem Punkt verarbeiteten Werte in der aktuellen Ebene. Trigger-, Aktions-, Variablen-, Modifikator- und `find`-Aufrufe sowie Lese- oder Schreibvorgänge für andere Referenzen geben `Unsupported` zurück.
- Schreibfunktionen sind `set`, `modify`, `unmodify`, `rules_set`, `var_set`, `trigger_create`, `trigger_remove`, `trigger_bind`, `trigger_unbind`, `action`, `send_notify`, `order` und `ini_register`.

<a id="12-exports"></a>
### 1.2 Exporte

Exportiert Funktionen nach Bedarf. Informationen zum Timing stehen unter [RFC 5](0001-wasm-extension-modules.md#5-execution-model). Ein Modul, das Speicher definiert, muss ihn als `memory` ([RFC 3](0001-wasm-extension-modules.md#3-loading-and-validation)) exportieren.

| Export | Signatur | Wann | Stufe |
| --- | --- | --- | --- |
| `vera_init` | `()` | Wird vom SDK aus Code der obersten Ebene generiert (kein `start`-Abschnitt). Wird einmal vor dem ersten anderen Aufruf ausgeführt. | v1 |
| `on_rules` | `()` | Einmal auf der Ebene des Moduls in der Regelverarbeitung | v1 |
| `on_scenario_start` | `()` | Sobald das Szenario beginnt | v1 |
| `on_frame` | `()` | Jeder Frame am Ende der Modulphase. Das SDK führt Rückrufe aus, die mit `onFrame(new Every(N), fn)` registriert sind. | v1 |
| `on_events` | `(ptr, count: i32)` | Jeder Frame in der Modulphase nach `on_message`. Stellt in der Warteschlange befindliche Datensätze der Reihe nach über einen oder mehrere Aufrufe hinweg bereit, jeweils mit `count` Einträgen vom Typ `EventRecord`. | v1 |
| `on_decide` | `(ptr, count: i32)` | Wird synchron aufgerufen, wenn die Engine an einem Entscheidungspunkt ein Ergebnis festschreibt. `count` Einträge vom Typ `DecideRecord`, immer 1 in Version 1. | v1 |
| `on_message` | `(sender: i64, ptr, len)` | Einmal pro eingehender Client-Nachricht desselben Ursprungs. `sender` ist das Haus des Absenders. `ptr` zeigt in den Lieferbereich. | v1 (Phase 2) |

Es gibt kein `on_load`. Projektilpfade nutzen die Entscheidungsereignisse `Launch` und `ProjectileFrame` (4.5) ohne zusätzliche Exporte.

## 2. Clients-ABI <a id="2-client-abi"></a>

Schnittstelle `vera:client@1`, Importmodulname `vera:client@<major>.<minor>`, mit den Versionsregeln aus Abschnitt 1. Alle Namen beginnen mit `client_`. Gleitkomma ist verfügbar. Informationen zu Importbeschränkungen und Budgets stehen unter [RFC 1](0001-wasm-extension-modules.md#1-two-worlds) und [RFC 3](0001-wasm-extension-modules.md#3-loading-and-validation).

### 2.1 Importe

Lesevorgänge machen nur sichtbar, was die Benutzeroberfläche des aktuellen Players anzeigen kann (Spalte „Client“ in Abschnitt 7).

| # | Funktion | Signatur | Semantik |
| --- | --- | --- | --- |
| 1 | `client_frame` | `() -> i32` | Zuletzt fertiggestellter Simulationsrahmen. Kann nicht fehlschlagen, daher wird der Wert ohne Status zurückgegeben. |
| 2 | `client_random` | `(lo: i32, hi: i32, out: ptr) -> i32` | Schreibt ein lokales zufälliges `i32` nur zur Präsentation |
| 3 | `client_log` | `(ptr, len)` | Schreibt an die In-Game-Konsole |
| 4 | `client_has_kind` | `(table: i32, id: i32) -> i32` | Als `has_kind` |
| 5 | `client_lookup` | `(kind: i32, ptr, len, out: ptr) -> i32` | Als `lookup`. Variablen- und Benachrichtigungsnamen stammen aus Simulationsmoduldeklarationen für diese Übereinstimmung. |
| 6 | `client_name_of` | `(kind: i32, id: i32, out: ptr, cap: i32, len_out: ptr) -> i32` | Als `name_of` |
| 7 | `client_get` | `(ref: i64, prop: i32, out: ptr) -> i32` | Eine Eigenschaft lesen (`i64`). Ein unsichtbares Objekt ergibt `Gone`. Eine unsichtbare Eigenschaft gibt ihren leeren Wert und `Refused` zurück. |
| 8 | `client_get_many` | `(refs: ptr, n: i32, props: ptr, m: i32, out: ptr, count_out: ptr) -> i32` | Layout und Chargenstatus wie bei `get_many`, mit `client_get` Sichtbarkeitsprüfungen für jeden Eintrag |
| 9 | `client_find` | `(query: ptr, len, out: ptr, cap: i32, res: ptr) -> i32` | Als `find`, beschränkt auf Einträge, die für den aktuellen Spieler sichtbar sind |
| 10 | `client_var_get` | `(scope: i64, var: i32, out: ptr) -> i32` | Liest eine Variable (`i64`), vorbehaltlich der Sichtbarkeit ([RFC 6e](0001-wasm-extension-modules.md#6e-variables)) |
| 11 | `client_set` | `(ref: i64, prop: i32, value: i64) -> i32` | Schreibt eine Eigenschaft einer kundeneigenen Referenz (Knoten, Kamera, Cursor, lokale Einstellungen). Das Schreiben eines Knotens ohne Erlaubnis gibt `Refused` ([RFC 10](0001-wasm-extension-modules.md#10-client-modules)) zurück. |
| 12 | `client_set_bytes` | `(ref: i64, prop: i32, ptr, len) -> i32` | Schreibt eine Zeichenfolge oder Byte-Eigenschaft (`Label`, `Art`, `Items`, `ItemProgress` usw.). Das Schreiben eines Knotens ohne Erlaubnis gibt `Refused` zurück. |
| 13 | `client_node_create` | `(kind: i32, parent: i64, props: ptr, len, out: ptr) -> i32` | Erstellt einen Knoten (`NodeKind`) und schreibt sein Handle (`i64`) mit anfänglichen Eigenschaften aus einem `PropValue`-Array. Ein `parent` von 0 bedeutet höchste Ebene. |
| 14 | `client_node_remove` | `(node: i64) -> i32` | Entfernt einen Knoten und seine Nachkommen. Das Entfernen eines Knotens ohne Erlaubnis gibt `Refused` zurück. |
| 15 | `client_node_find` | `(ptr, len, out: ptr) -> i32` | Sucht einen Knoten bei `Name` und schreibt sein Handle (`i64`) (7.10, Teilname im aktiven Layout für INI-Knoten). Durchsucht zuerst die eigene Quelle des Moduls. Innerhalb einer Gruppe gleicher Namen wird der zuerst erstellte zurückgegeben. Keine Übereinstimmung gibt zurück (0, NotFound). |
| 16 | `client_action` | `(kind: i32, target: i64, params: ptr, len) -> i32` | Eine lokale Aktion ausführen (5.4, `ActionParams`) |
| 17 | `client_send_order` | `(ptr, len) -> i32` | Gibt einen Standard-Spielerbefehl (`Order`) aus, validiert wie die Spielereingabe |
| 18 | `client_send_message` | `(ptr, len) -> i32` | Platziert eine Nachricht im Befehlsstream für `on_message` des Simulationsmoduls gleichen Ursprungs. Beobachter erhalten `Refused`. Es gelten Größen- und Ratenbeschränkungen ([RFC 11](0001-wasm-extension-modules.md#11-multiplayer)). |
| 19 | `client_storage_read` | `(key: ptr, key_len, out: ptr, cap: i32, len_out: ptr) -> i32` | Lesespeicher für den Ursprung dieses Moduls. Schreibt die Länge (`i32`) in `len_out` oder −1 und `NotFound` für keinen Eintrag ([RFC 10](0001-wasm-extension-modules.md#10-client-modules)). |
| 20 | `client_storage_write` | `(key: ptr, key_len, data: ptr, data_len) -> i32` | Schreibspeicher. `data_len` von 0 löscht den Schlüssel. ASCII-Schlüssel von 1..64 Byte, Werte ≤ 16 KiB, ≤ 256 Schlüssel und ≤ 256 KiB Gesamtschlüssel plus Werte pro Ursprung. Das Überschreiten eines Grenzwerts gibt `Refused` zurück und spart Speicherplatz. |
| 21 | `client_status` | `(ptr, len) -> i32` | Registriert, ersetzt oder entfernt eine der Statusvorlagen dieser Quelle über dem Schlachtfeld, angegeben als Schlüssel ihres INI-Abschnitts mit `Name=` zuerst ([Statusvorlagen](../../en/wasm-modules/status-templates.md)). Eine Vorlage eines Namens, den die Quelle schon hat, ersetzt sie; eine ohne `ElementN=` entfernt sie. Ein Schlüssel, der nicht parst, ein Name, der sich nicht auflöst, oder ein überschrittenes Limit gibt `Refused` zurück und protokolliert den Grund; Text, der kein UTF-8 ist, ist ein ungültiges Argument. Vor 0.2.0 nicht umgesetzt |

Nur `client_lookup`, `client_name_of`, `client_has_kind` und `client_log` sind in `client_init` verfügbar.

<a id="22-exports"></a>
### 2.2 Exporte

Alle sind v1 (Phase 2).

| Export | Signatur | Wann |
| --- | --- | --- |
| `client_init` | `()` | SDK-generiert aus Top-Level-Code. Einmal vor dem ersten weiteren Aufruf. |
| `client_on_start` | `()` | Sobald die Match-Benutzeroberfläche erstellt und das INI-Layout geladen ist. Für einen wiedereintretenden Spieler einmal nach dem Aufholen. |
| `client_on_render` | `(dt: f32, alpha: f32)` | Normalerweise einmal pro Renderframe. Dauert ein Simulationsschritt länger als sein Intervall, erfolgt der Aufruf zwischen den Schritten. `dt` ist die verstrichene Zeit in Sekunden, höchstens 1,0. Beim ersten Aufruf und nach dem Aufholen ist `dt` null. `dt` und `alpha` dienen nur der Darstellung. |
| `client_on_events` | `(ptr, count: i32)` | Vor `client_on_render`, wenn Ereignisse vorliegen. Verwendet `ClientEventRecord` (4.6). |

## 3. SDK-Zuordnungen <a id="3-sdk-mappings"></a>

Die Tabelle verwendet TypeScript. Rust verwendet Newtypes und Snake Case (`where_prop`). Namen sind vorläufig.

| Zweck | TypeScript | Host-Aufruf |
| --- | --- | --- |
| Eine Eigenschaft lesen | `Techno.health(t)`, `House.money(h)`, `Cell.landType(c)` | `get` |
| Schreibt eine Eigenschaft | `Techno.setOwner(t, h)`, `Techno.setMission(t, Mission.Hunt)`, `Trigger.setEnabled(t, false)` | `set` |
| Stapellesen | `Techno.read(list, [Prop.Health, Prop.Owner])` | `get_many` |
| String-Eigenschaft | `House.name(h)` returns `string` | `get` plus `name_of` |
| Modifikatoren | `Modifier.multiply(t, Prop.SpeedMultiplier, fixed(0.5), 150)`. Mit `Modifier.add` hinzufügen, mit `Modifier.override` überschreiben, mit `Modifier.remove(m)` vorzeitig entfernen. | `modify`, `unmodify` |
| Aktionen | Eine Funktion pro Art, z.B. `Action.nukeStrike(cell, house)`, `Action.launchSuperWeapon(house, type, cell)`, `Action.createObject(cell, type, house)`, `Action.addMoney(house, amount)` | `action` |
| Hausreihenfolgen | `House.order(h, Order.queueProduction(Rules.technoType("HTNK")))`, `House.order(h, Order.attackMove(units, cell))`. `Client.order` nimmt die gleichen Builder | `order` |
| Aktionen auslösen | `ActionDef.damage(Target.Other, warhead, 50)`, `ActionDef.setVar(Target.Subject, v, 1)` only construct an `ActionDef` | — |
| Auslöser | `Trigger.on(event).bind(ref).immediate(def).enqueue(fn).done()`, `.decideSync(fn)` | `.decideSync` and `.done` call `trigger_create`, then `trigger_bind` for each `.bind` |
| Immobilienumfrage | `Trigger.onProperty(prop, op, value, interval)` | Konstruiert ein `EventDef` für `PropertyPoll` (4.4) |
| Bindungen | `Trigger.bind(t, ref)`, `Trigger.unbind(t, ref)`, `Trigger.remove(t)`, `Trigger.bindAllTypes(t, NameKind.TechnoType)` | `trigger_bind`, `trigger_unbind`, `trigger_remove`. `bindAllTypes` ruft `find` mit dem Gültigkeitsbereich `Types` und einem Art Platzhalter auf, dann `trigger_bind` einmal pro Typ. |
| Variablen | Deklarationen erzeugen `Wave.get()`, `Panicked.get(unit)`, `ReinforcementsBought.set(house, 1)`. Retail-variablen verwenden `Var.local(n).get()`, `Var.global(n).set(value)`. | Cache `lookup` bei der Initialisierung (Retail--IDs sind festgelegt). Ein `var_get` oder `var_set` pro Zugriff. Clients haben nur `client_var_get`. |
| Namen | `Rules.technoType("E1")`, `Rules.weapon("RedEye2")`, `Rules.superWeaponType("NukeSpecial")` geben Referenzen zurück, ebenso wie `Rules.country(name)` für einen Ländernamen | Codiert die Typreferenz bei erfolgreichem `lookup`. Bei einem Fehler gibt das SDK `NO_HANDLE` zurück und behält `NotFound` bei. |
| Regeln | `Rules.get(section, key)`, `Rules.set(section, key, value)` | `rules_get`, `rules_set` |
| Suchen | `.first()` oder `.page(buffer, after)`. `.country(americans)` filtert nach Land. | Ein `find` pro `.page` Aufruf. Verwendet zuerst Kapazität 1, ruft erneut von `next` auf, bis eine Übereinstimmung oder `next=0` vorliegt, und gibt dann 0 für keine Übereinstimmung zurück. „country“ nimmt einen aufgelösten Ländertypverweis und generiert eine Ländergleichheitsklausel. |
| Andere | `Cell.at(x, y)`, `Waypoint.cell(n)` only encode references. `Notify.id(name)`, `Notify.send(to, id, data)` | Kein Aufruf zur Einreichung von Referenzen. Benachrichtigungen verwenden `lookup`, `send_notify`. |
| Registrierung | Oberste Ebene `onScenarioStart(fn)`, `onFrame(new Every(N), fn)`, `onMessage(fn)`, `namedAction(name, fn)`. Client `onStart(fn)`, `onRender(fn)`, `onClientEvent(ClientEvent.Click, fn)` | SDK-generierte Exporte |
| Client | `Ui.find(name)`, `Ui.create(NodeKind.Text, parent)`, `Node.setLabel(n, text)`, `Node.setVisible(n, v)`, `Client.viewer()`, `Client.sendMessage(data)`, `Client.order(...)`, `Storage.read(key)`, `Node.setItems(n, items)` | Jeweils ein `client_*` Aufruf. `Storage.read` ruft zweimal auf, wenn der Wert seinen Puffer überschreitet. `Node.setItems` verbindet Einträge mit `\n` und ruft `client_set_bytes` auf. |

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

Modifikatorereignisse werden nach Ziel gebunden. Bindet für ein Objekt dieses Objekt. Für ein Haus ist das Ereignis global und setzt `house`.

Diese Ereignisse werden an sicheren Punkten ausgelöst. **Objekt + Waffe** ermöglicht auch die Bindung an Waffen-, Sprengkopf- oder Projektiltypen ([RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions)). Die Stufe gilt für das gelieferte Formular. Von den Entscheidungsformularen ist nur `TakeDamage` `v1`; die von `Fire`, `FatalDamage` und `TargetChanged` sind Vorschau. 1037 und 1038 sind reserviert (`OnBehavior`, `OnBehaviorExpire`). 1044 bis 1065 teilen sich die Nummerierung mit den Aktionen in 4.5. Die Datensätze, die nur beim Szenariostart zugestellt werden, stehen in 4.7.

| # | Ereignis | Felder | Wenn angehoben | Bindung | Entscheidungspunkt → Ergebnis (— bedeutet keine Entscheidung) | Stufe |
| --- | --- | --- | --- | --- | --- | --- |
| 1000 | `TakeDamage` | `other` Quelle (kann 0 sein), `value` positiver Schaden, nach Rüstungsmultiplikatoren, Immunitäten, Abfall, den Versen der betroffenen Rüstung, der Obergrenze, dem Gebäudeminimum und Ares-Keulung. Zugestellte Aufzeichnungen halten es vor dem Treffer gesund, Entscheidungen sehen es entfesselt. `id` Sprengkopf, `x`, `y`, `z` Subjektposition in Leptonen | Nach Schadensersatz | Objekt | Bevor Schaden entsteht, nur wenn dieser Wert über 0 liegt → endgültiger Schaden vor der Gesundheitsbegrenzung (begrenzt auf 0..2^31−1). Nullschaden und Heilung sind nicht gefragt. | v1 |
| 1001 | `HitByWarhead` | 0.6.14: `id` Sprengkopf, `value` Endschaden (negativ bei Heilung), `other` Quelle, `x`, `y`, `z` Subjektposition in Leptonen | Nachdem der Schaden akzeptiert wurde, ausgenommen Immuntreffer. Ein `Webby=`-Treffer, der Infanterie einspinnt, und ein Flächensprengkopf mit `Damage=0`, der keine Objekte sucht, lösen keines aus | Objekt + Waffe | — | Vorschau |
| 1002 | `AttackedBy` | `other` Angreifer, `value` Waffenslot (−1 für keine), `projectile` (kann 0 sein) | Am Ziel nach Schussschritt | Objekt | — | v1 |
| 1003 | `FatalDamage` | `other` Angreifer (kann 0 sein), `value` Schaden, `id` Sprengkopf, `x`, `y`, `z` Subjektposition in Leptonen | Nach der Übernahme tödlichen Schadens, vor der Todesverarbeitung, die erneut prüft. Ein Tod ohne Schadensübernahme (Überrollen, Chrono-Löschung, Absturz, sterbende Passagiere und Sklaven im Inneren, Abwürfe) löst es aus, bevor der Abschuss vermerkt wird, `value` die verbleibende Gesundheit und `id` −1. Ein Verkauf ist kein Tod | Objekt | Am Eintritt des Todesarms des Schadenspfads, vor dessen Wirkungen → Todesplan (Bits in der Tabelle unten). Tode außerhalb des Schadenspfads werden nicht gefragt | v1 |
| 1004 | `Killed` | `other` Killer (kann 0 sein), `id` tödlicher Sprengkopf (−1 für keinen), `x`, `y`, `z` Todesposition in Leptonen | Nach der Aufnahme töten | Objekt | — | v1 |
| 1005 | `Fire` | `other` Ziel (kann 0 sein), `cell` Zielzelle (immer gesetzt), `value` Waffenslot, `id` Waffe, `projectile` (kann 0 sein) | Nach Abschluss des Schusses | Objekt + Waffe | Vor dem Feuern, sobald der Start eine Lösung und die Kugelnutzlast gebaut hat → Zahl der Einträge im Schussplan (0..16). Der Ergebnisbereich enthält ein `ProjectileSpec`-Array; das erste Glied erhält den nativen Schuss als einen Eintrag ([RFC 9](0001-wasm-extension-modules.md#9-example-projectile-trajectories)). | v1 |
| 1006 | `SpawnFire` | `other` erzeugte Flugzeuge, `value` Waffenplatz, `projectile`. Ziel in `cell` oder der `Target`-Eigenschaft des erzeugten Flugzeugs | Nach ausgelösten Flugzeugbränden | Objekt | — | später |
| 1007 | `HitTarget` | 0.6.14: `other` Ziel, `value` Schaden, `id` Waffe, `projectile` | Am Schützen, nachdem der Schaden angewendet wurde. Schaden ohne Projektil (Railgun-Linien, Strahlen, Wellen, Strahlung) löst keines aus | Objekt + Waffe | — | Vorschau |
| 1008 | `TargetChanged` | `other` neues Zielobjekt (0 bei Löschung oder einer Zelle), `cell` dessen Zelle (0 bei Löschung) | Nachdem der Zielsetzer das Ziel geändert hat, oder bei einem direkten Zielschreibvorgang der Engine (nicht das Anfangsziel eines neuen Objekts) | Objekt | 0.6.14: im Zielsetzer, bevor ein anderes als das gehaltene Ziel gespeichert wird; beim Löschen wird nicht gefragt. Ebenso wenig bei direkten Zielschreibvorgängen der Engine und beim parallelen spekulativen Zielen; eine Zielsuche fragt jedes Mal erneut, wenn sie ein Ziel vorschlägt, das das Objekt nicht hält. `value`: die Referenz des nativen Ziels → gewählte Zielreferenz, ein Objekt oder eine Zelle (0 für keine). Ein totes Objekt, eine Zelle außerhalb der Karte oder ein Ziel, das das Objekt nie angreifen kann (Reichweite ausgenommen), behält das native Ergebnis. Für Kandidaten `find` nutzen. | v1 |
| 1009 | `ProjectileIncoming` | 0.6.14: `projectile`, `other` Feuerer (kann 0 sein) | Am Zielobjekt nach der Projektilaufnahme, bei Schüssen, Schussplänen, Streuung, Airburst und `CreateProjectile` | Objekt | — | Vorschau |
| 1010 | `Detonated` | Am Ursprung (`subject` und `other`, kann 0 sein). `projectile` (bei Zustellung bereits verschwunden), `cell`, `id` Gefechtskopf, `x`, `y`, `z` Detonationsposition in Leptonen | Nach der ganzen Detonation eines abgefeuerten Projektils (Streuung eingeschlossen). Todeswaffen, Animationswaffen und andere Detonationen ohne Projektil lösen keine aus | Objekt + Waffe | — | v1 |
| 1011 | `Birth` | `other` Produzent (kann 0 sein), `value` Produktionszeit (−1 für keine) | Nach der Objektplatzierung (Produktion, Verstärkung, Spawnen) | Objekt | — | v1 |
| 1012 | `TransportEntered` | Auf Beifahrer (`subject`). `other` Transport oder Gebäude, `value` besetzter Raum, `value2` 1 Garnison / 0 Transportpassagier | Nach Abschluss der Eingabe | Objekt | — | v1 |
| 1013 | `TransportExited` | Als `TransportEntered` | Nach Abschluss des Beendens | Objekt | — | v1 |
| 1014 | `PassengerAdded` | Beim Transport oder Bauen (`subject`). `other` Passagier, `value` besetzter Raum, `value2` Garnisonsflagge | Als `TransportEntered` | Objekt | — | v1 |
| 1015 | `PassengerRemoved` | Als `PassengerAdded` | Als `TransportExited` | Objekt | — | v1 |
| 1016 | `Commanded` | Auf Einheit (`subject`). `value` Befehl (`Command`), `other` Zielobjekt (kann 0 sein), `cell` Zielzelle (kann 0 sein), `value2` Befehlsserie, die Einheiten teilen, die denselben Befehl aus einem Klick erhalten | Nachdem die Simulation einen Spieler- oder KI-Befehl für das gebundene Objekt ausgeführt hat | Objekt | — | v1 |
| 1017 | `Crushed` | `other` Überroller, `x`, `y`, `z` Position in Leptonen | Nachdem das Überrollen entschieden ist, bevor der Abschuss des Opfers vermerkt wird | Objekt | — | v1 |
| 1018 | `HouseTransfer` | `house` neues Haus, `value` 1 für Gedankenkontrolle | Vor der Übertragung, die erneut überprüft | Objekt | — | später |
| 1019 | `HouseTransferred` | `house` altes Haus, `value` 1 für Gedankenkontrolle | Nach der Übertragung | Objekt | — | v1 |
| 1020 | `ModifierStart` | `modifier`, `value` Eigenschafts-ID, `other` Quelle (kann 0 sein) | Nach dem Hinzufügen des Modifikators | Modifikatorziel | — | v1 |
| 1021 | `ModifierExpire` | `modifier` (liest sich nach Lieferung als verschwunden), `value` Eigenschafts-ID | Nach Ablauf oder Entfernung | Modifikatorziel | — | v1 |
| 1022 | `ModifierStacks` | `modifier`, `value` Anzahl der Modifikatoren der Gruppe 0 des Subjekts mit demselben Ursprung und derselben Eigenschaft | Nach dem Hinzufügen eines Modifikators der Gruppe 0, wenn diese Zahl 1 | überschreitet Modifikatorziel | — | v1 |
| 1023 | `Timer` | `value` Bild des letzten Schusses | Alle `interval` Frames | Global | — | v1 |
| 1024 | `SuperWeaponLaunched` | `id` Superwaffentyp, `house`, `cell` Ziel | Nach dem Start der Superwaffe | Global | — | v1 |
| 1025 | `ProductionCancelled` | `house`, `id` Typ, `value` erstattete Credits | Nachdem Spieler oder KI einen Eintrag der Produktionswarteschlange abbricht | Typ | — | später |
| 1040 | `ModuleEvent` | `id` Ereignis-ID (wie `EventDef.id`), `subject` (0 für ein globales Ereignis), `other`, `value`, `value2`, `house` aus den `RaiseEvent`-Parametern ([RFC 6h](0001-wasm-extension-modules.md#6h-ini-registration)) | Wenn `RaiseEvent` ausgeführt wird | Objekt, wenn als Objektereignis registriert, sonst global | — | v1 |
| 1048 | `MissionChanged` | `value` neue Mission (`Mission`) | Nachdem sich die aktuelle Mission ändert. Verzögert: Die Engine schreibt Missionswechsel von vielen Stellen ohne die Wirkungen eines Frames zur Hand, es gibt also noch keinen einzelnen Auslösepunkt | Objekt | — | später |
| 1051 | `Deployed` | `value` 1 entfaltet, 0 eingefaltet, `other` das Objekt, das daraus wurde (0, wenn es selbst bleibt) | Nachdem ein Entfalten oder Einfalten abgeschlossen ist (eine Einheit zu einem Gebäude, ein einfacher Entfalter, ein Infanterist) | Objekt | — | v1 |
| 1052 | `Promoted` | `value` neuer Rang (1 Veteran, 2 Elite) | Nachdem die Rangprobe eine Beförderung speichert | Objekt | — | v1 |
| 1053 | `ExperienceGained` | `other` Opfer, `value` Zuwachs in Hundertstel eines Rangs (die Einheit `Experience`) | Auf jedem Empfänger, nachdem die Erfahrung eines Abschusses vergeben ist | Objekt | — | v1 |
| 1054 | `Cloaked` | — | Nachdem das Tarnen abgeschlossen ist | Objekt | — | v1 |
| 1055 | `Decloaked` | — | Nachdem das Enttarnen abgeschlossen ist | Objekt | — | v1 |
| 1043 | `OrderRefused` | `subject` verweigerte Einheit (0 für einen hausweiten Befehl), `house` Haus, das den Befehl gab, `value` Befehl (`Command`), `value2` Grund (`RefuseReason`), `other` und `cell` Ziel des Befehls, `id` Typ für einen hausweiten Befehl (sonst −1) ([RFC 6i](0001-wasm-extension-modules.md#6i-driving-a-house)) | Nachdem ein Befehl im Ausführungsschritt verweigert wurde, einmal pro Einheit oder einmal für einen hausweiten Befehl | Global | — | v1 |

### 4.4 Neue Wahlereignisse

Alle sind `v1` ohne Entscheidungsform. Siehe [RFC 6a](0001-wasm-extension-modules.md#6a-triggers-events-filter-clauses-and-actions) für Abtastintervalle, Relay-Staffelung und Triggerflanken. Standardmäßig vergleicht `op` den Messwert mit `EventDef.value`. `value` des Datensatzes ist der tatsächliche Messwert. Hausereignisse sind global und auf `house` festgelegt. Objektereignisse gesetzt `subject`.

| # | Ereignis | Lesen |
| --- | --- | --- |
| 1026 | `PropertyPoll` | `EventDef.id` ist eine Eigenschafts-ID. `op`, `value` und `interval` geben Vergleich, Schwellenwert und Intervall an. Akzeptiert für ein gebundenes Objekt nur `Health`, `HealthPercent`, `Ammo`, `PassengerCount`, `TransportSpaceLeft`, `Storage`, `Mission`, `Moving` und `LandType`. `Money` liest das Haus des Triggers (globales Ereignis). Andere Eigenschaften bei der Erstellung ablehnen. Das SDK-Feld `reading` lautet `EventRecord.value`. |
| 1027 | `HousePowerPoll` | Leistungsabgabe minus Verbrauch |
| 1028 | `ModifierCountPoll` | Anzahl der Modifikatoren für das Thema in der Gruppe `id` vom Ursprung dieses Moduls |
| 1029 | `DistancePoll` | Abstand zu einer Zelle in Leptonen. `EventDef.value` ist eine Zell- oder Wegpunktreferenz. `op` vergleicht die Entfernung mit `id` (Leptonen). |
| 1030 | `VariablePoll` | Variable `id`, liest je nach Deklaration das Subjekt, das Haus des Triggers oder den globalen Gültigkeitsbereich. Durch Schreiben der Variablen wird der Timer zurückgesetzt. |

### 4.5 Nur-Entscheidungsereignisse

Erfordern einen Trigger mit einem Entscheidungshandler. Diese Ereignisse haben keine ausgelieferte Form.

| # | Ereignis | Felder | Entscheidungspunkt | Bindung | Ergebnisslot | Stufe |
| --- | --- | --- | --- | --- | --- | --- |
| 1031 | `ProductionAllowed` | `house`, `id` Typ | Einmal pro Frame für jedes Haus und jeden gebundenen Typ in einem festen Schritt. Seitenleiste und KI lesen das zwischengespeicherte Ergebnis. | Typ | 1 erlauben, 0 verweigern, 2 über Techlevel-, Länder- und Voraussetzungsschranken gewähren (0.3.0; Raumbanne, `AllowType` und das Baulimit gelten weiter) | Vorschau |
| 1032 | `ProductionQueued` | `house`, `id` Typ, `subject` 0 | Wenn der Spieler oder die KI den Typ zur Produktionswarteschlange hinzufügt, ausgenommen fortgesetzte oder erzwungene erneute Warteschlangen. Bei der Ablehnung eines Computerhauses lässt die Engine es erneut wählen | Gibt | ein 1 erlauben, 0 ablehnen. Bei einer Ablehnung bleibt der Gegenstand aus der Warteschlange und es werden keine Credits ausgegeben. | v1 |
| 1033 | `Defeat` | `house` | Wenn der Defeat-Check der Engine dabei ist, dieses Haus zu besiegen. `EndFor` und Originalgewinn-/-verlustaktionen umgehen die Prüfung. | Global | 1 Niederlage, 0 Veto gegen diese Prüfung und erneute Frage bei der nächsten Prüfung | v1 |
| 1034 | `CommandAllowed` | `subject`, `value` Befehl (`Command`), `other` Zielobjekt, `cell` Zielzelle | Bei der Simulation führt jeder Spieler- oder KI-Befehl einen gebundenen Gegenstand aus. Cursorvorschauen erhöhen es nicht. | Objekt | 1 erlauben, 0 ablehnen | Vorschau |
| 1035 | `Launch` | `projectile`, `subject` Schütze (0 wenn verschwunden), `other` Zielobjekt, `cell` Zelle der Zielkoordinate | Einmal für jedes fliegende Projektil beim Start, nachdem es ins Spiel gekommen ist: Feuern, Schusspläne, Streuung, Airburst, Superwaffen und Triggerangriffe. `Inviso=`-Projektile werden nicht gefragt | Objekt + Waffe | Größe von `PathSpec` in Bytes (32 + 24 × Punktanzahl). Der Ergebnisbereich enthält ein `PathSpec`. Unbehandelt fliegt das Projektil nativ | Vorschau |
| 1036 | `ProjectileFrame` | `subject` und `projectile` das Projektil, `value` verstrichene Flugframes | Jeden Frame, während die Engine Projektile in Engine-Reihenfolge fortschreibt, nach Warteanimation, Zielauflösung und Frame-Zündschnur, vor der Berechnung der Kandidatenposition, einmal pro gebundenem Projektil, das sich in diesem Frame bewegt | Projektiltyp | Unbenutzt. Der Ergebnisbereich enthält ein `ProjectileStep`. `handled` von 0 folgt dem `Launch`-Pfad oder dem nativen Fortschritt | Vorschau |
| 1039 | `DamageIncoming` | `subject`, `other` Quelle (kann 0 sein), `id` Gefechtskopf, `value` signierter eingehender Schaden, `value2` `previous` durch Falloff geführt, die Verse der Panzerung im `EventDef.id` des Abzugs (−1 für das Subjekt) und die Kappe mit dem Zeichen von `previous`. Wenn Bit 0 von `EventDef.value` gesetzt ist, wird ein positiver Wert zunächst durch das Produkt der Rüstungsmultiplikatoren des Subjekts geteilt und in Richtung Null gekürzt. `x`, `y`, `z` Subjektposition in Leptonen | Eintrag für Techno-Schadensempfang, nach Infanterieanfällig, dem Parasitenpräfix und dem eigenen Schild der Engine, vor Todesverhütung, Subjektpanzerung und dem Minimum von 1. Es wird nicht nach null eingehendem Schaden, Ignorier-Verteidigungstreffern, psychedelischen oder temporalen Sprengköpfen oder Treffern gefragt, die Immunität, Eiserner Vorhang oder Loyalität ablehnen würden. Null Verse gegen die Rüstung des Subjekts verhindern die Anfrage nicht. | Objekt | Eingehender Schaden setzt sich im natürlichen Fluss fort. Es muss 0 sein oder das Vorzeichen `previous` haben, sonst bleibt das vorherige Ergebnis bestehen. Berechnet `value2` aus dem `previous` jedes Links neu. Ein Ergebnis von 0 unterdrückt das Minimum von 1. | Vorschau |
| 1044 | `FireAllowed` | `subject` Schütze, `other` Zielobjekt (0 für eine Zelle), `cell` Zielzelle, `value` Waffenslot, `id` Waffe | Wenn die Feuerprüfung einer Feuerroutine einen Schuss erlaubt hat, bevor er feuert | Objekt | 1 erlauben, 0 veto (der Schütze wartet wie beim Nachladen) | Vorschau |
| 1045 | `Retaliate` | `subject` beschädigtes Objekt, `other` Quelle, `id` Gefechtskopf | Nachdem die Engine entschieden hat, ob sie auf einen Treffer mit Quelle vergilt | Objekt | 1 vergelten, 0 nicht; `native` die Antwort der Engine. Vergeltung braucht die Quelle weiterhin in Reichweite | Vorschau |
| 1046 | `DestinationSet` | `subject`, `other` natives Zielobjekt (0 für eine Zelle), `cell` dessen Zelle, `value` native Zielreferenz | Wenn der Zielsetzer ein nichtleeres Ziel erhält | Objekt | Zielreferenz (Objekt oder Zelle), 0 für keine. Ein verschwundenes Objekt, eine Zelle außerhalb der Karte oder eine, die der Setzer verweigert, behält das native Ziel | Vorschau |
| 1047 | `CrushAllowed` | `subject` Opfer, `other` Überroller | Wenn ein Überroller, der eine Zelle betritt, einen Insassen überrollen will. Zelleintrittstests (Pfadabfragen) werden nicht gefragt | Objekt | 1 erlauben, 0 verschonen (das Opfer bleibt in der Zelle) | Vorschau |
| 1049 | `HarvestCell` | `subject` Erntefahrzeug oder Sklavenverwalter, `cell` gescannte Zelle, `value` deren Referenz (0 für keine) | Wenn der Erzscan antwortet | Objekt | Zellreferenz zum Ernten, 0 für keine; eine Zelle außerhalb der Karte behält die native Antwort | Vorschau |
| 1050 | `DeployAllowed` | `subject` | Bevor eine Einheit zu einem Gebäude entfaltet, ein einfacher Entfalter das Entfalten beginnt oder ein Infanterist entfaltet | Objekt | 1 erlauben, 0 verweigern (wie ein blockiertes Entfalten) | Vorschau |
| 1060 | `IdleMission` | `subject` | Wenn ein Infanterist oder Fahrzeug müßig wird, nachdem die Engine die einzureihende Mission gewählt hat und bevor sie eingereiht wird. Nicht gefragt, wenn nichts eingereiht wird, und nicht für Flugzeuge und Gebäude | Objekt | Einzureihende Mission (`Mission`), 255 für keine. `native` ist die Wahl der Engine | Vorschau |
| 1062 | `MissionStep` | `subject`, `value` die Mission, deren Körper lief (`Mission`), `other` Zielobjekt (0 für eine Zelle oder keines), `cell` Zielzelle | Jedes Mal, wenn der Missionskörper Guard, Sticky, Area Guard, Hunt oder Attack eines Infanteristen oder Fahrzeugs läuft, nach dem Körper und seinen Zufallsziehungen, bevor sein Missionstimer und die eingereihte Mission geschrieben werden. Flugzeuge und Gebäude werden nicht gefragt | Objekt | Unbenutzt. Der Ergebnisbereich enthält ein `MissionStepResult`, das mit dem Ergebnis des Körpers ankommt: Ziel und Zielort, die er hinterließ, die Mission, die er einreiht (−1 für keine) und seine Verzögerung. Jedes geänderte Feld wird über die eigenen Setter der Engine angewandt (der Zielort über `DestinationSet`); ein verschwundenes Objekt, eine Zelle außerhalb der Karte, eine unbekannte Mission oder eine Verzögerung unter 1 behalten die des Körpers. Was der Körper sonst tat (Feuern, Entfalten, eine durch Müßigwerden eingereihte Mission), bleibt | Vorschau |
| 1063 | `MoveFrame` | `subject`, `x`, `y`, `z` seine Position, `value` 1, während sein Locomotor sich bewegt, `other` und `cell` sein Navigationsziel (Objekt oder Zelle) | Jeden Frame, in dem ein Fahrzeug oder Infanterist auf einem Drive-, Ship-, Walk-, Mech- oder Hover-Locomotor seine Locomotor-Verarbeitung ohne laufenden Schritt erreicht (ein Ketten- oder Unterzellenschritt läuft zuerst zu Ende), nach dem Frame eines aktiven `Push`. Nicht gefragt für transportierte, warpende oder Zug-Objekte und nicht für andere Locomotoren | Objekt | Unbenutzt. Der Ergebnisbereich enthält ein `MoveStep`, null für das erste Glied. Bit 0 nimmt den Frame: Die native Verarbeitung läuft nicht, und das Objekt bewegt sich um die Verschiebung; ein Schritt in eine andere Zelle prüft nur diese Zelle (auf der Karte, nicht von einem Brückendeck, wobei der eigene Zelleintrittstest des Objekts frei antwortet), sonst bleibt es. Die Engine behält seine Höhe, verschiebt seine Belegung, beendet seine Pfadwarteschlange und führt die Zellankunft auf einer neuen Zelle aus. `handled` von 0 oder kein Bit 0 überlässt den Frame dem Locomotor | Vorschau |
| 1064 | `PathFound` | `subject`, `x`, `y`, `z` seine Position, `cell` die Zelle des Suchziels, `value` die Zellenzahl der nativen Route (0 für keine) | Wenn die Route einer Pfadsuche (oder ihr Scheitern) übernommen wird, nach der Suche und bevor die Route kopiert wird, wo die Suche auch lief (der Pfadstapel berechnet sie nur früh). Nicht gefragt für einen Zug, der seine eingereihte Route verlängert, oder eine Route mit einem Rohrschritt | Objekt | Zellenzahl (0..24); der Ergebnisbereich enthält so viele `PathCell`s, das erste Glied die native Route. 0 ist keine Route (das native Scheitern folgt); sonst ersetzen die Zellen, jede neben der vorigen und die erste neben der Zelle des Objekts, alle auf der Karte, die Route, sonst bleibt die native Route | Vorschau |
| 1065 | `ApproachPoint` | `subject`, `x`, `y`, `z` seine Position, `other` Zielobjekt (0 für ein Zellziel), `value2` die Zellreferenz des Ziels, `cell` die gewählte Zelle, `value` deren Referenz | Wenn ein Objekt, das sich einem Ziel außer Reichweite nähert (Attack, Hunt, Area Guard, Rescue, Patrol und die Reichweitenprüfung der Engine), die Zelle zum Hinbewegen gewählt hat, nach der Suche und ihren Zufallsziehungen, bevor sie als Zielort gesetzt wird. Nicht gefragt, wenn die Annäherung ohne gewählte Zelle endet (Ziel in Reichweite, ein eingereihter Zielort, Aufgabe des Ziels, keine erreichbare Zelle) | Objekt | Zellreferenz zum Hinbewegen; eine Zelle auf der Karte ersetzt die gewählte, alles andere (auch 0) behält die des vorigen Glieds (für das erste die native Zelle). Der Zielort wird dann wie für die native Zelle gesetzt | Vorschau |

### 4.6 Arten von Clientsereignissen

Lieferung in Render-Frame-Batches an `client_on_events` (`ClientEventRecord`). Der Client empfängt zuerst einen Schnappschuss (Ereignisse 20, 22, 25 und 26 auf das lokale Haus, `Click` auf die lokale Auswahl, dann `Frame`), danach jede Frame-Sequenz: Ereignisse, die auf `Frame` folgen, und `Frame`. Ein abgelehnter `KeyDown`/`Click` wird in diesem Frame nicht wiederholt; die nächste Wiederholung ist ein neuer Datensatz. Alle sind `v1` (Phase 2).

| Art | Felder | Wann | Zustand |
| --- | --- | --- | --- |
| `Click` | `ref` Knoten, `value` nullbasierte `List` Zeile oder `CameoGrid` Elementindex, −1 für andere Knoten | Klickt auf Knoten. Der Klick erreicht die Karte nicht. | Knoten `Clickable` ist 1 |
| `Hover` | `ref` Knoten, `value` 1 Eintreten / 0 Verlassen | Der Cursor betritt oder verlässt den Knoten | Knoten `Hoverable` ist 1 |
| `Hotkey` | `id` Hotkey-ID | Registrierter Hotkey gedrückt | Registriert bei lokaler Aktion `RegisterHotkey` (5.4). Ein an dieselbe Taste gebundener Spiel-Hotkey hat Vorrang und wird alleine ausgeführt. |
| `Dismiss` | `ref` Knoten | Maus außerhalb des Knotens gedrückt oder Esc gedrückt | Knoten sichtbar und `Dismissable` ist 1 |
| `MapClick` | `ref` Zelle, `value` 0 links / 1 rechts | Kartenklick, ausgenommen Klicks, die `Click` oder `Dismiss` | generiert haben Stets. Wenn der Cursor `CaptureMapClick` 1 ist, erreicht der Klick das Spiel nicht. |
| `SelectionChanged` | — | Lokale Auswahländerungen. Liest mit `client_find` und einer `Selected=1`-Klausel. | Immer |
| `Notify` | `source`, `id` notification ID, `data`, `data_len` | An dieses Gerät gerichtete Benachrichtigung kommt an ([RFC 10](0001-wasm-extension-modules.md#10-client-modules)) | Immer |
| `SimEvent` | `kind` 25, `subject` lokales Haus, `other` Haus, dessen Sichtbarkeit sich geändert hat, `value` neue Stufe (0 unbekannt, 1 entdeckt, 2 vollständig aufgedeckt) | Nur Client |
| `PlacementEnded` | `kind` 26, `cell` die platzierte Zelle, `value` Ergebnis (`PlacementResults`) | Nur Client |

### 4.7 Datensätze der Szenariostart-Zustellung

Nur beim Szenariostart zugestellt, an das Modul, das sie registriert hat, vor `on_scenario_start` dieses Moduls ([RFC 6h](0001-wasm-extension-modules.md#6h-ini-registration)). Sie können nicht in Triggern genutzt werden. Sie in `EventDef` zu nutzen ist ein ungültiges Argument. `key` ist der Dispatch-Schlüssel aus der Registrierung, `trigger`, `holder` und `target` sind 0, und `id` ist −1. Alle sind `v1`.

| # | Datensatz | Felder |
| --- | --- | --- |
| 1041 | `IniEntry` | `args` Eintragsabschnittsname, `value` Position in der zusammengeführten Liste (ab 0; ein wiederholter Eintragsname wird nur beim ersten Mal geliefert) |
| 1042 | `IniKey` | `subject` Typreferenz des Abschnitts (globale Regelreferenz für `General`), `args` zusammengeführter Wert |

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

Parameter sind Felder von `ActionParams`. Wenn Retail-Aktionen einen Wegpunkt annehmen, akzeptiert die API eine Wegpunktreferenz, eine Zellreferenz oder ein Objekt (dessen Zelle) als Ziel oder, bei einem `House`-Ziel, in `cell`. Eine einfache Zelle funktioniert ab 0.6.13, zuvor kam `Unsupported`. Eine Zelle außerhalb der Karte ergibt `NotFound`.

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
| 42 | `DetonateWeaponAt` | Zelle | `id` Waffe | Die ursprüngliche Trigger-Aktion: nur Flächenschaden, Explosion und Blitz, ohne Strahlung, Splitter und Quelle. `DetonateWeapon` detoniert die Waffe vollständig |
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

Nummern dienen der Identität und werden nur angehängt. 1041 und 1044 sind reserviert. Nur-Code-Aktionen übergeben Daten variabler Länge über `action`. Aktionen, die nicht als Rückgabe eines Handles dokumentiert sind, geben den Wert 0 an, und der Status wird durch denselben Aufruf zurückgegeben. In Version 1 gelten `Modify` und `RemoveModifiers` nur für Objekte. 1044 bis 1065 teilen sich die Nummerierung mit den Ereignissen in 4.5.

| # | Name | Ziel | Parameter | Wirkung und Ergebnis ungleich Null | RNG | Stufe |
| --- | --- | --- | --- | --- | --- | --- |
| 1000 | `FireWeapon` | Objekt (Schütze) | `id` weapon, or −1 to use slot `value` (default 0, primary). Aim at `cell`, then `other`, then the current target in that order. No target gives `Gone` | Wird ausgelöst oder gibt `Refused` zurück, wenn es jetzt nicht ausgelöst werden kann | nativ | v1 |
| 1001 | `LaunchSuperWeapon` | `House` | `id` Superwaffentyp, `cell` (erforderlich, Auslassung ist ein ungültiges Argument) | Startet die Superwaffe dieses Hauses. Bei einem laufenden `Type=Battery` mit `Money.Amount` schaltet es die Wirkung ab und gelingt; mit `SW.Unstoppable=yes` ergibt es `Refused` | nativ | v1 |
| 1002 | `SpawnAnim` | Zelle | `id` Animation | Erstellt eine Animation | nativ | v1 |
| 1003 | `AttachAnim` | Objekt | `id` Animation, `value2` Frames (0 ein Durchlauf; positiv hält sie so viele Frames in Schleife; negativ bis `DetachAnim`) | Hängt die Animation an das Objekt (wie Teamskriptaktion 51). Eine gehaltene Animation läuft in Schleife wie die eines Phobos-AttachEffect, folgt dem Objekt, wird abgenommen, solange das Objekt in einem Transporter oder vollständig getarnt ist, und danach wieder angelegt, und sie geht, wenn das Objekt das Spiel verlässt. Bei 65.536 gehaltenen Animationen im Match geben weitere Holds `Refused` zurück | nativ | Vorschau |
| 1004 | `Remove` | Objekt | — | Entfernt ohne Todes-, Überlebens- oder Tötungsgutschrift | keine | v1 |
| 1005 | `Kill` | Objekt | `other` optionale Quelle | Tötet über den Schadenspfad mit Schaden in Höhe der aktuellen Gesundheit und ignoriert die Verteidigung. Führt Todesanimationen und Überlebenslogik aus und nennt dabei die Quelle | nativ | v1 |
| 1006 | `Damage` | Objekt | `id` Sprengkopf, `value` Schaden, `other` optionale Quelle | Wendet Sprengkopf- und Panzerungsregeln mit Tötungs- und Erfahrungspunkte an | nativ | v1 |
| 1007 | `Heal` | Objekt | `value` Gesundheitspunkte | Stellt Gesundheit wieder her, ohne Tötungsguthaben | keine | v1 |
| 1008 | `CreateObject` | Zellen- oder Fabrikgebäude | `id` Typ, `house` Besitzer, `arg` erste Mission (`Mission`, 255 für Standard). Kopiert das Tag von `other`, wenn es ungleich Null ist | Gibt bei Erfolg das neue Objekt zurück. In einer Fabrik öffnet sich die Tür und die Einheit geht zum Sammelpunkt hinaus und wartet, falls sie blockiert wird. Eine inkompatible Fabrik oder eine besetzte Zielzelle ergibt (0, abgelehnt) | nativ | v1 |
| 1009 | `SetMission` | Objekt | `arg` Mission, `cell` oder `other` Missionsziel | Stellt eine Mission wie einen Spielerbefehl in die Warteschlange. `Move` mit einer Zelle bewegt sich dorthin | keine | v1 |
| 1010 | `Teleport` | Objekt | `cell` Ziel, `arg` Richtlinie für besetzte Zellen (`Blocked`) | Chronoshift-Uhrwerk. `Nearby` wählt eine nahe gelegene Zelle, `Fail` lehnt ab | nativ | v1 |
| 1011 | `ClearTarget` | Objekt | — | Löscht das aktuelle Ziel | keine | v1 |
| 1012 | `ClearDisguise` | Objekt | — | Entfernt die Verkleidung eines Spions oder eines Mirage-Panzers | keine | v1 |
| 1013 | `ClearMindControl` | Objekt | — | Gibt die Gedankenkontrolle frei und stellt den ursprünglichen Besitzer wieder her | keine | v1 |
| 1014 | `AddExperience` | Objekt | `value` Erfahrungspunkte | Fügt Erfahrung hinzu | keine | v1 |
| 1015 | `AddMoney` | `House` | `value` Betrag (kann negativ sein) | Passt Geld an | keine | v1 |
| 1016 | `AllowType` | `House` | `id` Typ, `value` 1 zum Erlauben oder 0 zum Verbieten | Aktualisiert die erstellbare Liste | keine | v1 |
| 1017 | `SetOwner` | Objekt | `house` neuer Besitzer | Überträgt das Eigentum, wie beim Schreiben von `Owner` | keine | v1 |
| 1018 | `AddAmmo` | Objekt | `value` Munition | Fügt Munition hinzu | keine | v1 |
| 1019 | `AddPassenger` | Objekt (Transport) | `other` Passagier | Steigt in den Passagier ein | nativ | v1 |
| 1020 | `RemovePassenger` | Objekt (Transport) | `other` Passagier | Entlädt den Passagier | nativ | später |
| 1021 | `SetProperty` | Objekt, `House` oder Zelle | `id` Eigenschaft, `value` neuer Wert | Schreibt eine beschreibbare Eigenschaft, wie in `set` | keine | v1 |
| 1022 | `Modify` | Objekt oder `House` | `id` Eigenschaft, `arg` Operation (`ModifierOp`), `arg2` Gruppe, `value` Operand, `value2` Frames, `other` optionale Quelle | Fügt einen Modifikator hinzu und gibt ihn zurück, wie in `modify` | keine | v1 |
| 1023 | `RemoveModifiers` | Objekt oder `House` | `arg2` Gruppe, beschränkt auf Eigenschaft `id`, sofern nicht −1 | Entfernt die Modifikatoren dieses Modulursprungs in der Gruppe | keine | v1 |
| 1024 | `SetVar` | Objekt, `House` oder – | `id` Variable, `value` neuer Wert | Schreibt wie in `var_set`. Der Objektbereich verwendet das Zielobjekt. Der Hausbereich verwendet das Ziel `House` (0 wird wie bei `ActionParams.house` aufgelöst). Der globale Bereich ignoriert das Ziel | keine | v1 |
| 1025 | `DetonateWeapon` | Zelle | `id` Waffe, `other` optionale Quelle | Lässt ein Geschoss der Waffe ohne Flug in der Zellenmitte explodieren. Ab 0.6.12 eine vollständige Detonation: Flächenschaden, Strahlung (`RadLevel`) und `ShrapnelWeapon` des Projektils, unter den Bedingungen eines abgefeuerten Geschosses. Ein Objektziel ist das Ziel des Gefechtskopfs: Einer mit eigenem Effekt, etwa `MindControl` oder `Temporal`, wirkt darauf statt Flächenschaden zu verursachen und bleibt bei einer einfachen Zelle wirkungslos. `Parasite` befällt hier nie; `Airburst` und `Cluster` vervielfachen das Geschoss nicht. Nur für Flächenschaden dient `DetonateWarhead` | nativ | v1 |
| 1026 | `DetonateWarhead` | Zelle | `id` Sprengkopf, `value` Schaden, `other` optionale Quelle | Verursacht Flächenschaden durch Sprengköpfe | nativ | v1 |
| 1027 | `CreateProjectile` | Objekt oder Zelle (Ursprung) | 0.6.14: `extra` eine `ProjectileSpec`, `other` Quelle für Tötungs- und Erfahrungspunkte (kann 0 sein), `value` Startgeschwindigkeit in Leptonen pro Frame (0 für die der Waffe) | Erstellt ein Projektil und gibt es an der durch `origin` angegebenen Position zurück, oder 0 bei Fehler. Ohne Waffe (−1) braucht es ein `value`, richtet keinen Schaden an und löst trotzdem `Detonated` aus. Nur Code | nativ | Vorschau |
| 1028 | `DetonateProjectile` | `Projectile` | — | 0.6.14: detoniert sofort an seiner Position | nativ | Vorschau |
| 1029 | `RemoveProjectile` | `Projectile` | — | 0.6.14: entfernt, ohne zu explodieren | keine | Vorschau |
| 1030 | `EndFor` | `House` | `arg` Ergebnis (`Outcome`) | Lässt dieses Haus gewinnen oder verlieren | keine | v1 |
| 1031 | `SetScore` | `House` | `value` Partitur | Legt die Punktzahl fest | keine | v1 |
| 1032 | `AddScore` | `House` | `value` Partitur | Fügt der Partitur hinzu | keine | v1 |
| 1033 | `Log` | — | `text` | Schreibt eine Zeile in das In-Game-Protokoll | keine | v1 |
| 1034 | `Convert` | Objekt | `id` Typ, `value2` Frames (0 für dauerhaft, positiv, um bei Ablauf wiederherzustellen) | Ändert den Typ mithilfe der Ares-Konvertierungsregeln. Mit aktiviertem Phobos folgen auch die Sklaven, der Vorrat an Spawn-Einheiten und die eigenen Phobos-AttachEffects dem neuen Typ (0.6.11). Gegenseitig ausschließend mit Teleportation und Zwangsbewegung | nativ | v1 |
| 1035 | `Push` | Objekt | `cell` Richtungsziel, `value` Abstand in Leptonen (negativ stößt weg; höchstens 2.048; 0 beendet den Stoß), `value2` Frames (1..255; 0 oder weniger für einen pro 64 Leptonen) | Schiebt ein Fahrzeug oder einen Infanteristen auf einem Drive-, Ship-, Walk-, Mech- oder Hover-Locomotor zusätzlich zu seiner Bewegung über den Boden: Jeden Frame bewegt ihn bei der Locomotor-Verarbeitung ohne laufenden Schritt ein Anteil des Abstands wie ein `MoveFrame`-Schritt; ein verweigerter Schritt beendet den Stoß. Ein neuer Stoß ersetzt den alten; Teleportieren, Konvertieren oder Verlassen beendet ihn. Während er läuft, gespeichert und gehasht. `Refused` für andere Objekte und während des Warpens. Nicht in die Luft gestoßen | nativ | Vorschau |
| 1036 | `Module` | Beliebig | `id` Dispatch-Schlüssel, `text` Argumenttext (optional) | Reiht eine Modulaktion für die Modulphase ein. `target` des Datensatzes ist die Zielwahl des Triggers und `args` die String-ID des Argumenttexts. INI-Schreibweise ist `Action=Wasm:name` oder `Action=Wasm:name(target,text)` in benannten Abschnitten, Aktion 1036 in Karten (ohne Argumente) | keine | v1 |
| 1037 | `CreateTeamUnlimited` | `House` | `id` Teamtyp | Startet ein Team und gibt es zurück, ohne Max zu überprüfen, wie Skriptaktion 18 | nativ | später |
| 1038 | `DisbandTeam` | — | `other` Team | Zerstört das Team, zeichnet das Ergebnis des KI-Auslösers auf und gibt seine Mitglieder frei | keine | später |
| 1039 | `AddTeamMember` | Objekt | `other` Team | Tritt einem Team bei, das einer Zulassungskontrolle unterliegt | keine | später |
| 1040 | `RemoveTeamMember` | Objekt | — | Verlässt das aktuelle Team | keine | später |
| 1042 | `RaiseEvent` | Objekt (Objektereignis) oder beliebig (globales Ereignis) | `id` Ereignis-ID. `other`, `value`, `value2`, `house` werden in den Datensatz geschrieben | Löst das Modulereignis `ModuleEvent` aus ([RFC 6h](0001-wasm-extension-modules.md#6h-ini-registration)). `Gone`, wenn das Ziel eines Objektereignisses kein existierendes Objekt ist. Eine nicht registrierte Ereignis-ID ist ein ungültiges Argument. INI-Schreibweise ist `RaiseEvent(target,event name,value,value2)` | keine | v1 |
| 1046 | `DetachAnim` | Objekt | `id` Animation, oder −1 für alle (nur Code: INI nennt eine Animation) | Entfernt die Animationen, die `AttachAnim` dieses Modulursprungs am Objekt hält | keine | Vorschau |
| 1045 | `SetFacing` | Objekt | `value` Körperausrichtung 0..255 | Dreht den Körper über den aktiven Locomotor (mit dessen Rate drehend, wo der Locomotor dreht, schnappend, wo er schnappt). `Refused` ohne Locomotor | keine | Vorschau |

### 5.4 Arten von Client-Aktionen

Mit `client_action(kind, target, params, len)` ausführen. Betrifft nur den lokalen Computer und verwendet `ActionParams`. Der Client sendet Befehle, die lokal auf die vorhergesagte, nur auf dem Client vorhandene Sicht zutreffen; die Simulation nimmt einen Befehl nur an, wenn ihr `house` das lokale Haus und die Einheit in Reichweite ist. Eine solche Einheit ist eine Ansichtseinheit, die Simulation muss sie nie kennen. Die Aktionsergebnisse sind die der Simulation. `BeginPlacement` stammt aus der `PlacementBegan`-Meldung dieser Sitzung, nicht aus einem Clientbefehl. Alle sind `v1` (Phase 2), außer `HomeCamera`, das `later` ist.

| Name | Ziel | Parameter | Wirkung |
| --- | --- | --- | --- |
| `PlaySound` | Zelle oder 0 | `id` Ton | Spielt lokal. Ziel 0 deaktiviert den Positionston |
| `PlaySpeech` | — | `text` EVA-Name | Spielt eine lokale EVA-Rede ab |
| `CenterCamera` | Zelle | `value` Geschwindigkeit | Bewegt die lokale Kamera wie in Aktion 48 |
| `JumpCamera` | Zelle | — | `Camera.jumpTo(cell)` springt zur lokalen Kamera. Die Kartenaktion 112 behält ihren ursprünglichen Lieferumfang |
| `HomeCamera` | — | — | Identisch mit Aktion 145 |
| `Select` | — | `extra` Array von Objekthandles, `value` 1 zum Anhängen | Wählt lokal aus und akzeptiert nur Objekte, die dieser Spieler auswählen kann |
| `FlashObject` | Objekt | `value` Frame | Flasht das Objekt lokal |
| `ShowMessage` | — | `text` Name oder Literal des CSF-Eintrags, `value` Farbe | an |
| `RegisterHotkey` | — | `text` hotkey name, `extra` default key chord as text, e.g. `Ctrl+Alt+K`, with modifiers and key name separated by `+` | Registriert den Hotkey. Holt sich seine ID mit `client_lookup(Hotkey, name)`. Wenn ein Spiel-Hotkey bereits den Standardakkord verwendet, ist die Registrierung ohne Bindung des Akkords erfolgreich und gibt `Refused` zurück. Spiel-Hotkeys haben Priorität |
| `BeginPlacement` | Typ | — | Beginnt das Platzieren eines fertigen Gebäudes aus der Seitenleiste, wie ein Klick auf `Ready` dort. `Refused` bei falschem Haus, falschem Typ, Typ außerhalb des Radars oder solange eine Platzierung läuft |

## 6. KI-Teams <a id="6-ai-teams"></a>

Siehe [RFC 6d](0001-wasm-extension-modules.md#6d-ai). Zu den Teamaktionen gehören 4, 5, 7, 80 und 107 in 5.2 und die Teamaktionen in 5.3. Der Teamstatus wird durch Eigenschaften (7.9) offengelegt.

### 6.1 Definitionen

Siehe [RFC 6d](0001-wasm-extension-modules.md#6d-ai) für die Lese- und Schreibebenen des AI-Dokuments. Verwendet zur Laufzeit die von `lookup(TeamType, name)`, `lookup(ScriptType, name)` und `lookup(AiTrigger, name)` zurückgegebenen IDs und die entsprechenden Typreferenzen.

| Abschnitt | Inhalt | Notizen |
| --- | --- | --- |
| `[TaskForces]` und jede Task Force-Sektion | `Name`, `Group` and entries such as `0=count,type` | Bis zu 6 Einträge |
| `[ScriptTypes]` und jeder Skriptabschnitt | `Name` and entries such as `0=action,argument` | Bis zu 50 Einträge. Aktionsnummern stehen in 6.2 |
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
| 5 | `Guard` | `arg*15` Frame | `SetMission` (`Guard`) |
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
| 46 | `AttackEnemyBuilding` | Typ `arg&0xFFFF`, Modus `arg>>16` | — |
| 47 | `MoveToEnemyBuilding` | Wie oben | — |
| 48 | `ScoutHouses` | — | — |
| 49 | `RegisterSuccess` | Fördert und kennzeichnet das Team als erfolgreich | Team-Eigenschaft `Succeeded` (schreibgeschützt) |
| 50 | `Flash` | Frame | Originalaktion 104 |
| 51 | `PlayAnimation` | Niedrige 16 Bits sind die Animation, hohe 16 Bits die Schleifenanzahl | `SpawnAnim` |
| 52 | `TalkBubble` | Frame | Originalaktion 105 |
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

| Eigenschaft | Wert | Zugriff | Client | Stufe | Notizen |
| --- | --- | --- | --- | --- | --- |
| `Type` | ref (Typ) | R | gesehen (verkleidete Feinde enthüllen den Verkleidungstyp) | v1 | Ändert den Typ mit `Convert` |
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
| `Experience` | int | R | besitzen | v1 | Erhöht mit `AddExperience` |
| `Ammo` | int | W | own | v1 |  |
| `Storage` | int | R | besitzen | v1 | Erz getragen |
| `Transport` | ref | R | besitzen | v1 | Enthält Transport oder Gebäude oder 0. Passagiere findet man mit einer `Transport = t`-Klausel |
| `PassengerCount` | int | R | own | v1 |  |
| `TransportSpaceLeft` | int | R (derived) | own | v1 |  |
| `Team` | ref (Team) | R | sim | später | Mit Teamaktionen beitreten und gehen |
| `Tag` | ref (Tag) | W | sim | später | Das Schreiben eines vorhandenen Tags ersetzt das alte Tag ([RFC 7](0001-wasm-extension-modules.md#7-runtime-triggers-and-tags)) |
| `DisguiseType`, `DisguiseOwner` | ref | R | besitzen | v1 | Die Simulation liest den Ist-Zustand. 0 wenn unverkleidet |
| `Cloaked` | bool | R | own | later |  |
| `Moving` | bool | R | own | v1 |  |
| `Facing` | int 0..255 | R | besitzen | v1 | Rumpfausrichtung, in den gleichen Einheiten wie Karteneinheitenausrichtung und die `ForceFacing` Skriptaktion |
| `TurretFacing` | int 0..255 | W | besitzen | v1 | Turmausrichtung in `Facing` Einheiten. `Unsupported` ohne Turm. Ein Schreibvorgang (0.6.14, Vorschau) startet die Drehung dorthin mit der Drehrate des Turms, innerhalb von `TurretTurnLimit`; das nächste Zielen oder die Rückkehr in die Ruhelage übernimmt. Der Schreibvorgang eines Bots ist `Refused` |
| `Armor` | id (`Armor`) | R | own | later |  |
| `Online` | bool | W | besitzen | v1 | Gebäude, äquivalent zu den Originalaktionen 61 und 62 |
| `Selected` | bool | R | Nur Client | v1 (Phase 2) | Lokale Auswahl. `Unsupported` in der Simulation |
| `Relation` | Aufzählung `Relation` | R (Standpunkt) | besitzen | v1 | Beziehung zum Aussichtspunkt Haus |
| `NearbyEnemyCount` | int | R (abgeleitet, hoch) | besitzen | später | Anzahl der feindlichen Objekte in Sichtweite (`Sight`) |
| `TargetInRange` | bool | R (abgeleitet, hoch) | besitzen | später | Das aktuelle Ziel befindet sich innerhalb der Reichweite der Primärwaffe |
| `CanFireAtTarget` | bool | R (abgeleitet, hoch) | besitzen | später | Kann jetzt auf das aktuelle Ziel schießen |
| `DoorOpen` | bool | W | gesehen | später | Ob die Werksausgangstür geöffnet ist. `Unsupported` für Gebäude ohne Ausgangstür und für andere Objekte. Durch Schreiben wird der angezeigte Zustand geändert, ohne dass die Produktion gestartet oder eine Einheit versendet werden muss |
| `Animating` | bool | W | gesehen | später | Ob die Arbeitsanimation des Gebäudes aktiv ist. `Unsupported` für andere Objekte. Durch Schreiben wird der angezeigte Zustand geändert, ohne dass die Produktion gestartet oder eine Einheit versendet werden muss |
| `Destination` | ref | R | own | v1 | Bewegungsziel (Zelle oder Objekt), oder 0 |
| `WeaponReady` | bool | R | own | v1 | Nachladen der Primärwaffe beendet |
| `Deployed` | bool | R | own | v1 | Entfaltet |
| `UnderConstruction` | bool | R | seen | v1 | Gebäude in seiner Bauanimation |
| `Parasite` | ref | R | own | v1 | Anhaftender Parasit, oder 0 |
| `ControlGroup` | int | R | Nur Client | v1 (Phase 2) | Lokale Kontrollgruppennummer, oder −1. `Unsupported` in der Simulation |
| `Visible` | bool | R (Standpunkt) | own | v1 | Das Aussichtspunkthaus kann es in diesem Moment sehen: Nebel, Tarnung und Aufdeckung im Einklang mit dem Client dieses Spielers ([RFC 6i](0001-wasm-extension-modules.md#6i-driving-a-house)) |
| `Engage` | Aufzählung `EngageResult` | R (Standpunktobjekt, abgeleitet, hoch) | own | v1 | Ob das Aussichtspunktobjekt als Schütze es treffen kann. Der Standpunkt muss ein Objekt sein, sonst `Unsupported`. Nutzt die Feuererlaubnis und Schadensprüfungen der Engine |
| `ImageOverride` | ref (Typ) | W | seen | Vorschau | Der TechnoType, als der das Objekt gezeichnet wird, 0 für seinen eigenen: Modell oder Infanteriebild, Palette und Hausfarbe wie die dieses Typs; was das Objekt ist und tut, bleibt sein eigenes. Nur ein Typ der Kategorie des Objekts, kein Gebäude; ein anderer gibt `Refused` zurück. Bleibt durch eine Konvertierung erhalten, fällt weg, wenn das Objekt das Spiel verlässt. Gespeichert und gehasht. Ein Infanteriebild zeichnet mit den `Sequence=`-Frames der eigenen Grafik des Objekts, daher kann eine andere Sequenz in manchen Posen einen falschen Frame oder keinen zeigen |
| Veränderbare Eigenschaften | Siehe 7.2 |  |  |  | Modifizierbar |

<a id="72-modifiable-properties"></a>
### 7.2 Veränderbare Eigenschaften

Basiswerte stammen vom Typ oder einem Standardwert. Modifikatoren bestimmen den Effektivwert ([RFC 6c](0001-wasm-extension-modules.md#6c-objects-properties-and-modifiers)). Eigenschaften mit einem Phobos-Schlüssel verwenden die Phobos-Kompositionsregeln. Schreibt nur mit `modify` (`set` gibt `Refused` zurück). Sofern nicht anders angegeben, lautet der Clientzugriff `own`.

| Eigenschaft | Wert | Basiswert | Zulässige Vorgänge | Bedeutung | Phobos-Schlüssel | Stufe |
| --- | --- | --- | --- | --- | --- | --- |
| `ArmorMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Eingehender Schadensmultiplikator | `ArmorMultiplier` (Sprengkopffilter wie `.AllowWarheads` und `.DisallowWarheads` gelten nur für Phobos-Effekttypen) | v1 |
| `TargetArmor` | ID (`Armor`) | Rüstung des Typs | Überschreiben | Rüstung, die zur Zielauswahl, Bedrohungsbewertung, Waffenauswahl und Feuererlaubnis verwendet wird. Hat keinen Einfluss auf die Schadensregulierung. | — | Vorschau |
| `FirepowerMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Feuerkraftmultiplikator | `FirepowerMultiplier` | v1 |
| `SpeedMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Geschwindigkeitsmultiplikator | `SpeedMultiplier` | v1 |
| `ROTMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Körperdrehrate (`ROT=` der PrimaryFacing) von Fahrzeugen, Schiffen und Gebäuden. Wird angewandt, wenn sich die Modifikatoren des Objekts ändern, eine laufende Drehung behält also ihren Endframe. Nicht für Türme, Flugzeuge oder Jumpjets | — | Vorschau |
| `ROFMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Feuerratenmultiplikator | `ROFMultiplier`, `ROFMultiplier.ApplyOnCurrentTimer` | v1 |
| `WeaponRangeMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Reichweite | `WeaponRange.Multiplier` | v1 |
| `WeaponRangeExtra` | Lepton | 0 | Addieren, multiplizieren, überschreiben | Reichweite | `WeaponRange.ExtraRange` | v1 |
| `TargetPriorityMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Zielprioritätsmultiplikator (verwendet mit `TargetChanged`) | — | später |
| `CritMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Kritischer Treffer | `Crit.Multiplier` | später |
| `CritExtraChance` | behoben | 0 | Addieren, multiplizieren, überschreiben | Kritischer Treffer | `Crit.ExtraChance` | später |
| `DamageReceivedExtra` | int | 0 | Addieren, multiplizieren, überschreiben | Flache Anpassung des eingehenden Schadens | — | später |
| `ReflectDamagePercent` | behoben | 0 | Hinzufügen | Reflektierter Schaden | `ReflectDamage`, `ReflectDamage.*` | später |
| `RevengeWeapon` | id (Waffe) | −1 | Überschreiben | Rachewaffe | `RevengeWeapon`, `RevengeWeapon.*` | später |
| `PrimaryWeapon`, `SecondaryWeapon` | id (Waffe) | Waffe des Typs | Überschreiben; eine ID, die die Regeln nicht kennen, ergibt `NotFound` | 0.6.14: ersetzt die Waffe im eigenen Platz des Objekts auf jedem Rang, für Waffenwahl, Reichweite, Feuern und Salven; der Platz behält die Mündungsposition des Typs. Lesen liefert die verwendete Waffe, −1 für keine. Garnisons-, Schützen- (`WeaponCount=`) und Ladeplätze außer 0 und 1 bleiben. Eine Waffe, die einen dem Objekt fehlenden Manager braucht (Gedankenkontrolle, Chrono-Auslöschung, Parasit, Spawner, Luftschlag), bewirkt damit nichts | — | Vorschau |
| `Unkillable` | bool | 0 | Überschreiben | Verhindert den Tod | `Unkillable` | später |
| `Cloakable` | bool | Typ ist `Cloakable` | Überschreiben | Tarnung | `Cloakable` | v1 |
| `ForceDecloak` | bool | 0 | Überschreiben | Tarnung | `ForceDecloak` | v1 |
| `DisableWeapons` | bool | 0 | Überschreiben | Deaktiviert das Feuern | `DisableWeapons` | v1 |
| `DisableTargeting` | bool | 0 | Überschreiben | 0.6.14: Das Objekt wählt kein Ziel und erwidert kein Feuer. Sein gehaltenes Ziel und Angriffsbefehle bleiben | — | Vorschau |
| `Selectable` | bool | 1 | Überschreiben | 0.6.14: 0 hebt die Auswahl des Objekts auf und verhindert sie | — | Vorschau |
| `IgnoreOrders` | bool | 0 | Überschreiben | 0.6.14: ignoriert Spieler- und Modulbefehle. Sein Teil eines Befehls wird mit `IgnoresOrders` abgelehnt; die anderen Einheiten des Befehls gehorchen. Spätere Abschnitte eines schon laufenden geplanten Pfads werden nicht abgelehnt | — | Vorschau |
| `Targetable` | bool | 1 | Überschreiben | 0.6.14: 0 verhindert, dass es als Ziel gewählt, befohlen oder beschossen wird. Schüsse im Flug und Flächenschaden treffen weiterhin | — | Vorschau |
| `TurretIdleFacing` | int 0..255 | −1 (keine) | Überschreiben | 0.6.14: Ruhelage des Turms einer Einheit, in `Facing` Einheiten im Uhrzeigersinn vom Rumpf aus. Ohne Modifikator liest es −1, und der Turm ruht nativ (zum Bewegungsziel hin, sonst in Rumpfrichtung) | — | Vorschau |
| `TurretTurnLimit` | int 0..128 | 128 | Überschreiben | 0.6.14: größter Winkel zwischen Turm und Rumpf einer Einheit, in `Facing` Einheiten, zu beiden Seiten; 128 ist frei, 0 stellt den Turm nach vorn fest. Eine stehende Einheit dreht den Rumpf, um ihr Ziel in den Bereich zu bringen; ein drehender Rumpf nimmt den Turm mit. Eine Einheit im Panzerbunker, eine aufgestellte und ein Typ mit festem Rumpf halten den Rumpf still. Gebäude haben keinen Rumpf und ignorieren es | — | Vorschau |
| `PenetratesForceShield` | bool | 0 | Überschreiben | Durchdringt Kraftschilde | `PenetratesForceShield` | später |
| `ImmunityFlags` | Maske | Immunitäten des Typs | Überschreiben | Immunitätsbits: 0 Gedankenkontrolle, 1 Strahlung, 2 Gift, 3 Hellseher, 4 Chrono, 5 EMP, 6 Berserker | — (Ein Nullmultiplikator mit `ArmorMultiplier.AllowWarheads` deckt einige Fälle ab) | später |
| `TintColor` | int (RGB) | 0 | Überschreiben | Tint, Clientzugriff `seen` | `Tint.Color` | später |
| `TintIntensity` | behoben | 0 | Hinzufügen | Tint, Clientzugriff `seen` | `Tint.Intensity`, `Tint.Cumulative` | später |
| `LaserTrailType` | id | −1 | Überschreiben | Laserspur, Clientszugang `seen` | `LaserTrail.Type` | später |
| `PowerOutage` | bool | 0 | Überschreiben | Stromausfall im Haus (Hauseigentum, 7,5) | — | später |
| `BuildTimeMultiplier` | behoben | 1,0 | Addieren, multiplizieren, überschreiben | Bauzeiten eines Hauses (Hauseigenschaft, 7.5): skaliert `Time_To_Build` mit Abschneiden; eine Änderung gibt den laufenden Bauten des Hauses sofort ihre neue Rate. Ein Schritt pro Frame (54 Frames ein Bau) bleibt das Schnellste; für sofortige Bauten `InstantProduction` nutzen | — | Vorschau |

Angehängte Animationen, zeitgesteuerte Konvertierungen, Stöße und Teleportation stehen unter `AttachAnim`, `Convert`, `Push` und `Teleport` in [5.3](#53-atomic-actions).

**Phobos AttachEffect-Schlüssel** sind schreibgeschützt, wenn Phobos aktiviert ist, folgen der Implementierung beim Phobos-Commit `31ae9f85` und werden pro Instanz vom AttachEffect-Eigentümer behandelt. Sie sind keinen Modifikatoren zugeordnet.

| Phobos-Schlüssel | Bedeutung |
| --- | --- |
| `Duration`, `AttachEffect.DurationOverrides` | Instanzdauer, negativ für unbegrenzt. Bei einer Aktualisierung ohne Überschreibung bleibt die Instanz erhalten. Zählt herunter, wenn das Objekt an der Reihe ist, und pausiert außerhalb der Karte, eingefroren oder in einem Transportmittel. |
| `Cumulative=no`, `AttachEffect.ReplaceLongerDuration` | Eine Instanz pro Typ. Aktualisiert, wenn die neue Dauer nicht kürzer ist oder ein Ersatz zulässig ist. |
| `Cumulative`, `Cumulative.MaxCount` | Stapel pro Typ, standardmäßig unbegrenzt. Wenn die Instanz voll ist, aktualisiert die berechtigte Instanz mit der kürzesten verbleibenden Zeit. |
| `AttachEffect.CumulativeSourceMaxCount` | Stapel pro (Aufrufer, Quellsprengkopf oder Objekt) |
| `AttachEffect.CumulativeRefreshAll`, `.OnAttach`, `AttachEffect.CumulativeRefreshSameSourceOnly` | Aktualisiert alle berechtigten Instanzen. Mit `.OnAttach` aktualisieren und sogar unterhalb der Obergrenze hinzufügen. Standardmäßig wird nur die gleiche Quelle aktualisiert. |
| `AttachEffect.Delays`, `AttachEffect.InitialDelays`, `AttachEffect.RecreationDelays` | Erholungsverzögerung nach Ablauf, anfängliche Verzögerung und Erholungsverzögerung nach Entfernung. Keine ist eine Abklingzeit. |
| `Groups`, `RemoveTypes`, `RemoveGroups` | Beschriftungen und Entfernung, keine Modifikator-Ausschlussgruppen. Sprengköpfe werden vor dem Entfernen befestigt. |
| `RequiredGroups`, `DisallowedGroups`, `IgnoreFromSameSource`, `SameSourceOnly` | Waffenzielfilter, die sich nicht auf die Anwendung auswirken |
| `AllowTransfer`, `AllowTransfer.Convert`, `AttachEffects.AttachOnOwnerChange` | Betrifft nur Phobos-Effekte |
| `PenetratesIronCurtain`, `Powered`, `DiscardOn`, `DiscardOn.*` | Instanzaufnahme, Aktivität und Entfernung |
| `ExpireWeapon*`, `Animation*`, `CumulativeAnimations*` | Instanzenablaufwaffen und Animationen |

Eigenschaften mit einem Bindestrich in der Phobos-Spalte werden verfügbar, wenn die Modulfunktion aktiviert ist ([RFC 14](0001-wasm-extension-modules.md#14-project-contract)).

### 7.3 Modifikatoren

Das von `modify` zurückgegebene Handle läuft bei Entfernung oder Ablauf ab. Alle Eigenschaften sind `R`, Client `sim`, Ebene `v1`. Listet Modifikatoren in der Einfügereihenfolge mit `find` auf (Geltungsbereich `Modifiers`, Klausel `Target = ref`).

| Eigenschaft | Wert | Notizen |
| --- | --- | --- |
| `Target` | ref | Geändertes Objekt oder Haus |
| `Property` | int | Eigenschafts-ID |
| `Op` | enum `ModifierOp` |  |
| `Value` | int | Wert wie angegeben |
| `Remaining` | Frame | Verbleibende Frames, −1 für unbegrenzt |
| `Source` | ref | Quellobjekt, möglicherweise 0 |
| `Group` | int | 0 bedeutet nicht gruppiert |
| `Origin` | Aufzählung `Source` | Sein Ursprung: Mod-, Map- oder INI-Verhalten. Phobos-Effekte sind keine Modifikatoren. |

### 7.4 Projektile

Alle sind Vorschau. Eine Projektilreferenz ist ein Objekt-Handle (Art 0), das sich die Erstellungsseriennummer mit den Einheiten teilt. `find` listet sie über den Bereich `Projectiles` auf (0.6.14, [8.2](#82-search-scopes-find)).

| Eigenschaft | Wert | Zugriff | Client |
| --- | --- | --- | --- |
| `Type` | ref (Projektiltyp) | R | gesehen |
| `Category` | Aufzählung `Category`, immer `Projectile` | R | gesehen |
| `X`, `Y`, `Z` | Lepton | R | gesehen |
| `VX`, `VY`, `VZ` | feste Geschwindigkeit mit 16 Bruchbits, in Leptonen pro Frame | R | besitzen |
| `Source` | ref | R | besitzen |
| `Target` | ref. Ein Schreibvorgang (0.6.14) nimmt ein Objekt oder eine Zelle; 0 ist `Refused` | W | besitzen |
| `Data0`, `Data1` | int, 16 Byte Moduldaten. `Data0` enthält die Bytes 0..7 und `Data1` die Bytes 8..15, Little-Endian. Gespeichert und in den Hash aufgenommen | W | sim |

### 7,5 Häuser

| Eigenschaft | Wert | Zugriff | Client | Stufe | Notizen |
| --- | --- | --- | --- | --- | --- |
| `Name` | string | R | all | later |  |
| `Country` | ref (Ländertyp) | R | alle | v1 | Mehrere Häuser können sich ein Land teilen. Seitenverzeichnis nach Haus |
| `Side` | int | R | all | later |  |
| `Index` | int | R | alle | v1 | Haus-Array-Index |
| `Money` | int | R | besitzen | v1 | Ändert mit `AddMoney` |
| `PowerOutput`, `PowerDrain` | int | R | own | v1 |  |
| `LowPower` | bool | R | own | v1 |  |
| `TechLevel` | int | R | own | v1 |  |
| `IsDefeated`, `IsHuman`, `IsCivilian` | bool | R | all | v1 |  |
| `Kills`, `Losses` | int | R | besitzen | später | Statistik |
| `AiTriggersActive` | bool | W | sim | später | Wie die Originalaktionen 74 und 75 |
| `IgnorePrerequisites` | bool | W | own | Vorschau | 0.3.0: CanBuild überspringt Techlevel-, Länder- und Voraussetzungsschranken für das Haus, wie Tech All des Entwicklertrainers; Raumbanne, Modulverweigerungen und das Baulimit gelten weiter. Eine Änderung fordert die Techtree-Prüfung des Hauses an. Ein Wert pro Haus, je nachdem, welche Quelle zuletzt schrieb. Gespeichert und gehasht |
| `InstantProduction` | Maske (`Factory.<Kind>`-Reihenfolge: Bit 0 `Building` … Bit 5 `Aircraft`) | W | own | Vorschau | 0.3.0: Die laufenden Bauten dieser Arten beendet das Haus im Factory-Durchlauf, jeden Schritt bezahlt; eine zu kleine Kasse hält sie wie ein Schritt, angehaltene oder ausgesetzte Bauten warten. Gespeichert und gehasht |
| `BuildTimeMultiplier` | behoben | R | own | Vorschau | 0.3.0: der zusammengesetzte Hausmodifikator (7.2), 1,0 ohne einen |
| `ControlDomains` | Maske (`Domain`) | W | sim | v1 | Beanspruchte Domänen ([RFC 6i](0001-wasm-extension-modules.md#6i-driving-a-house)). `Refused` für ein menschliches Haus, ein besiegtes Haus oder ein von einem anderen Modul beanspruchtes Bit. Gespeichert und gehasht |
| `Factory.<Kind>.Type` | ref | R | own | v1 | `<Kind>` ist `Building`, `Defense`, `Infantry`, `Vehicle`, `Naval` oder `Aircraft`. Typ in Produktion, oder 0 |
| `Factory.<Kind>.Progress` | int 0..100 | R | own | v1 |  |
| `Factory.<Kind>.Ready` | bool | R | own | v1 | Fertig, wartet auf Platzieren oder Ausgang |
| `Factory.<Kind>.Queued` | int | R | own | v1 | Zahl der eingereihten Einträge |
| `Relation` | Aufzählung `Relation` | R (Standpunkt) | alle | v1 | Beziehung zum Betrachterhaus |
| `PowerOutage` | bool | R | besitzen | später | Modifizierbar (7.2) |

### 7,6 Zellen

| Eigenschaft | Wert | Zugriff | Client | Stufe | Notizen |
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
| `Zone.<MovementZone>` | int | R | all | v1 | Nummer des zusammenhängenden Bereichs für diese Bewegungszone: zwei Zellen mit gleicher Nummer sind wechselseitig erreichbar. Eine pro `MovementZone` |
| `Obstructed` | bool | R | seen | v1 | Von einem Gebäude, einer Mauer oder einer unpassierbaren Überlagerung belegt |

<a id="77-types-and-rules"></a>
### 7.7 Typen und Regeln

Typisierte Formen allgemeiner INI-Schlüssel (geparste Werte). Verwendet `rules_get` für andere ([RFC 8](0001-wasm-extension-modules.md#8-changing-rules)). Der Client-Zugriff ist `all`. Alle sind während eines Spiels in Version 1 schreibgeschützt. Siehe [section 9](#9-version-1-inventory) für Stufen.

| Eigenschaft | Wert | Typ | Zugriff |
| --- | --- | --- | --- |
| `Name` | Zeichenfolge | Jeder Typ | R |
| `Category` | Aufzählung `Category` | TechnoType | R |
| `Buildable` | bool | TechnoType | R (Standpunkt), das Aussichtspunkthaus erfüllt die Voraussetzungen |
| `Enabled` | bool | KI-Trigger | W, aktivieren oder deaktivieren |

In den nächsten beiden Tabellen haben Schlüssel mit einem Werttyp während einer Übereinstimmung eine Eigenschaft mit demselben Namen, `R`. Listen- und Zeichenfolgenschlüssel verwenden nur `rules_get` und `rules_set`.

**Spätere Zulassungslistenkandidaten** (schreibgeschützt in Version 1, jeder Schlüssel muss zuerst die Bedingungen in [RFC 8](0001-wasm-extension-modules.md#8-changing-rules) erfüllen):

| Typ | Eigenschaft (Schlüssel) | Vorhandene Objekte | Notizen |
| --- | --- | --- | --- |
| Weapon | `Damage` int, `ROF` frames, `Burst` int, `MinimumRange` lepton | Use the new value on next use |  |
| Waffe | `Range` Lepton | Wie oben | Nur für Projektile mit `ROT>0`. Bei `ROT=0` sind Schreibvorgänge auf `on_rules` beschränkt |
| Sprengkopf | `Verses` | Wie oben | Liste, schreibt nur über `rules_set` |
| Sprengkopf | `CellSpread` Lepton, `PercentAtMax` fest, `Wall`, `Wood`, `Sparky`, `Fire`, `Conventional`, `Rocker` bool, `InfDeath` int | Wie oben | `AnimList` uses only `rules_set` |
| TechnoType | `BuildTime`-class multipliers fixed | Computed on demand |  |
| TechnoType | `Speed` int (INI-Wert) | Konvertieren bei Bedarf | Überprüft den Zustand jeder Fortbewegungsart |
| TechnoType | `Soylent` int, `Selfhealing`, `Explodes` bool, `VeteranAbilities`, `EliteAbilities` | Gleich | Fähigkeitslisten verwenden nur `rules_set` |
| TechnoType | `Power` int | Berechnet die Leistung für jedes Haus neu, das den Typ | besitzt |
| Global | Numerische Felder in `[General]`, `[CombatDamage]` und `[AudioVisual]` | Wie oben | Globale Regeln verweisen auf Eigenschaften oder `rules_set`. Ganzzahlen verwenden int, feste Dezimalzahlen, Zellabstände Lepton und Zeitrahmen. Wiederholt jede Frame-Konvertierung |

**Bei der Erstellung auf jedes Objekt kopiert** (schreibgeschützt, bis eine Richtlinie für vorhandene Objekte für die Zulassungsliste angegeben wird)

| Schlüssel | Erforderliche Richtlinie |
| --- | --- |
| `Cost` int | Bezahlte Produktion läuft und Rückerstattungen: Andernfalls wird durch eine Stornierung nach einer Preisänderung Geld generiert |
| `ROT` int | Aktualisiert den gegenüberliegenden Controller jedes Objekts |
| `Crushable` bool | Aktualisiert die Kopie jedes Objekts |
| `Strength` int | Gesundheitspunkte oder Gesundheitsanteil erhalten |
| `Sight` int (Zellen) | Aktualisiert jedes Objekt und seinen angezeigten Bereich |
| `Ammo`, `InitialAmmo` int | Ändert die Kapazität jedes Objekts |
| `Storage` int | Kapazität aktualisieren |
| `Passengers`, `SizeLimit` int | Kapazität aktualisieren und Überlaufbehandlung definieren |
| Phobos `AttachEffect.*` auf einem Typ | Betrifft nur neue Objekte |

**Nur in `on_rules`** (`W(rules)`)

| Schlüssel | Alternative im Spiel |
| --- | --- |
| Weapon `Range`, `[General] Gravity`, projectile `ROT`, `Floater`, Phobos projectile `Gravity` |  |
| `Primary`, `Secondary`, `Weapon{n}`, `EliteWeapon{n}`, `OccupyWeapon`, weapon `Warhead`/`Projectile` | Verwendet die Modifikatoren `PrimaryWeapon` und `SecondaryWeapon` für einzelne Objekte |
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

| Eigenschaft | Wert | Zugriff | Client | Stufe |
| --- | --- | --- | --- | --- |
| `Frame` | int | R | alle | v1 |
| `Difficulty` | Aufzählung `Difficulty` | R | alle | v1 |
| `GameMode` | Zeichenfolge | R | alle | später |
| `PlayerCount` | int | R | alle | v1 |
| `MissionTimer` | Frame | R | alle | v1 (Änderung mit Standardaktionen 23 bis 27) |
| `MissionTimerRunning` | bool | R | alle | v1 |
| `AmbientLight` | int | R | alle | v1 |
| `IonStormActive` | bool | R | alle | v1 |
| `GameSpeed` | int | R | alle | v1 |
| Numerische globale Schlüssel | Siehe 7.7 | R | alle | später |

`GameSpeed` verwendet die Spielgeschwindigkeitsstufen der Spieloptionen. In Version 1 schreibgeschützt.

### 7.9 Auslöser, Tags, Teams und Superwaffen

Der Clientzugriff ist `sim` für Trigger, Tags und Teams und `own` für Superwaffen.

| Referenz | Eigenschaft | Wert | Zugriff | Stufe | Notizen |
| --- | --- | --- | --- | --- | --- |
| Auslöser | `Enabled` | bool | W | v1 | Das Schreiben von 1 entspricht der Standardaktion 53, das Schreiben von 0 für Aktion 54. Betrifft jede Instanz |
| Auslöser | `House` | ref | R | v1 | 0 wählt das Haus des Subjekts zum Schusszeitpunkt aus oder das neutrale Haus, wenn kein Subjekt vorhanden ist |
| Trigger | `Repeat` | enum `TagRepeat` | R | v1 |  |
| Auslöser | `MapId` | Zeichenfolge | R | später | Kartentrigger-ID. Sucht nach einer `MapId`-Klausel in `find` |
| Tag | `MapId` | string | R | later |  |
| Tag | `Repeat` | enum `TagRepeat` | R | later |  |
| Team | `Type` | ref (TeamType) | R | later |  |
| Team | `House` | ref | R | later |  |
| Team | `Script` | ref (ScriptType) | W | später | Ändert das Skript des laufenden Teams |
| Team | `Cursor` | int | W | später | Skriptcursor. Das Schreiben springt zu dieser Zeile |
| Team | `Succeeded` | bool | R | later |  |
| Team | `MemberCount` | int | R | später | Listet Mitglieder auf, die `find` mit einer `Team = t`-Klausel verwenden |
| Superweapon | `Type` | ref | R | later |  |
| Superweapon | `Owner` | ref | R | later |  |
| Superweapon | `Ready` | bool | R | later |  |
| Superwaffe | `ChargePercent` | int | W | später | Identisch mit Originalaktion 129 |
| Superwaffe | `RechargeTime` | Frame | W | später | Identisch mit Originalaktion 132 |

<a id="710-client-nodes"></a>
### 7.10 Client-Knoten

Referenzen nur für Clients, beschreibbar mit `client_set` und `client_set_bytes`. Sie haben keine Simulationsdarstellung.

**Knotenarten** (`NodeKind`). Version 1 kann `Text`, `Button`, `Row`, `Column`, `Image`, `Bar` und `List` erstellen. Nur INI erstellt ein `CameoGrid`: Module können es finden und lesen und seine gemeinsamen Eigenschaften und `ItemTooltips` schreiben, und `client_node_create(CameoGrid)` gibt `Unsupported` zurück. Koordinaten sind Seitenleistenpixel in der Seitenleiste und Bildschirmpixel im Schlachtfeld und Overlay.

| Art | `Type` in `veraui.ini` | Stufe |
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

**Knoteneigenschaften** sind beschreibbar, sofern nicht anders angegeben. Verwendet `client_set_bytes` für `string` und `bytes`.

| Eigenschaft | Wert | Gilt für | Notizen |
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
| `ItemProgress` | Bytes | `CameoGrid` | `later`. Ein `i32` pro Eintrag in der Reihenfolge `Items`: 0..100, −1 für keine |
| `ItemTooltips` | Zeichenfolge | `CameoGrid` | Ein `typeName=extra text` pro Zeile, angehängt an den Tooltip des Typs. Auch auf nativen Grids beschreibbar |
| `Fill` | int | `Bar` | 0..100 |
| `Anchor` | ref (Objekt) | `Decoration` | Angehängtes Objekt. Versteckt die Dekoration, wenn das Objekt unsichtbar ist |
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

| Referenz | Eigenschaft | Wert | Zugriff | Stufe |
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

| # | Art | Suchziel oder spezieller Rückgabewert |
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
| 0 | `Objects` | Einheiten- und Gebäudegriffe (Projektile haben Bereich 9) | Erstellungssequenz | gesehen |
| 1 | `Houses` | Hausgriffe | Befehl der Hausanordnung | alle |
| 2 | `Cells` | Zellverweise | Zellindex (zuerst y, dann x) | Für den lokalen Player sichtbare Zellen |
| 3 | `Types` | Ein Platzhalter `type` gibt jede Typreferenz dieser Namensart zurück. Ein bestimmter Typ gibt nur diesen Typ zurück. Null ist ein ungültiges Argument. Verwendet eine `Buildable=1`-Klausel, um baubare Typen aufzulisten, oder eine `Category`-Klausel, um Infanterie, Fahrzeuge, Flugzeuge oder Gebäude auszuwählen | Typ-ID | alle |
| 4 | `Teams` | Teamgriffe | Erstellungssequenz | sim |
| 5 | `Triggers` | Abzugsgriffe | Erstellungssequenz | sim |
| 6 | `Tags` | Tag-Griffe | Erstellungssequenz | sim |
| 7 | `Modifiers` | Modifikatorgriffe | Anzeigenauftrag | sim |
| 8 | `SuperWeapons` | Superwaffengriffe | Erstellungssequenz | besitzen |
| 9 | `Projectiles` | 0.6.14: Projektilgriffe; `type` ist ein Projektiltyp, `owner` das Haus der Quelle | Erstellungssequenz | sim |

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

**Befehle** (`Command` und die Felder von `Order`, für `order` und `client_send_order`). Mit „-“ gekennzeichnete Felder sind Null. Eine Befehl, die gegen diese Tabelle verstößt, gibt `Refused` zurück. Informationen zu den Stufen stehen in Abschnitt 9.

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

`UndeployBuilding` baut ein Gebäude wieder zu seiner `UndeploysInto=`-Einheit ab, wie es der Abbau-Klick des Spielers tut. Ein Bauhof baut nur für den Spieler seines Hauses ab, und nur in einem Mehrspielerspiel mit eingeschalteter MCV-Neuverlegung; ein `order` zählt als Befehl dieses Spielers, wenn ein Modul die `Production` des Hauses beansprucht, wie es ein Bot auf seinem Platz tut (0.6.8). `Scatter` bewegt Einheiten ein kurzes Stück zur Seite, wie es die Scatter-Taste tut. `TogglePrimaryFactory` schaltet das primäre Flag einer Fabrik um, ebenso wie das Klicken auf eine Fabrik, die nicht primär ist. `Enter` steigt in einen Transporter ein oder betritt einen Bunker, ein Reparaturdepot, eine Raffinerie oder eine Mühle, genau wie das Klicken darauf.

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
