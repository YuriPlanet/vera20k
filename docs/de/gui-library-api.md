---
layout: default
title: "wgpu-gui: reservierte Schnittstellenbibliotheks-API (v6)"
lang: de
---

# wgpu-gui: reservierte Schnittstellenbibliotheks-API (v6)

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Status: Entwurf v6. Zu Änderungen gegenüber Version 5 siehe §18. v6 füllt die Lücken in der Typ- und Attributtabelle, die durch die Blindprüfung von v5 entstanden sind, und trifft eine Entscheidung für jede Regel- und Designlücke.

Die aktuelle Implementierung finden Sie unter [`vera20k-gui`](../../crates/gui/src/lib.rs). Das Spiel wird von `Gui` verwaltet: Von ihm stammen der Knotenbaum und das Layout jeder Ebene. Der Host verwendet [`HudPaint`](../../src/render/hud_paint.rs), um Zeichenbefehle in Rendering-Instanzen umzuwandeln. Einheitenstatusleisten werden von [Statusvorlagen](../../crates/gui/src/status.rs) und [spielseitige Datenadapter](../../src/app/presentation/health_templates.rs) generiert. Siehe §8.10 für Treffer und Zeigerrouting für Spielsteuerungen. Die übrigen Kapitel geben den Entwurf wieder; die eigentliche Rust-Schnittstelle unterliegt dem Quellcode.

Diese Bibliothek wird aus vera20k extrahiert und verwendet einen beibehaltenen Knotenbaum zur Beschreibung der Schnittstelle, der alle Schnittstellenfunktionen der aktuellen Engine abdeckt. Sie steht im Einklang mit zwei bestehenden Designs:

- `docs/en/interface-layout.md`: Das vom Modulautor verwendete `veraui.ini`-Format, die Schlüsselnamen bleiben lange stabil;
- `docs/en/rfcs/0001-wasm-extension-modules*.md`: UI-Baum, Knotentyp und `client_*` Schnittstelle des Client-WASM-Moduls.

## 0. Beweise und Zustimmung

- Der Codenachweis stammt aus der schreibgeschützten Analyse des aktuellen `main`, die Zeilennummer wird als `Datei:Zeile` geschrieben und muss vor dem Schreiben überprüft werden.
- Rust-Signaturen beschreiben nur die Semantik, keinen endgültigen kompilierbaren Code.
- Der Text verwendet nur die Methoden- und Eigenschaftsnamen, die in den Tabellen in §2.1 und §2.3 aufgeführt sind.

## 1. Ziele und Nichtziele

Ziel:

1. Beibehalten: Die Schnittstelle ist ein persistenter Knotenbaum und die Knoten haben stabile `NodeId`-Werte und werden vom Host hinzugefügt, gelöscht und geändert.
2. Deckt alle vorhandenen Schnittstellen ab: Hauptmenü und Dialogfeld, Spieleinstellungen, Online-Lobby, Optionen, Punktestand, innere Seitenleiste des Spiels, Nachrichten, Timer, Banner, Eingabeaufforderungsfelder, Minikarten und vom Spieler angepasste Layouts.
3. Zwei Layout-Eingänge: Rust-Code (`NodeSpec`) und Layout-Datei (`veraui.ini` Syntax). Beide erzeugen denselben `NodeSpec` Baum.
4. Die RFC-Client-Schnittstelle ist die ABI-Übersetzungsschicht dieser API (§15).
5. Das Rendern geht an wgpu; Host besitzt Fenster, `Device`, `Queue` und `Renderer`.

Nichtziele: Fenster und Ereignisschleifen, Spielregeln und Simulation, Ressourcendekodierung, online, Startvorgang, Seeds und Kartenspeicher.

## 2. Kern-API

### 2.1 `Gui` und Host-Schleife

```rust
pub struct Gui { /* node tree, dialog stack, animations, event queue, layout table; holds no GPU objects */ }

impl Gui {
    pub fn new(theme: Theme, assets: Box<dyn Assets>, text: Box<dyn TextSource>) -> Gui;

    // Nodes
    pub fn create(&mut self, kind: NodeKind, parent: Option<NodeId>, owner: Owner) -> Result<NodeId, Refused>;
    pub fn create_tree(&mut self, spec: &NodeSpec, parent: Option<NodeId>) -> Result<NodeHandle, Refused>;
    pub fn remove(&mut self, id: NodeId) -> Result<(), Refused>;          // cascading removal
    pub fn find(&self, name: &str) -> Option<NodeId>;                     // the Name in the layout
    pub fn parent(&self, id: NodeId) -> Option<NodeId>;
    pub fn children(&self, id: NodeId) -> &[NodeId];

    // properties (dispatched by Prop, §2.3)
    pub fn set(&mut self, id: NodeId, prop: Prop, value: Value) -> Result<(), Refused>;
    pub fn get(&self, id: NodeId, prop: Prop) -> Result<Value, Refused>;
    pub fn set_anchor(&mut self, id: NodeId, anchor: Anchor) -> Result<(), Refused>;
    pub fn set_custom(&mut self, id: NodeId, draw: CustomDraw) -> Result<(), Refused>;  // §12.6

    // bindings: one name may bind to several nodes (§7.4)
    pub fn bind(&mut self, name: &str, value: BoundValue);

    // focus (§8.4)
    pub fn set_focus(&mut self, id: NodeId) -> Result<(), Refused>;
    pub fn focus(&self) -> Option<NodeId>;
    pub fn focus_rect(&self) -> Option<Rect>;                              // IME area

    // Listen und Chat (§5.3, §5.4)
    pub fn row_rect(&self, id: NodeId, row: u32) -> Option<Rect>;
    pub fn chat_append(&mut self, id: NodeId, line: ChatLine) -> Result<(), Refused>;
    pub fn chat_clear(&mut self, id: NodeId) -> Result<(), Refused>;

    // dialogs (§6)
    pub fn push_dialog(&mut self, spec: DialogSpec) -> Result<DialogHandle, Refused>;
    pub fn pop_dialog(&mut self, id: DialogId, result: ModalResult) -> Result<(), Refused>;
    pub fn dialog_root(&self, id: DialogId) -> Option<NodeId>;

    // animations (§9.2)
    pub fn animate(&mut self, id: NodeId, anim: Anim) -> Result<AnimId, Refused>;
    pub fn cancel_anim(&mut self, anim: AnimId);                           // emits no completion event

    // input (§8)
    pub fn input(&mut self, event: InputEvent, ui_now: Instant) -> InputResult;

    // time (§9.1)
    pub fn update(&mut self, ui_now: Instant, game_now: GameTime);

    // events (§10)
    pub fn drain_events(&mut self) -> Vec<UiEvent>;

    // layout (§11)
    pub fn layout(&mut self, viewport: Viewport);
    pub fn load_layout(&mut self, side: &SideId, mod_file: &LayoutFile, player: Option<&LayoutFile>) -> LayoutOutcome;  // zeichnet die Mod-Baseline auf und mischt die Spieler-Overlay (§11.6, §11.7)
    pub fn begin_edit(&mut self, side: &SideId) -> Result<(), Refused>;    // edit mode (§11.6)
    pub fn end_edit(&mut self, side: &SideId, save: bool) -> Result<(), Refused>;  // save = false is like Esc (§11.6)
    pub fn slide_in(&mut self, dialog: DialogId, from: Side, duration_ms: u32) -> Result<AnimId, Refused>;  // slides in from the viewport edge (§9.2)
    pub fn preload(&mut self, names: &[&str], renderer: &mut Renderer);     // uploads named pictures ahead of time (§12.2)

    // drawing (§12): the host owns the renderer and passes it in each frame
    pub fn draw(&mut self, frame: &mut FrameTarget, renderer: &mut Renderer);
}

pub struct InputResult { pub consumed: bool, pub cursor: Option<CursorShape> }
// current code: pub struct InputResult { pub consumed: bool, pub passthrough: Option<NodeId> } (§8.10)
pub struct NodeHandle { pub root: NodeId, pub named: BTreeMap<String, NodeId> }
pub struct DialogHandle { pub id: DialogId, pub root: NodeId, pub named: BTreeMap<String, NodeId> }
pub struct Refused { pub reason: RefuseReason }      // NotFound, WrongOwner, WrongKind, Limit, Stale, Locked, NoSuchName
pub enum Owner { Engine, Mod, MapLayout, MapModule, Host }
pub enum Clock { Ui, Game }
```

Regel:

- Die Änderungsmethode gibt `Result<_, Refused>` zurück und der Status bleibt unverändert, wenn sie fehlschlägt.
- `NodeId` Mit Algebra; die alte ID gibt nach dem Löschen `Refused::Stale` zurück.
- `Owner` Wird vom Host festgelegt, nur von der Bibliothek überprüft (§15.3).
- `Gui` enthält keine GPU-Objekte; der Renderer wird vom Host gehalten und an `draw` übergeben (§12.1).
- Thread: `Gui` wird nur im UI-Thread verwendet (nicht `Sync`). Der Simulationsthread sendet den Wert über den eigenen Kanal des Hosts an den UI-Thread und ruft dann `bind` oder `set` auf.

### 2.2 Knotentypen `NodeKind`

| Kategorie | Zweck | Untergeordneter Knoten (API) | Fokussierbar |
|---|---|---|---|
| `Panel` | Hintergrund, Gruppierung | Irgendein | Nein |
| `Dialog` | Dialogstamm (Seite, Modal, Popup) | Irgendein | Nein |
| `ScrollArea` | Zugeschnittener und gescrollter Container | Irgendein | Nein (untergeordnete Knoten können fokussiert werden) |
| `Row`, `Column` | Bestellen | Beliebig (einschließlich `Row`, `Column`) | Nein |
| `Field` | Schlachtfeldgebiet (§11.4) | Irgendein | Nein |
| `Text` | Statischer oder gebundener Text | Keine | Nein |
| `Image` | Bild | Keine | Nein |
| `Button` | Knopf | Keine | Ja |
| `Checkbox` | Boolescher Wert | Keine | Ja |
| `Combo` | Dropdown-Feld | Keine | Ja |
| `List` | Mehrspaltige Liste | Keine | Ja |
| `Trackbar` | Schieberegler | Keine | Ja |
| `ScrollBar` | Bildlaufleiste | Keine | Ja |
| `Edit` | Einzeiliges Textfeld | Keine | Ja |
| `ChatLog` | Nachrichtenliste mit Scrollen | Keine | Nein |
| `Bar` | Segmentierter oder kontinuierlicher Fortschrittsbalken | Keine | Nein |
| `CameoGrid` | Erstellungssymbolraster | Keine | Ja (Klick) |
| `Tooltip` | Eingabeaufforderungsfeld | Keine | Nein |
| `External` | Externe Textur (Minikarte) | Keine | Ja (Zeiger) |
| `Decoration` | An Weltobjekten angebrachte Dekorationen | Keine | Nein |
| `MapMarker` | Minikarte oder Markierung auf der Karte | Keine | Nein |
| `Custom` | Host-Zeichnungsrückruf (§12.6) | Keine | Nein |

Das INI-Layout erlaubt immer noch nur, dass Zeilen und Spalten nicht verschachtelt werden (`interface-layout.md`, „Eine Zeile oder Spalte kann noch keine andere Zeile oder Spalte enthalten“), und der Loader meldet `LayoutProblem` zur Verschachtelung.

### 2.3 Attribut `Prop` und Wert `Value` (vollständige Tabelle)

```rust
pub enum Value {
    Bool(bool), Int(i32), Float(f32), Text(String), Bytes(Vec<u8>),
    Node(Option<NodeId>), Rgba(Rgba), Rect(Rect), Hold(Hold), Anchor(Anchor),
    Items(Vec<Item>),            // Combo, CameoGrid
    Rows(Vec<Row>),              // List, Row (Datensatz einer List)
    Columns(Vec<Column>),        // List
    Segments(Vec<Segment>),      // Bar
    Picture(Picture),
    Texture(ExternalId),
    Cells(Vec<Cell>),
    Flags(Vec<bool>),            // CameoGrid.ItemReady
    Ints(Vec<i32>),              // CameoGrid.ItemProgress
    Time(GameTime),
    Result(ModalResult),
    Size(Size),                  // Width, Height（§7.3）
    Fit(Fit),                    // Picture display mode (§12.2)
    ActivateOn(ActivateOn),      // Button（§8.2）
    FontRole(FontRole),          // Font（§12.4）
    Align(Align),                // List column alignment (§5.3)
}
```

| `Prop` | Typ | Gilt für | Beschreibung |
|---|---|---|---|
| `Visible` | Bool | Alle | Im unsichtbaren Zustand nicht zeichnen, keine Eingaben empfangen, nicht am Fokus teilnehmen |
| `Enabled` | Bool | Alle | Im deaktivierten Zustand ausgegraut und gesperrt; wirkt auf Teilbäume (§8.9) |
| `Text` | Text | Text, Button, Edit, Dialog-Text | Direkter Text; schließt `Label` aus |
| `Label` | Text | Text, Button, Checkbox | CSF-Schlüssel oder Literal (Literal wird angezeigt, wenn der Schlüssel fehlt) |
| `Bind` | Text | Text, Bar | Bindungsname (§7.4) |
| `Format` | Text | Text (an Time gebunden) | Zeitformat, Standard `m:ss` |
| `Placeholder` | Text | Edit | Grauer Text bei leerem Text |
| `Wrap` | Bool | Text | Nach der Breite umbrechen; die Höhe wächst mit dem Text |
| `Picture` | Picture | Button, Image, Decoration, Item, Cell | Bildname oder Textur (§12.2) |
| `Fit` | Fit | Image, External, Picture-Anzeige | `Native` (Standard), `Contain`, `Cover`, `Stretch` |
| `Command` | Text | Button | Befehlsname, der bei Aktivierung in `Activated` zurückkommt (§5.5) |
| `Target` | Node | Button | Ziel des Befehls `Scroll:±n` (§5.5) |
| `Result` | Result | Button | Ergebnis, mit dem der Dialog bei Aktivierung geschlossen wird (§6.2) |
| `ActivateOn` | ActivateOn | Button | `Release` (Standard) oder `Press` (§8.2) |
| `Toggled` | Bool | Button | Gedrückter Zustand (für Tabs und Modusschaltflächen, §5.5) |
| `Checked` | Bool | Checkbox | |
| `Pos` | Int | Trackbar, ScrollBar | Aktuelle Position |
| `ShowValue` | Bool | Trackbar | Wert am Schieberegler anzeigen (§5.7) |
| `Min`, `Max`, `Step` | Int | Trackbar, ScrollBar | |
| `Fill` | Int | Bar | 0..100 |
| `Segments` | Segments | Bar | §4.3 |
| `Smooth` | Int (Millisekunden) | Bar | Glättungszeit der gebundenen Werte, Standard 0 (§5.6) |
| `Items` | Items | Combo, CameoGrid | §5.1 |
| `Rows` | Rows | List | Jede Zeile ist eine Gruppe `Cell` (§5.3) |
| `Columns` | Columns | List (`Column`-Definition), CameoGrid (Int: Spaltenzahl) | Der Typ richtet sich nach der Art |
| `Selected` | Int | Combo, List | Zeilen- oder Eintragsnummer, −1 für keine |
| `ItemProgress` | Ints | CameoGrid | Je Eintrag −1..100, −1 wird nicht angezeigt |
| `ItemReady` | Flags | CameoGrid | Ob jeder Eintrag „Ready“ anzeigt |
| `Tab` | Text | CameoGrid | `Building`, `Defense`, `Infantry`, `Vehicle` |
| `GridRows` | Int | CameoGrid | Zeilenzahl 1..60 |
| `CellSize` | Int | CameoGrid | Kantenlänge des Symbols (quadratisch, §5.5) |
| `Scroll` | Int | ScrollArea, ChatLog, CameoGrid, List | Pixel (ScrollArea) oder Zeilen (die übrigen) |
| `ScrollBar` | Bool | ScrollArea, List, ChatLog | Ob die zugehörige Bildlaufleiste angezeigt wird, Standard 1 |
| `Dropped` | Int (schreibgeschützt) | ChatLog | Zahl der wegen der Verlaufsobergrenze verdrängten Zeilen |
| `AutoClose` | Bool | Dialog | Ob der Dialog bei einer Schaltfläche mit `Result` automatisch schließt, Standard 1 (§6.2) |
| `MaxHeight` | Int | Dialog | Größte Höhe des Meldungsfelds (Bildschirmpixel, 80 % der Standardbildschirmhöhe) |
| `Password` | Bool | Edit | Als Sternchen anzeigen |
| `MaxLen` | Int | Edit | |
| `MaxBytes` | Int | Edit | Byte-Obergrenze des Texts in der Host-Codepage (`Gui::set_byte_len`) |
| `SelectOnFocus`, `AllSelected` | Bool | Edit | Bei jedem Drücken alles auswählen; bei Auswahl ersetzt die Eingabe den ganzen Text, Rücktaste/Entf leert ihn, eine Cursorbewegung hebt die Auswahl auf |
| `History`, `FadeMs`, `MaxRows` | Int | ChatLog | Verlaufsobergrenze (Standard 200), Ausblenddauer (Standard 800 ms), gleichzeitig sichtbare Zeilen (Standard 8) (§5.4) |
| `Title` | Text | Dialog | Dialogtitel (Titelleiste, von Meldungsfeld und Seite mitbenutzt) |
| `Rect` | Rect | Custom | Rechteckdaten, die der Host pro Frame setzt, als drittes Argument des Rückrufs (§12.6) |
| `Gap` | Int | Row, Column | |
| `Hold` | Hold | Ein Widget im Layout; Kind von `Dialog`, `Field`, `Panel` | Neun Positionen oder vier Kanten (§11.2) |
| `X`, `Y`, `Width`, `Height` | Int oder Size | Wie oben | Siehe §7.2 |
| `Anchor` | Anchor | Beliebig (über `set_anchor`) | Ersetzt nach dem Setzen `Hold`, `X`, `Y` |
| `OffsetX`, `OffsetY` | Int | Beliebig (für Animation) | Wirkt auf den Knoten und seine Teilbäume, samt Treffertests (§9.2) |
| `Color` | Rgba | Text, Bar | Textfarbe; die Farbe von Bar steht in §4.3 |
| `Font` | FontRole | Text, Button, Edit, Combo, List | `Body`, `Title`, `Small`, `Bitmap` |
| `Tooltip` | Text | Alles Interaktive | Text beim Überfahren |
| `TooltipDelay` | Int (Millisekunden) | Alles Interaktive | Standard aus dem Thema |
| `Clickable`, `Hoverable`, `Dismissable` | Bool | Alle | Gleicher Name wie in der RFC (§3.4) |
| `HitTest` | Bool | Alle | Bei 0 empfängt der Knoten keine Zeiger (durchlässig), Standard 1 (§12.5) |
| `Movable` | Bool | Widgets im Layout | Spieler können sie im Bearbeitungsmodus ziehen (§11.6) |
| `Name` | Text | Alle | Layoutname, für `find` verwendet |
| `Texture` | Texture | External | Externe Textur-ID (§12.5) |
| `Mapping` | Rect | External | Position und Größe des Bilds im externen Knoten |

`set` gibt `Refused::WrongKind` für Werte zurück, die nicht zum Typ passen. `Command`, `Target`, `Result` und `ActivateOn` lassen sich nur mit `Button` verwenden. Ist `Result` leer, schließt die Schaltfläche den Dialog nicht.

### 2.4 Rust-Beispiel: Kontrollkästchen auf der Optionsseite

```rust
let cb = gui.create(NodeKind::Checkbox, Some(page), Owner::Mod)?;
gui.set(cb, Prop::Label, Value::Text("CSF:Option_Shadows".into()))?;
gui.set(cb, Prop::Checked, Value::Bool(settings.shadows))?;
// after the user toggles, drain_events() returns UiEvent::Changed { node: cb, value: Value::Bool(true), final_: true }
```

## 3. Ereignis

### 3.1 `UiEvent` (vollständige Aufzählung)

```rust
pub enum UiEvent {
    Activated { node: NodeId, command: Option<Box<str>> },   // Button; command comes from Prop::Command
    Hovered { node: NodeId, entered: bool },
    PointerLeave { node: NodeId },
    Changed { node: NodeId, value: Value, final_: bool },    // Checkbox, Trackbar, Combo, ScrollBar
    TextChanged { node: NodeId, text: String },              // Edit, on every text change
    Submitted { node: NodeId, text: String },                // Edit：Enter（§8.5）
    Cancelled { node: NodeId },                              // Edit：Escape（§8.5）
    ListSelected { node: NodeId, row: u32 },                 // user action only (§8.3)
    ListDoubleClicked { node: NodeId, row: u32 },            // double click, or Enter on a row
    ListColumnClicked { node: NodeId, column: u32 },
    GridClicked { node: NodeId, index: u32, button: MouseButton },  // emitted on press
    GridHovered { node: NodeId, index: Option<u32> },
    GridWheel { node: NodeId, lines: i32 },                  // the library already applied the Scroll
    Scrolled { node: NodeId, position: i32 },                // user scroll
    Dragged { node: NodeId, dx: i32, dy: i32, phase: DragPhase },  // Movable nodes in edit mode only; the library handles it, the host may ignore it
    ExternalPointer { node: NodeId, local: Vec2, button: MouseButton, phase: PointerPhase }, // External only
    Dismissed { node: NodeId },                              // a Dismissable node, or a press outside a Popup
    DialogClosed { dialog: DialogId, result: ModalResult, values: Vec<(String, Value)> },  // §6.3
    AnimationFinished { node: NodeId, anim: AnimId },
    Removed { node: NodeId },
    LayoutEdited { side: SideId, changes: Vec<OverrideChange> },  // save (§11.6)
    LayoutReset { side: SideId, changes: Vec<OverrideChange> },   // reset
    LayoutCancelled { side: SideId },                             // Esc discards
}

pub enum DragPhase { Start, Move, End, Cancel }
pub enum PointerPhase { Down, Move, Up }
```

- `Changed` von `final_` ist `false` für Zwischenwerte im Drag (höchstens einmal pro Frame, §5.7) und `true` für Endwerte. `Checkbox`, `Combo` immer `final_ = true`.
- Siehe §6.4 für die Reihenfolge von `Dismissed` und `DialogClosed`; die Reihenfolge der Ereignisse stimmt immer mit der Reihenfolge der Eingaben überein, die sie erzeugt haben.

### 3.2 Mapping mit RFC-Ereignissen

| RFC-Ereignisse | Bibliotheksveranstaltungen |
|---|---|
| `Click` | `Activated` (anklickbarer Knoten) |
| `Hover` | `Hovered` |
| `Dismiss` | `Dismissed` |
| `MapClick` | Wird vom Host verwaltet (§13.3) |
| `Render` | Frame-Schleife des Hosts (kein Bibliotheksereignis) |

### 3.3 Mapping mit RFC-Knoten

Die Knotentypen von RFC §7.10 sind alle in §2.2. Es wird empfohlen, zusätzliche Bibliothekstypen (`Panel`, `Dialog`, `ScrollArea`, `Edit`, `Checkbox`, `Combo`, `Trackbar`, `ScrollBar`, `ChatLog`, `Tooltip`, `External`, `Custom` hinzuzufügen v1-Liste der RFCs (Antwort auf offene RFC-Frage 14).

### 3.4 Unterschiede in den Attributen zwischen RFC und INI

- `Clickable`: INIs `Button` ist standardmäßig auf 1 und der Rest auf 0 (wie RFC).
- `Dismissable`: Wirkt nur auf sichtbare Knoten (§8.4).
- `Visible`: INI ist nicht verfügbar. Das Verstecken wird immer noch durch „nicht in `Parts=`“ ausgedrückt.

## 4. Stil und Thema

### 4.1 `Theme`

```rust
pub struct Theme {
    pub text: Rgba,
    pub text_warn: Rgba,
    pub text_error: Rgba,
    pub panel: Option<ArtName>,
    pub button_frames: ButtonFrames,   // normal, Hover, gedrückt (SDBTNANM 2/3/4)
    pub tooltip_delay_ms: u32,
    pub double_click_ms: u32,          // 400, the list double-click interval (§5.3)
    pub hover_flash_hz: f32,           // 1.0
    pub base_size: (u32, u32),         // 800×600 (DLU canvas)
}
```

Die Engine stellt das Retail-Thema bereit. Mod-Themen liegen außerhalb des Geltungsbereichs von Version 5 (§17).

### 4.2 Textfarbe

`Text.Color` und die Textfarbe der Schaltfläche werden von `Theme` übernommen und der Knoten kann überschrieben werden. Die Statuszeile ändert ihre Farbe (z. B. schlägt die Anmeldung fehl und wird rot): Host-Einstellungen `Color`.

### 4.3 Farbe des Fortschrittsbalkens

```rust
pub struct Segment { pub from: u8, pub to: u8, pub color: Rgba, pub blink: bool }  // mapped over Fill 0..100
```

Die grünen, gelben und roten Segmente der Energieleiste in der Seitenleiste sind drei `Segment`. Das Segment von `blink = true` blinkt unter `Anim::Flash` (§9.2). Die Anzahl der Segmente entspricht der Länge von `Segments`; Durchgehende Balken verwenden ein Segment, das 0..100 abdeckt.

### 4.4 Standort der Eingabeaufforderungsbox

- Hover-Tipp (`Tooltip`): Befindet sich 12 × 16 Pixel unterhalb und rechts vom Zeiger; kippt nach links oben, wenn es das Ansichtsfenster überschreitet; klemmt, wenn es noch außerhalb des Ansichtsfensters liegt. `TooltipDelay` wird später angezeigt.
- Der Tooltip ist eine Überlagerung und wird von keinem `ScrollArea` abgeschnitten.

## 5. Sammlungskontrollen

### 5.1 `Item` (Combo und CameoGrid)

```rust
pub struct Item { pub label: String, pub enabled: bool, pub swatch: Option<Rgba>, pub picture: Option<Picture>, pub tooltip: Option<String> }
```

- `Combo`: Dropdown-Feld. Beim Schließen werden `swatch` und der Text des aktuellen Elements angezeigt. Das Element für `enabled = false` ist ausgegraut und nicht auswählbar. Die Schriftart ist dieselbe wie das Attribut `Font`.
- Die Dropdown-Liste wird auf dem Overlay gezeichnet und nicht durch das `ScrollArea`, in dem sie sich befindet, abgeschnitten. Wenn die Dropdown-Liste geöffnet ist: **Durch Scrollen wird der Container geschlossen** (`Changed` wird nicht ausgegeben); wenn Sie außerhalb klicken oder Esc drücken, wird es ebenfalls geschlossen, ohne `Changed` auszugeben, und dieses Esc löst nicht das `EscapePolicy` des Dialogfelds aus.
- Gibt `Changed { value: Int(index), final_: true }` aus, wenn ein Element ausgewählt wird.
- Die Dropdown-Liste scrollt intern, wenn die Liste die sichtbare Höhe überschreitet (`Scroll`, Zeilennummer).
- `OpenAnywhere` (Bool): Drücken Sie auf eine beliebige Stelle im Feld, um die Liste zu öffnen, nicht nur auf den Pfeilbereich (VERAs Optionsseitenliste).
- `PopupBottom` (Int): Verschieben Sie die Dropdown-Liste nach oben, sodass ihr unterer Rand nicht tiefer als dieses y ist, aber nicht über den oberen Rand des Fensters hinaus (Esc-Menü von VERA).

### 5.2 `ScrollArea`

- Wenn der untergeordnete Knoten größer ist, wird er um `ScrollArea` beschnitten; das `ScrollBar`-Attribut (Standard 1) bestimmt, ob die angehängte Bildlaufleiste gezeichnet werden soll.
- `Scroll` ist der Pixel-Offset, der Bereich ist `0..content_height − viewport_height`.
- Das Rad scrollt `ScrollArea` um einen Schritt (Standard 30 Pixel); die Bibliothek scrollt von selbst und gibt `Scrolled` aus.
- Jede Zeile der Einstellungsseite ist ein untergeordneter Knoten von `ScrollArea` `Row` (API erlaubt Verschachtelung, INI nicht).

### 5.3 `List`

```rust
pub struct Column { pub title: Option<String>, pub width: Size, pub align: Align }   // Size is Px or Rest only
pub struct Row { pub cells: Vec<Cell> }
pub enum Align { Left, Center, Right }
pub struct Cell { pub text: String, pub color: Option<Rgba>, pub picture: Option<Picture> }
```

- `List` Verwenden Sie nur `Columns` und `Rows`. `Items` ist nicht für die Verwendung mit `List` vorgesehen.
- Tastatur: `Up`, `Down`, `PageUp`, `PageDown`, `Home`, `End` Ändern Sie `Selected`, geben Sie `ListSelected` aus (Benutzerbedienung); `Enter` Problem `ListDoubleClicked` (aktuelle Zeile öffnen).
- Das Zeitintervall zwischen Doppelklicks verwendet den `double_click_ms` des Themes (Standard 400 Millisekunden, konsistent mit dem System).
- `DoubleClick` (Bool, Standardeinstellung): Wenn deaktiviert, wählen Sie bei jedem Tastendruck Zeilen aus und prüfen Sie nicht auf Doppelklicks (VERAs Mods-Seite).
- Die Titelzeile ist anklickbar und gibt `ListColumnClicked` aus. Die Spaltenbreite kann vom Benutzer nicht angepasst werden (wird in Version 5 nicht unterstützt).
- Die Bildlaufleiste wird standardmäßig angezeigt (`ScrollBar`).
- Programmeinstellungen `Selected` geben keine Ereignisse aus.
- `row_rect(id, row)` Gibt das Rechteck zurück, das das Ansichtsfenster auskleidet (§7.5).

### 5.4 `ChatLog`

```rust
pub struct ChatLine { pub text: String, pub color: Rgba, pub expires: Option<Expiry>, pub sticky: bool }
pub struct Expiry { pub ms: u32, pub clock: Clock }
```

- `chat_append(id, line)` Eine Zeile anhängen. Wenn der Wert `History` (Standard 200) überschreitet, wird die älteste Zeile eliminiert und der `Dropped`-Zähler um eins erhöht.
- Die Zeile von `sticky = true` läuft nie ab und hat nichts mit `expires` zu tun. Die Zeilen `sticky = false` und `expires = None` verfallen nicht und verschwinden erst, wenn sie gelöscht werden.
- `expires` Nach Ablauf wird das Alpha der Zeilen innerhalb von `FadeMs` (Standard 800) linear auf 0 reduziert und dann entfernt.
- `MaxRows` (Standard 8) bestimmt die Anzahl der gleichzeitig sichtbaren Zeilen.
- Posting-Regeln: Folgen Sie standardmäßig automatisch der neuesten Zeile. Der Benutzer hört auf zu folgen, nachdem er nach oben gescrollt hat. folgt weiter, nachdem nach unten gescrollt wurde. Scrollen Sie nur im Status „Folgen“, wenn eine neue Zeile eintrifft.
- Eingabezeilen sind unabhängige `Edit`, die vom Host in `Row` unterhalb von `ChatLog` platziert werden. `ChatLog` Enthält keine Eingabezeilen (§13.1).
- `ChatLog` Nicht fokussierbar, verfügt aber über ein Scrollrad (§8.8).
- `chat_clear(id)` Alle Zeilen löschen und `Dropped` auf Null zurücksetzen.

### 5.5 `CameoGrid`

| Eigenschaften | Beschreibung |
|---|---|
| `Tab` | `Building`, `Defense`, `Infantry`, `Vehicle`. `Items` wird von der spielseitigen Gebäudeliste gefüllt |
| `Items` | Vom Host festgelegt; Spieler können es nicht über die Schnittstelle ändern (§7.1) |
| `Columns` (Int), `GridRows` | Anzahl Spalten 1..8, Anzahl Zeilen 1..60 |
| `CellSize` (Int) | Seitenlänge des Symbols (Quadrat). INIs `CellWidth`, `CellHeight` werden bereits vom Layout-Reader (`Cameos` in der Seitenleiste unterstützt), die API für diesen Entwurf ist immer noch nur `CellSize` |
| `Scroll` | Aktueller Zeilenoffset |
| `ItemProgress`, `ItemReady` | Fortschritts- und Bereitschaftsmarkierungen für jedes Element |

- Im vorhandenen Code gibt es keinen `CameoGrid`-Knoten: Das Erstellungsraster ist die `PressActivates`-Schaltfläche der Chrome-Ebene (§8.10), und das Symbol und die Maske sind direkt vom Host generierte Instanzen. Was folgt, ist ein Entwurf.
- Registerkartenseite: Jede Registerkartenseite ist ein Raster mit `Button`, `Command = "Tab:Infantry"`, `ActivateOn = Press` und `Target`. Nach dem Empfang von `Activated` setzt der Host das `Tab` des Rasters und füllt `Items` wieder auf; die Schaltfläche der aktuellen Registerkarte ist auf `Toggled = true` eingestellt.
- Scroll-Taste: `Button`, `Command = "Scroll:-1"` oder `"Scroll:+1"`, `Target` ist das Raster. **Bibliothek** ändert `Target`s `Scroll` direkt, ohne `Activated` auszugeben. (Die Mehrdeutigkeit von „Host oder Bibliothek“ in Version 4 ist jetzt behoben.)
- Der Text für die Beschriftung `Ready` ist der CSF-Schlüssel `CSF:Ready` (das Design stellt den Standardtext bereit).
- `GridClicked` Wird beim Drücken ausgesendet und trägt die Taste (der Abbruch durch Rechtsklick wird vom Host übernommen).
- Das Scrollrad wird von der Bibliothek verwaltet: Die Bibliothek aktualisiert `Scroll` und gibt `GridWheel` aus.

### 5.6 `Bar`

- `Segments` (§4.3), `Fill` (0..100), `Bind` (Bindungsname, §7.4), `Smooth` (Millisekunden). Die Anzahl der Segmente entspricht der Länge von `Segments`.
- Zeichnung (`vera20k_gui::shell::bar`, Originalversion 0x0064A7B0): `Background` ist der Ein-Pixel-Außenrahmen (Standard 255,0,0), `Color` ist der Abstand darauf (Standard weiß; das Dialogfeld wird mit der Farbe des Host-Stils gezeichnet), der Abstand ist um 2 Pixel verkleinert und mindestens 6 Pixel breit, `Fill` ist standardmäßig eingestellt 100. Die Zeichnungsliste des HUD und die Zeichnung des Host-Dialogfelds haben nur diese Bedeutung.
- Batterieleiste: `Bind = "PowerRatio"`. Der Host berechnet das Verhältnis von `Power` zu `Drain` und bindet es an eine ganze Zahl (0..100). Die Bibliothek ist sich der Existenz von Power and Drain nicht bewusst.
- Glättung: `Bind` Zielwert festlegen; die Bibliothek verschiebt den angezeigten `Fill` innerhalb von `Smooth` Millisekunden vom aktuellen Wert auf den Zielwert. Die Animation wird intern von der Bibliothek gestartet und der Host beteiligt sich nicht. Wird sofort angezeigt, wenn `Smooth = 0`. Die gebundene Leiste akzeptiert `Anim::Fill` nicht (gibt `Refused::Locked` zurück), daher besteht kein Konflikt zwischen den beiden. Der ursprüngliche Batteriebalken ist CdTimer-gestuft, im Gegensatz zur linearen Glättung, die als bekannter Unterschied aufgeführt ist (§16).

### 5.7 `Trackbar` und `ScrollBar`

- `Trackbar` Horizontal zeichnen; `ShowValue = true` Zeigt den aktuellen Wert (Format ist eine Ganzzahl) auf dem Schieberegler an. `ShowValue = false` Wenn keine Wertkarte vorhanden ist, belegt die Spur das gesamte Fenster (`0x4AC` ist auf 0 gesetzt).
- `Changed` wird während des Ziehens höchstens einmal pro Frame ausgegeben (`final_ = false`), und `final_ = true` wird beim Loslassen ausgegeben.
- Tastatur: Verwenden Sie die linke und rechte Richtungstaste, um ein `Step` zu subtrahieren oder zu addieren und `Changed` (`final_ = true`) auszugeben.

### 5.8 `Checkbox`

- Leertaste (Fokus auf `Checkbox`) schaltet `Checked` um und sendet `Changed` (`final_ = true`).
- Wenn Sie auf den Schalter klicken, wird auch `Changed` ausgegeben.
- `HitRect` (Rect, jeder interaktive Knoten): der vom Zeiger getroffene Bereich, der `Rect` ersetzt. Hat es `Checkbox` ein Umschalten, wenn irgendwo darin gedrückt wird (VERAs Esc-Menüzeile), andernfalls akzeptiert nur das 18x18-Symbol oben links das Drücken (`0x006163A0`).

## 6. Dialogfelder, Modalboxen und Meldungsboxen

### 6.1 `NodeSpec`, `DialogSpec`

```rust
pub struct NodeSpec {
    pub local: String,                  // local name, unique in this tree
    pub kind: NodeKind,
    pub props: Vec<(Prop, Value)>,
    pub children: Vec<NodeSpec>,        // only container kinds may be non-empty
    pub owner: Owner,
}

pub struct DialogSpec {
    pub root: NodeSpec,                 // root.kind must be Dialog
    pub kind: DialogKind,               // Page | Modal | Popup
    pub backdrop: Backdrop,             // None | Dim(u8)
    pub default_button: Option<String>, // local name; resolved to a NodeId after push
    pub cancel_button: Option<String>,
    pub initial_focus: Option<String>,
    pub escape: EscapePolicy,           // Cancel | Ignore | Dismiss
    pub auto_close: bool,               // the Dialog AutoClose property, true by default
    pub anchor: DialogAnchor,
    pub name: Option<String>,
    pub title: Option<String>,          // the Dialog Title property (§2.3)
}
pub enum DialogKind { Page, Modal, Popup }
pub enum EscapePolicy { Cancel, Ignore, Dismiss }
pub enum DialogAnchor {
    Center,                                                // centred in the viewport
    Fixed(Rect),                                           // absolute position, clamped to the viewport
    Beside { rect: Rect, side: Side, offset: i32 },        // next to a rect (e.g. a list row's row_rect)
    Near { target: NodeId, side: Side, offset: i32 },      // next to a node
}
pub enum Side { Left, Right, Above, Below }
```

- `default_button`, `cancel_button`, `initial_focus` sind lokale Namen und werden beim Drücken in `NodeId` aufgelöst. Wenn der Name nicht existiert, gibt `push_dialog` `Refused::NoSuchName` zurück.
- Die Position von `Beside` und `Near`: Drücken Sie zuerst `side` und `offset`, um sie zu platzieren; wenn es über das Sichtfenster hinausgeht, drehen Sie es auf die andere Seite. Wenn es immer noch außerhalb des Ansichtsfensters liegt, klemmen Sie es fest. Das `target` von `Near` muss ein vorhandener Knoten sein; das Rechteck von `Beside` wird beim Pushen erhalten und danach nicht mehr befolgt (nachdem die Liste gescrollt wurde, sollte der Host erneut pushen oder stattdessen `Near` verwenden).

### 6.2 Taste `Result` und automatische Abschaltung

- Wenn die Schaltfläche mit `Result` aktiviert ist: `Activated` wird ausgegeben; wenn das `AutoClose` im Dialogfeld 1 ist, wird das Dialogfeld sofort mit dem `Result` geschlossen (Ausgabe von `DialogClosed`).
- Schaltflächen ohne `Result` geben nur `Activated` aus und das Dialogfeld wird nicht geschlossen. Der Host kann dann `pop_dialog` aufrufen.
- Dialogfeld, das überprüft werden muss (kann nicht ermittelt werden, wenn der Name leer ist): Beim Drücken `auto_close = false` festlegen. Nachdem die Schaltfläche aktiviert wurde, überprüft der Host sie und ruft `pop_dialog(id, Ok)` auf, wenn sie zulässig ist. Wenn es unzulässig ist, wird eine Fehlermeldung angezeigt und das Dialogfeld bleibt geöffnet. Dies löst das „Kein Veto“-Problem mit Version 4.
- Die Standardschaltfläche und die Abbrechen-Schaltfläche sind gewöhnliche Schaltflächen, und die Regeln sind die gleichen: Das `Result` der Standardschaltfläche ist normalerweise `Ok` und das `Result` der Abbrechen-Schaltfläche ist `Cancel`.
- `pop_dialog` Direkt schließen, keine Taste erforderlich.
- Besetztzustand (z. B. Verbindung): Der Host drückt ein `Modal`, der Inhalt ist ein `Text`, es gibt keine Schaltfläche, `escape = Ignore`. Nach Abschluss ruft der Host `pop_dialog` auf. Andere modale Boxen können über die Busy-Box verschoben werden; die darunter liegenden Ebenen ignorieren Eingaben (§6.4).
- `EscapePolicy` und `auto_close` werden beim Drücken behoben. Um sie zu ändern, schließt der Host den Dialog und drückt erneut.
- Es gibt kein separates Ereignis für das Öffnen des Bildschirms: Der Rückgabewert von `push_dialog` ist, dass das Öffnen abgeschlossen ist. Arbeiten, die nach der Eröffnung erledigt werden müssen, werden vom Host nach dem Aufruf durchgeführt.
- Alle Schaltflächen des Meldungsfelds (§6.5) haben `Result` und `AutoClose` ist 1.

### 6.3 `DialogClosed` und Werteschnappschuss

- Wenn das Dialogfeld geschlossen wird (automatisch oder `pop_dialog`), sammelt die Bibliothek zunächst `values`: alle lokalen Namen im Dialogbaum. Die aktuellen Werte von `Edit` (`Text`), `Checkbox` (`Bool`), `Trackbar`, `Combo`, `List` (`Selected`, `Int`); Schließen Sie ausgeblendete und deaktivierte Knoten ein, schließen Sie Knoten anderer Dialogfelder aus, geben Sie dann `DialogClosed { result, values }` aus und entfernen Sie schließlich die Knoten des Dialogfelds.
- Der Host muss das Textfeld vor dem Schließen nicht mehr lesen (das Problem „Text geht beim Schließen verloren“ in Version 4 wurde behoben).
- Nach dem Schließen werden die IDs in `dialog_root` und `named` ungültig (kehren zu `Stale` zurück).

### 6.4 Befehl der Eingabe und des Schließens

- Externes Drücken von `Popup` (der Zeiger wird gedrückt, nicht innerhalb des Rechtecks des Dialogfelds): Die Bibliothek sendet nacheinander `Dismissed { node: popup_root }`, `DialogClosed { result: Cancel }` aus und übergibt das Drücken dann zur Verarbeitung an die untere Ebene (das Ereignis liegt später). Der Host kann neues `Popup` pushen, während er `DialogClosed` verarbeitet.
- Äußeres Pressen von `Modal` und `Page`: verbraucht, nicht durchdrungen.
- Nur das obere Dialogfeld akzeptiert Tastatur- und Zeigereingaben. Alle Ebenen unterhalb von `Modal` ignorieren die Eingabe. `Page` Ersetzt die Seite über dem unteren Rand des Stapels und hat keinen Einfluss auf `Modal`.

### 6.5 `ModalResult` und `message_box`

```rust
pub enum ModalResult { Ok, Cancel, Yes, No, Custom(u16) }

pub fn message_box(text: &str, buttons: &[MsgButton], kind: MsgKind) -> DialogSpec;
pub struct MsgButton { pub label: String, pub result: ModalResult, pub default: bool, pub cancel: bool }
pub enum MsgKind { Info, Warning, Error, Question }
```

- `message_box` Zurückgegeben `DialogSpec`: `kind = Modal`, `backdrop = Dim(160)`, `anchor = Center`, `auto_close = true`, `escape = Cancel`.
- Die lokalen Namen der Schaltflächen sind `"btn0"`, `"btn1"`…, in der Reihenfolge `buttons`. Die Schaltflächen, die für `default` und `cancel` gelten, werden zu `default_button` bzw. `cancel_button`.
- Meldungsfeld ohne `cancel`: Esc entspricht dem Schließen und Zurückgeben von `Cancel` (`ModalResult::Cancel`), unabhängig von der Schaltfläche.
- `MsgKind` Bestimmen Sie die Symbol- und Titelfarben (`Theme.text_warn`, `Theme.text_error`).
- Das Literal ist ein Lokalisierungsschlüssel oder Literal. Der zu buchstabierende Text, z. B. der Seed-Name, wird vom Host zunächst in Literalwerte buchstabiert.
- Langer Text: `Wrap = true`, die Höhe erhöht sich auf `MaxHeight` und darüber hinaus erscheint `ScrollArea`.

### 6.6 Hintergrundverdunkelung

`Backdrop::Dim(alpha)` Zeichnen Sie ein halbtransparentes Rechteck, das das Ansichtsfenster darunter abdeckt `Modal`.

## 7. Layout, Bindung und Datenfluss

### 7.1 Datenfluss

```
host game state ──set / bind──► node tree ──layout──► rect ──draw──► renderer
     ▲                           │
     └──── drain_events ◄────────┘
```

- Der Host ruft nach jedem Simulationsupdate `bind` oder `set` auf. Die Bibliothek fragt den Hoststatus nicht ab.
- Die `Items`, `ItemProgress`, `ItemReady` des Schöpfungsgitters werden vom Host festgelegt. Spieler können sie nicht über die Benutzeroberfläche ändern.

### 7.2 Positionierungsregeln

Die Position jedes Knotens wird durch einen der folgenden Faktoren bestimmt, mit einer Priorität von hoch nach niedrig:

1. `Anchor` (`set_anchor`, oder übersetzt von `Hold`, `X`, `Y` im Layout);
2. Wenn der übergeordnete Knoten `Row` oder `Column` ist, wird das sequentielle Layout: `Gap` wirksam; die untergeordneten Knoten von `Row` verwenden `Width` (als Spaltenbreite), die untergeordneten Knoten von `Column` verwenden `Height` (als Zeilenhöhe), `X`, `Y` werden ignoriert;
3. Standard: `Space { Dlu, TopLeft, 0, 0 }`.

- `X`, `Y`, `Width`, `Height`, `Hold` sind Abkürzungen von `Anchor` und können sowohl im Code als auch in INI verwendet werden.
- Typ von `Anchor`:

```rust
pub enum Anchor {
    Space { space: Space, hold: Hold, x: i32, y: i32 },
    Near { target: NodeId, side: Side, offset: i32 },     // node-internal placement only (e.g. a Tooltip)
    Stack,                                                // order within a Row/Column
}
pub enum Space { Dlu, Logical, Screen }
```

- Geschwisterknoten verwenden dasselbe `Space`. Das übergeordnete und untergeordnete Element können unterschiedlich sein (`Dialog` ist `Dlu` und sein untergeordneter Knoten ist `Dlu`; der untergeordnete Knoten von `Field` ist `Screen`).
- Seitenleiste ändert Kanten: `set(sidebar, Prop::Hold, ...)` Wird zur Laufzeit wirksam, Bibliotheks-Relayout (§11.2).
- Die Verschiebung der Animation verwendet `OffsetX`, `OffsetY` (§9.2) und `Anchor` ändert sich nicht.

### 7.3 Abmessungen

```rust
pub enum Size { Px(i32), Rest, Auto }
```

- `Value::Int(n)` entspricht `Size::Px(n)`.
- `Rest`: Den verbleibenden Platz des übergeordneten Knotens belegen (nur in der INI, wo das Dokument dies zulässt).
- `Auto`: Drücken Sie Text oder Bild.
- `Auto` kann nicht für Spaltenbreiten von `List` verwendet werden (nur Px oder Rest).

### 7.4 Bindung

```rust
pub enum BoundValue { Text(String), Int(i32), Time(GameTime), Credits(i64), Power(i32), Drain(i32), Count(u32) }
```

- `bind(name, value)` Aktualisiert alle Knoten, die an `name` (`Text.Bind`, `Bar.Bind`) gebunden sind.
- Zeitformatierung: `Time` Drücken Sie `Format` (Standard: `m:ss`; mehr als eine Stunde `h:mm:ss`).
- Timer: `Timers` sind `Column`; jeder Timer ist `Row` und besteht aus einem `Text` (Label, `Label`) und einem `Text` (Wert, `Bind = "Timer.<n>"`, `Format`). API erlaubt (§2.2); INI zeigt nur numerische Werte an (§13.1).
- `Value=Credits` im Layout entspricht `Text.Bind = "Credits"` und der Host ist für `bind("Credits", ...)` verantwortlich.

### 7.5 Positionierung des Popup-Fensters

- Zeigen Sie auf die Listenzeile: `row_rect(list, row)` Holen Sie sich das Rechteck, `DialogAnchor::Beside { rect, side: Right, offset: 4 }`.
- Zeigender Knoten: `DialogAnchor::Near`.
- Zentriert: `DialogAnchor::Center`.

## 8. Input und Fokus

### 8.1 Eingabeereignisse

```rust
pub enum InputEvent {
    PointerDown { pos: Vec2, button: MouseButton },
    PointerUp { pos: Vec2, button: MouseButton },
    PointerMove { pos: Vec2 },
    Wheel { lines: f32 },           // the host converts it (§8.8); current code is Wheel { lines: i32, x: i32, y: i32 }
    Key { key: Key, repeat: bool, mods: Mods },
    Text(String),
    Ime(ImeEvent),
}
pub enum ImeEvent { Preedit { text: String, cursor: Option<(usize, usize)> }, Commit(String), Enabled(bool) }
```

- `Key` ist die eigene Enumeration der Bibliothek (konsistent mit dem RFC-Schlüsselnamen).
- Vorbearbeiteter IME-Text ist in `Edit` unterstrichen; `focus_rect()` gibt die Position des Kandidatenfensters an.

### 8.2 Zeitpunkt der Tastenaktivierung

- Standard `ActivateOn::Release`: wird ausgegeben, wenn das Drücken und Loslassen auf denselben Knoten fällt `Activated`.
- `ActivateOn::Press`: Wird beim Drücken ausgegeben (Seitenleistenschaltfläche, Erstellungsraster, Registerkarte).

```rust
pub enum ActivateOn { Release, Press }
```

### 8.3 Programmierung und Benutzerbedienung

- Benutzeraktionen (Klick, Tastatur, Ziehen) geben Ereignisse aus.
- Das von `set` `Selected`, `Checked`, `Pos`, `Fill`, `Items`, `Rows`, `Toggled`, `Text` (`Edit`) geänderte Programm gibt keine Ereignisse aus. `TextChanged` Wird nur durch Benutzereingabe generiert.

### 8.4 Fokusbereich

- Der Fokus existiert in zwei Situationen: im Dialogfeld oben im Stapel (der anfängliche Fokus ist `initial_focus`, andernfalls ist es der erste fokussierbare Knoten); oder `Edit` vom Host über `set_focus` festgelegt (z. B. Chat-Eingabe, auch wenn kein Dialogfeld vorhanden ist). Keine anderen Knoten im HUD können den Fokus erlangen. Wenn kein Dialogfeld vorhanden ist und kein Fokus auf `Edit` liegt, wird Tab nicht verwendet.
- Tab-Befehl: Vorbestellungsdurchlauf innerhalb des Dialogfelds oben im Stapel, einschließlich nur sichtbarer, aktivierter und fokussierbarer Knoten. `Shift+Tab` Rückwärts. Die Tabulatortaste ändert nur den Fokus.
- Wenn der Fokusknoten entfernt wird oder unsichtbar wird, verschiebt sich der Fokus auf den nächsten fokussierbaren Knoten (oder keinen).

### 8.5 Tastaturregeln

- `Enter`:
  - Konzentrieren Sie sich auf `Button`: aktivieren Sie es;
  - Konzentrieren Sie sich auf `Edit`: Geben Sie `Submitted` aus, **dann** aktivieren Sie `default_button` des Dialogs (falls vorhanden). Beides kommt vor (V4s „Nur übermittelt“ wird in beides geändert, der Host kann es in `Submitted` verarbeiten oder sich einfach auf die Schaltfläche verlassen);
  - Konzentrieren Sie sich auf `List`: senden Sie `ListDoubleClicked` aus;
  - Ansonsten: Aktivieren Sie das `default_button` des Dialogs (falls vorhanden).
- `Space`: Aktivieren Sie es, wenn der Fokus auf `Button` liegt; Schalten Sie es um, wenn der Fokus auf `Checkbox` liegt (§5.8).
- `Escape`:
  - Der Fokus liegt auf `Edit`: `Cancelled` wird zuerst ausgegeben und dann von `EscapePolicy` des Dialogfelds verarbeitet (beide treten auf);
  - Der Fokus liegt auf `Combo` und die Dropdown-Liste ist geöffnet: Schließen Sie die Dropdown-Liste und setzen Sie die Verarbeitung nicht fort.
  - Der Rest: `EscapePolicy`. `Cancel` aktiviert `cancel_button` (falls nicht vorhanden, wird `Cancel` geschlossen und zurückgegeben); `Ignore` verbraucht Eingaben, führt aber nichts aus; `Dismiss` gibt `Dismissed` aus und schließt.
- Richtungstasten: `Trackbar`, `ScrollBar` Links und rechts subtrahieren und addieren; `Combo` Auswahl nach oben und unten ändern (`final_ = true`); `List` Nach oben und unten scrollen (§5.3).

### 8.6 `InputResult` und Hierarchie

- `input()` gibt `consumed` zurück.
- Host-Regeln (§14.2): Von der Bibliothek verbrauchte Ereignisse werden nicht mehr an den Spiel-Hotkey weitergeleitet; nicht verbrauchte Ereignisse kommen ins Spiel.
- Verbrauchsregeln:
  - Maus: wird verbraucht, wenn auf einen sichtbaren und interaktiven Knoten oder ein `Modal` Dialogfeld gedrückt wird; `Popup` extern gedrückt wird nicht verbraucht (§6.4). Der Knoten von `HitTest = 0` empfängt keine Zeiger.
  - Tastatur:
  - Wenn der Fokus auf `Edit` liegt, werden Zeichentasten und Text verbraucht;
  - Wenn `Modal` aktiviert ist, werden alle Tasten und Texte verbraucht (Buchstabentasten werden nicht mehr an Spiel-Hotkeys weitergegeben);
  - Wenn nur `Page` verwendet wird, werden Tab, Enter, Leertaste, Esc und Richtungstasten verbraucht und andere Tasten (einschließlich Buchstaben) werden dem Spiel zur Verfügung gestellt;
  - Wenn kein Dialogfeld vorhanden ist und der Fokus nicht auf `Edit` liegt, werden die Navigationstasten nicht belegt.
- Im Layoutbearbeitungsmodus (§11.6) verbraucht die Bibliothek alle Zeigerereignisse und Esc.

### 8.7 Zeiger erfassen, ziehen und verlassen

- `PointerDown` Nach dem Erreichen eines Knotens erfasst der Knoten den Zeiger bis `PointerUp`.
- `Movable` Knoten (nur Bearbeitungsmodus): Move gibt `Dragged` aus, wenn er gedrückt wird, und die Position wird von der Bibliothek aktualisiert.
- `External` Probleme beim Drücken, Verschieben und Freigeben von Knoten `ExternalPointer`. `External` gibt kein `Dragged` aus.
- Die Maus verlässt den Knoten und sendet `PointerLeave`.
- Treffertest: Nehmen Sie die letzte Zeichnungsreihenfolge unter den Knoten, die den Punkt abdecken, sichtbar, interaktiv und `HitTest = 1` (letzte Zeichnungspriorität) sind.

### 8.8 Walze

- Der Host wandelt Pixelinkremente in Zeilen um (eine Zeile alle 30 Pixel, begrenzt auf ±3, `app/handler.rs` Radverarbeitung, Analysebericht ergibt ungefähr `:1916`).
- Wenn es auf `ScrollArea`, `ChatLog`, `List`, `CameoGrid` fällt, wird es vom Knoten verarbeitet; andernfalls wird es nicht verbraucht.

### 8.9 Geltungsbereich von `Enabled`

- `Enabled = 0` Wirkt auf einen Knoten und seinen gesamten Unterbaum: Interaktive Knoten im Unterbaum erhalten keine Eingaben und werden grau angezeigt.
- Wenn ein Dialogfeld oder Panel deaktiviert ist, können seine Schaltflächen nicht aktiviert werden, aber Esc funktioniert weiterhin als `EscapePolicy` (das Deaktivieren betrifft nur interaktive Knoten, nicht das Schließen des Dialogfelds selbst).

### 8.10 Chromschicht (implementiert)

Die eigenen residenten Steuerelemente des Hosts (Schaltflächen in der Seitenleiste des Spiels, Erstellungsraster, Befehlsleiste, Timer-Dock, Schaltflächen zum Hinzufügen von Layouts, Superwaffenspalte, Schlachtfeld und Radarempfangsbereich) werden auf der Chrome-Ebene platziert: `Button`-Knoten unter der Wurzel eines Baums `Dialog`, der sich unter allen Dialogfeldern befindet. Die Regeln sind die Regeln der ursprünglichen Gadget-Liste.

```rust
impl Gui {
    /// Pushes an existing Dialog node down to the chrome layer (at the bottom of the stack); only one may exist, otherwise Refused::Denied.
    /// Nodes larger than hover_seed_area (px²) take no part in hovering.
    pub fn push_chrome(&mut self, root: NodeId, hover_seed_area: i64) -> Result<DialogId, Refused>;
    pub fn chrome(&self) -> Option<DialogId>;
    /// The node the chrome layer hovers at (x, y): the smallest usable node covering that point, within hover_seed_area.
    pub fn chrome_hit(&self, x: i32, y: i32) -> Option<NodeId>;
}

pub enum InputEvent { /* … */ Wheel { lines: i32, x: i32, y: i32 }, /* … */ }
pub struct InputResult { pub consumed: bool, pub passthrough: Option<NodeId> }
pub enum UiEvent { /* … */ RightActivated { node: NodeId }, /* … */ }
```

Eigenschaften, die nur für die Chromschicht `Button` verwendet werden:

| Eigenschaft | Typ | Bedeutung |
|---|---|---|
| `Buttons` | Int | Empfangene Maustasten: Bit 1 links, Bit 2 rechts; ohne Angabe nur links. Nicht empfangene Tasten gehen an den nächsten Knoten |
| `PressActivates` | Bool | Beim Drücken aktivieren (links `Activated`, rechts `RightActivated`), nicht abfangen; das Loslassen geht durch |
| `Passthrough` | Bool | Empfangsbereich, den der Host selbst behandelt: fängt wie eine Schaltfläche ab, aktiviert aber nicht; die aufgenommenen Eingaben gehen mit `InputResult.passthrough = Some(node)`, `consumed = false` an den Host zurück |
| `ToggleOnRelease` | Int | Wenn der Zeiger losgelassen und innerhalb des Rechtecks aktiviert wird: 1 dreht `Toggled`, 2 setzt auf an |
| `Opaque` | Bool | Drücken oder Loslassen, die es nicht verarbeitet (nicht empfangene Tasten, nicht abgefangene Freigaben), werden von ihm verschluckt und die folgenden Knoten können es nicht sehen |

Routing (nur wenn kein Dialog die Chrome-Ebene überschreibt):

- Bewegen: Bewegen Sie den Mauszeiger, um den kleinsten verfügbaren Knoten zu übernehmen (letzterer ist derselbe, wenn die Fläche gleich ist); Erfassen Sie, ob die Schaltfläche im Erfassungszeiger innerhalb des Rechtecks gedrückt wird. Wird verbraucht, wenn der Mauszeiger über einen Nicht-`Passthrough`-Knoten bewegt wird.
- Gedrückt: wird an den ersten verfügbaren Knoten in der Baumreihenfolge übergeben, der den Schlüssel erhält; `PressActivates` wird sofort aktiviert, andernfalls erfasst (nicht ausgegeben von `Passthrough` `Pressed`).
- Während der Erfassung erhält der Inhaber alle Tastendruckmeldungen (verfügbar oder nicht), bis die empfangene Taste losgelassen wird; Release aktiviert es, wenn die letzte Bewegung den Zeiger innerhalb des Rechtecks verlässt.
- Rad: an den Knoten bei `(x, y)` übergeben; der Knoten `Passthrough` wird an den Host zurückgegeben und von anderen Knoten genutzt. Das Scrollrad im Dialogfeld wird weiterhin dem Hover-Knoten zugewiesen (§8.8).
- Tasten und Text gehen nicht durch die Chromschicht.

Die Drückreihenfolge der Seitenleiste und der Befehlsleiste wird vom Host beibehalten, sodass das richtige Steuerelement ausgewählt wird, wenn sich die Schaltflächenbilder überlappen. Siehe [Eingaberouting im Match](../../src/app/input/chrome_input.rs) und [Treffertests](../../crates/gui/src/chrome_tests.rs).

## 9. Animation und Zeit

### 9.1 Zwei Uhren

- `Clock::Ui`: Wandzeit, verwendet für Schweben, Blinken, Aufforderungsverzögerung, wörtliche Anzeige und Menügleiten.
- `Clock::Game`: Spielzeit (gestoppt, wenn pausiert), wird für Timer, Energieleiste, Erstellungsfortschritt, Chat-Ablauf (optional) verwendet.

`update(ui_now, game_now)` Wird bei jedem Frame aufgerufen.

### 9.2 Animation

```rust
pub enum Anim {
    Slide { axis: SlideAxis, from: i32, to: i32, duration_ms: u32, curve: Curve, clock: Clock },
    Flash { period_ms: u32, clock: Clock },                    // Blinken: Blink-Segment einer Bar, Nicht-Button-Knoten
    Reveal { step_ms: u32, step_chars: u32, clock: Clock },    // reveal one character at a time
    Fill { to: i32, duration_ms: u32, clock: Clock },          // unbound Bars only (§5.6)
}
pub enum SlideAxis { X, Y }
pub enum Curve { Linear, Wave(RetailWave) }
pub struct RetailWave { pub tick_ms: u32, pub tail_ticks: u32, pub ramp_steps: u32 }
```

- `Slide` Ändern Sie `OffsetX` oder `OffsetY`; `duration_ms` bestimmt die Dauer, und der Takt von `Wave` bestimmt nur die Abtastung der Kurve (keine zusätzliche Verlängerung der Dauer).
- Die Einheiten von `from`, `to` sind logische Leinwandpixel (800 × 600, multipliziert mit `ShellScale`). `from` Wenn der Wert negativ ist, befindet sich das Dialogfeld außerhalb der linken Seite oder über dem Ansichtsfenster. `slide_in(dialog, edge, ms)` Berechnen Sie `from` von außerhalb des Randes des Ansichtsfensters auf 0, was die Standardmethode zum Schreiben eines Dialogfelds ist (§2.1).
- Animationsblockierungsbereich:
  - `Slide` Während des Betriebs ignoriert das Dialogfeld alle Eingaben (Zeiger, Tastatur, Text), bis die Animation endet.
  - `Reveal` Blockiert die Eingabe nicht: Tasten und `Edit` sind immer verfügbar; die Anzeige wird nur übersprungen, wenn während der Anzeige `Text` gedrückt wird;
  - `Fill` (ungebundener Balken) und `Flash` blockieren die Eingabe nicht.
- `AnimationFinished` wird ausgegeben, wenn die Animation endet. Der Host verwendet es, um nach dem „Slide-Out“ die Seiten zu wechseln.
- Schließen nach Herausschieben: Der Host hört `AnimationFinished` und ruft dann `pop_dialog` auf. Dialoge werden beim Ausblenden nicht durch Standardschaltflächen vorzeitig geschlossen: Die Aktivierung von Schaltflächen während der Animation wird ignoriert (im Einklang mit dem Ignorieren von Eingaben).
- `Reveal` Wirkt auf den Inhalt von `Text`; startet neu, wenn sich der Inhalt ändert.
- Zur wörtlichen Anzeige überspringen: Wenn der Zeiger über ein gerade angezeigtes `Text` gedrückt wird, schließt die Bibliothek die Anzeige sofort ab (gibt `AnimationFinished` aus).
- Takt und Schrittlänge folgen der Originalversion: Menüfolie 30 Millisekunden, 6 Tailbeats, 6 Verlaufsschritte (`ui/shell/slide.rs` über `:29-34`); Titel wörtlich `step_ms=30, step_chars=1`; Statuszeile `step_ms=15, step_chars=3` (`ui/shell/static_reveal.rs:13`).
- `cancel_anim(id)` Abbrechen, ohne Abschlussereignis auszugeben.

### 9.3 Schwebeblitz

`Button` Das Flackern beim Schweben wird automatisch von `Theme.hover_flash_hz` gesteuert und kann nicht für einzelne Schaltflächen ausgeschaltet werden (Themenwert wird global wirksam). `Anim::Flash` Wird nicht für Schaltflächen verwendet.

## 10. Lesen von Ereignissen

- Der Host ruft `drain_events()` einmal pro Frame auf und erhält `Vec<UiEvent>` in der Reihenfolge des Auftretens.
- Ereignisse innerhalb desselben Frames können auf gelöschte Knoten verweisen. Der Host verwendet die Algebra von `find`, `get` oder `NodeId`, um zu bestimmen, ob sie noch gültig ist.

## 11. Layout und Bearbeitung

### 11.1 Struktur und Schlüssel von Layoutdateien

```ini
[Layouts]
GDI=Mine
Nod=Mine
Default=Plain

[Mine]
Version=1
Parts=Field,Side,Bar

[Mine.Side]
Hold=Left
```

- `[Layouts]`: Eine Zeile für jede Seite (`SideId` ist der Seitenname, z. B. `GDI`); `Default=` ist für die Seite, die nicht aufgeführt ist.
- Nicht aufgeführte Seiten und ohne `Default=`: verwenden Sie `RetailLayout` (§11.8).
- Kein `[Layouts]`-Segment: Alle Seiten verwenden `RetailLayout`, kein Problem protokolliert.
- Dateikodierung: UTF-8, BOM erlaubt. Wenn es sich nicht um UTF-8 handelt, wird die gesamte Datei ungültig gemacht, ein `LayoutProblem` wird aufgezeichnet und auf allen Seiten wird `RetailLayout` verwendet.
- Layoutsegment `[Name]`: `Version`, `Parts`.
- Teilesegment `[Name.Teil]`: Schlüssel ist derselbe wie `interface-layout.md`.

Zulässige Werte für INI `Type` (vollständige Tabelle):

| `Type` | Knotentyp | Bemerkungen |
|---|---|---|
| `Button`, `Text`, `Row`, `Column`, `CameoGrid` | Gleicher Name | Neue vom Dokument zugelassene Komponenten |
| `Battlefield` | `Field` | Alias  |
| `PowerBar` | `Bar` | Alias  |
| `Panel` | `Panel` | Sie können nur den Wert ändern, nicht den Typ |
| `Radar` | `External` (Minikarte, §12.5) | ändern |
| `Tabs` | `Row`, enthält vier `Button` (`Command = Tab:<Name>`, `ActivateOn = Press`) | Von der Bibliothek erzeugt; die Reihenfolge der Tabs entspricht `interface-layout.md` |
| Andere | — | `LayoutProblem`, überspringen |

Korrespondenz zwischen INI-Schlüsseln und Attributen: `Art` → `Picture` (Button, Bild, Dekoration); `Rows` → `GridRows` im Raster, nicht anwendbar in der Liste; `Columns` → `Columns` (Anzahl der Spalten im Raster); `Movable=yes|no` → `Movable` (Standard: Seitenleiste `Credits`, `Top`, `Radar`, `Middle`, `Cameos`, `Power` und Battlefield `Messages`, `Timers`, `Banner`, Liste bearbeiten von `interface-layout.md`).

### 11.2 Wert von `Hold`

Neun Positionen (`TopLeft`, `Top`, `TopRight`, `Left`, `Middle`, `Right`, `BottomLeft`, `Bottom`, `BottomRight`) oder vier Seiten (Seitenleisten `Left`, `Right`, `Top`, `Bottom`). INI unterscheidet nicht zwischen Groß- und Kleinschreibung. Die `Left`, `Right` Kanten der Seitenleiste: untergeordnete Knoten sind vertikal gestapelt (`Column`); die Kanten `Top`, `Bottom`: Die untergeordneten Knoten sind horizontal angeordnet (`Row`).

### 11.3 Die Größen-INI schreiben

- `Rest` wird nur verwendet, wenn die Dokumentation dies zulässt; anderswo ist es `LayoutProblem`.

### 11.4 `Field`

- `Field` ist ein Knoten im `Screen` Raum. Die Größe ist der im Ansichtsfenster verbleibende Platz abzüglich der Seitenleiste und der Befehlsleiste.
- Untergeordnete Knoten: `Messages` (`ChatLog`), `Timers` (`Column`), `Banner` (`Text`, `Space { Screen, Middle }`), `Powers` (`Column`’s `Button`).
- Die Bannerzentrierung unterliegt `Field`.

### 11.5 Timer

`Timers` ist `Column`, `Hold=BottomRight`. Die INI-Version hat nur numerische Werte, die API-Version ist `Row { Text(Label), Text(Bind="Timer.<n>") }` für jeden Timer.

### 11.6 Bearbeiten des Player-Layouts

Die Bibliothek ist für die gesamte Bearbeitungsoberfläche verantwortlich:

- `begin_edit(side)`: Bearbeitungsmodus aufrufen. Nur der Knoten `Movable` nimmt teil; die Bibliothek zeichnet Umrisse, Namensschilder und zwei Schaltflächen **Speichern** und **Zurücksetzen** (in die Bibliothek integriert, nicht in den Hostknoten).
- Ziehen: Bibliothek aktualisiert `X`, `Y` (relativ zum `Anchor`-Bereich des Knotens: `Dlu`, `Logical` oder `Screen`, konsistent mit dem Knotenbereich). `Hold` Kann nicht durch Ziehen geändert werden.
- Speichern: Die Bibliothek berechnet die `OverrideChange`-Liste, verlässt den Bearbeitungsmodus und gibt `LayoutEdited { side, changes }` aus. Der Host schreibt `changes` an das `veraui.ini` des Spielers.
- Zurücksetzen: Die Bibliothek stellt die Seite auf **Mod-Layout** (`load_layout`s `mod_file` Kopie des Datensatzes, ohne Player-Overlays) zurück und gibt `LayoutReset { side, changes }` aus; immer noch im Bearbeitungsmodus. Nachfolgende Speicherungen vergleichen nur die Unterschiede zwischen dem aktuellen Drag und dem Modullayout.
- Esc: Die Bibliothek verlässt den Bearbeitungsmodus, stellt alle Ziehvorgänge wieder her und gibt `LayoutCancelled { side }` aus.
- `end_edit(side, save)`: Der Host beendet die Bearbeitung (z. B. wenn das Spiel beginnt). `save = true` entspricht Speichern (gibt `LayoutEdited` aus), `save = false` entspricht Esc (gibt `LayoutCancelled` aus).
- Die Bibliothek führt keine E/A durch. `OverrideChange { section: String, key: String, value: Option<String> }`; `section` ist der vollständige Abschnittsname, z. B. `Mine.Side`; `value = None` bedeutet Löschen.

### 11.7 Layoutlader und Zusammenführung

```rust
pub fn parse_layout(bytes: &[u8], ctx: &LayoutContext) -> LayoutOutcome;
pub fn merge_layout(base: &LayoutFile, overlay: &LayoutFile) -> LayoutFile;   // merge by key, overlay wins
pub fn build_layout(layout: &NamedLayout, retail: &RetailLayout) -> NodeSpec;

pub struct LayoutContext<'a> {
    pub known_commands: &'a dyn Fn(&str) -> bool,
    pub tab_items: &'a dyn Fn(&str) -> Vec<Item>,
    pub supported_version: i32,               // currently 1 in the library
}

pub struct LayoutOutcome {
    pub file: LayoutFile,                      // always returned: the usable parts load as usual
    pub problems: Vec<LayoutProblem>,
}
pub struct LayoutFile { pub sides: BTreeMap<SideId, NamedLayout>, pub default: Option<NamedLayout> }
pub struct NamedLayout { pub name: String, pub parts: Vec<NodeSpec>, pub version_ok: bool }
pub struct LayoutProblem { pub line: u32, pub section: String, pub key: String, pub reason: String }
```

- Verwendung des Player-Overlays: Hosten Sie zuerst die Moduldateien `parse_layout`, dann die Playerdateien `parse_layout` und führen Sie sie mit `merge_layout(base, overlay)` zusammen. Der Schlüssel des Overlays gewinnt; die Abschnitte, die sich im Overlay, aber nicht im Modul befinden, gelten als „nicht im Layout“ und werden nicht verwendet („Nicht gültig in anderen Modulen“ in §11.6).
- Beim Parsen wird immer `LayoutOutcome` zurückgegeben.
- `version_ok = false`: Verwenden Sie auf dieser Seite `RetailLayout` und notieren Sie das Problem.
- `Command=` Nicht erkannt von `known_commands`: Die Komponente wird nicht angezeigt und das Problem wird protokolliert.
- `Tab=` Erweitern Sie das erstellbare Objekt dieser Registerkarte um `tab_items`.
- `Label` tritt gleichzeitig mit `Value` auf: Um das Problem zu protokollieren, verwenden Sie `Value`.
- Verschachtelte Zeilen oder Spalten: Das Problem wird protokolliert und verschachtelte Teile werden ignoriert.
- Unbekannter Schlüssel, unbekannter Teil, nicht zulässig `Type`: Problem protokollieren, überspringen.

### 11.8 Originallayout

- `RetailLayout` ist der integrierte Wert der Bibliothek (`retail_layout()`), und die ursprüngliche Wertetabelle wird vom Spiel bereitgestellt (der ursprüngliche Wert von `ui/match_layout.rs`). Die Bibliothek verfügt nicht über integrierte Ressourcen.

## 12. Rendering und Backend

### 12.1 Renderer

```rust
pub struct Renderer { /* wgpu-Pipelines, Glyphenatlas, Texturtabelle; vom Host gehalten */ }

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Renderer;   // the format is fixed at creation
    pub fn set_smooth(&mut self, on: bool);
    pub fn register_texture(&mut self, w: u32, h: u32, rgba: &[u8]) -> TextureId;
    pub fn update_texture(&mut self, id: TextureId, rgba: &[u8]);
    pub fn register_external(&mut self, view: &wgpu::TextureView, size: (u32, u32)) -> ExternalId;
    pub fn update_external(&mut self, id: ExternalId, view: &wgpu::TextureView, size: (u32, u32));
}

pub struct FrameTarget<'a> {
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub view: &'a wgpu::TextureView,         // the sRGB target before presentation
    pub size: (u32, u32),
    pub pre_pass: &'a mut dyn FnMut(&mut wgpu::CommandEncoder),
}
```

- `Renderer` Speichern Sie Klone von `Device` und `Queue`, wenn `new` (WGPU-Handles werden referenziert). Der Host kann später seine eigene Referenz verwerfen.
- Das Zielformat ist festgelegt: Um das Format zu ändern, müssen Sie ein neues `Renderer` erstellen.
- `Gui::draw(&mut frame, &mut renderer)`: Rufen Sie zuerst `pre_pass` auf, zeichnen Sie dann die Schnittstelle und übergeben Sie schließlich (falls aktiviert) den Filter.

### 12.2 Bilder und Vorschauen

```rust
pub enum Picture { Named(String), Texture(TextureId) }
pub trait Assets {
    fn resolve_image(&self, name: &str) -> Option<ImageRef>;
    fn image_pixels(&self, image: ImageRef) -> Option<RgbaImage>;
}
```

- `Named` Hochgeladen bei der ersten Verwendung bei `draw`. Der Host kann `preload(names, renderer)` zum Hochladen im Voraus aufrufen, bevor er die Schnittstelle betritt, um Verzögerungen im ersten Frame zu vermeiden (§2.1). Cache nach dem Hochladen.
- `Texture` wird vom Host registriert (z. B. eine zur Laufzeit generierte Kartenvorschau) und der Host ruft `update_texture` auf, um den Inhalt zu ändern.
- `pub enum Fit { Native, Contain, Cover, Stretch }`.
- `Fit`: `Native` Die Originalgröße ist nicht skaliert; `Contain` wird in gleichen Anteilen platziert; `Cover` wird in gleichen Anteilen verteilt und beschnitten; `Stretch` ist gestreckt. Verwenden Sie `Contain` für Vorschaubilder.

### 12.3 Filter

- `set_smooth(true)`: Der Ausgang des Schnittstellenkanals wird durch einen Glättungsfilter geleitet (ursprünglicher `SmoothOnlineMenus` Effekt).
- Befehl: `pre_pass` (Host-Arbeit) → Schnittstellenzeichnung → Filter (gilt nur für die Schnittstellenschicht; die Bibliothek rendert die Schnittstellenschicht in die interne Zwischentextur und setzt sie dann nach dem Filtern alphakomposit auf den Inhalt von `pre_pass`) → Host-Quantisierung.
- Interne Zwischentexturen verwenden dasselbe Format wie `Renderer::new`s `format`; die Bibliothek wählt kein anderes Format.

### 12.4 Texte und Schriftarten

```rust
pub enum FontRole { Body, Title, Small, Bitmap }
```

- Schriftarten: integrierte Schriftarten (21 Dateien), GAME.FNT-Bitmap-Schriftart (`FontRole::Bitmap`, abhängig von `assets::fnt_file`, ca. 405 Zeilen, eigenständig), Parley 0.12 + Swash 0.2.10 (andere `FontRole`).
- `is_cjk_sized` (`i18n/mod.rs:121`) gehört zur Textmessung und wird in die Datenbank verschoben.
- `CustomCanvas` kann keinen Text zeichnen; wenn Text benötigt wird, rendert der Host ihn zunächst in eine Textur und verwendet dann `Picture::Texture`, um ihn anzuzeigen.

### 12.5 Externe Texturen (Minikarte)

- Das Radar ist der Knoten `External`, `Texture` zeigt auf `ExternalId` und `Mapping` ist die Position und Größe des Bildes innerhalb des Knotens (INIs `MapX`, `MapY`, `MapWidth`, `MapHeight`).
- `ExternalPointer.local` sind **Texel-Koordinaten** (Bereich 0..Breite, 0..Höhe, dasselbe wie `size` für `register_external`). Die Bibliothek gibt die Zeigerposition innerhalb des Knotens nach der inversen Transformation von `Mapping` und `Fit` an, unabhängig von der oberen linken Ecke des Knotens.
- Der Host ruft bei jedem Frame `update_external` auf; die Bibliothek speichert keine externen Texturen zwischen.
- Ansichtsfensterfeld (weißes Rechteck): `Custom` Knoten, `HitTest = 0`, blockiert also keine Kartenklicks (Problem mit Version 4).
- Die Größe und Position der Minikarte: `Width`, `Height`, `Mapping` zur Laufzeit ändern; Neugestaltung der Bibliothek.
- Das „Radar“-Widget der ursprünglichen Seitenleiste (`Radar`) wird zum Knoten `External` im Layout (§13.1).

### 12.6 `Custom` Knoten

```rust
pub type CustomDraw = Box<dyn FnMut(&mut CustomCanvas, Rect, Option<Rect>)>;  // node rect, host data each frame (Prop::Rect)
pub struct CustomCanvas { /* fill(rect, rgba), outline(rect, rgba, width), picture(Picture, rect); kein Text, keine GPU */ }
```

- Der Rückruf wird im Schnittstellenkanal ausgeführt und kann nur die Methode `CustomCanvas` verwenden.
- Der dritte Parameter ist der vom Host über `set(id, Prop::Rect, Value::Rect(r))` in jedem Frame festgelegte Wert (`None`, falls nicht festgelegt), der für alle Frame-Daten wie den Viewport-Frame verwendet wird.
- `set_custom(id, draw)` Rückruf registrieren (§2.1).

### 12.7 Cursor

Die Bibliothek zeichnet den Cursor nicht. `InputResult.cursor` Gibt die Form zurück, die der Host anzeigen soll; der SHP-Cursor des Spiels wird vom Host gezeichnet.

## 13. Konsistenz mit INI

### 13.1 Einheitliche Regeln und bekannte Unterschiede

| Regeln | Entscheidungen |
|---|---|
| `Type` Aliase | `PowerBar` ist `Bar`, `Battlefield` ist `Field` (vollständige Tabelle in §11.1) |
| `Label` und `Value` von `Text` | gleichzeitig erscheinen: `LayoutProblem`, verwenden Sie `Value` |
| `CellX`, `CellY` | Die Position des ersten Symbols (Originalschlüssel, reserviert) |
| `CellWidth`, `CellHeight` | Der Layout-Reader unterstützt bereits (`Cameos`); die API für diesen Entwurf verwendet `CellSize` |
| `ActivateOn=Press` | Noch nicht in INI unterstützt (§16) |
| Chat-Eingabezeile | Unabhängig von `Edit`, nicht Eigentum von `ChatLog` |
| Zeilen- und Spaltenschachtelung | API erlaubt; INI nicht erlaubt (`LayoutProblem`) |
| Timer-Tag | API: `Row { Label, Bind }`; INI nur numerischer Wert (bekannter Unterschied) |
| Radar | Die Komponente `Radar` von INI entspricht `External`; `MapX` usw. entsprechen `Mapping` |
| Seitenleistenkante | `Hold` aus der INI wird beim Laden des Layouts festgelegt; zur Laufzeit ändern mit `set(Prop::Hold)` (§7.2) |

### 13.2 Laufzeitform des Radars

- Minikarte ein- oder ausblenden: `Visible`.
- Größenwechsel: Hosteinstellungen `Width`, `Height` und `Mapping`, Neuanordnung der Bibliothek.

### 13.3 Kartenklick

- Ein Klick auf die Karte (Links- oder Rechtsklick auf das Schlachtfeld) führt nicht durch den Knoten `External` der Schnittstellenbibliothek, `External` deckt nur die Minikarte ab.
- Wenn `input()` das Ereignis nicht verbraucht hat, beurteilt der Host, ob der Klick auf dem Schlachtfeld erfolgt und verarbeitet den Kartenklick. Die `CaptureMapClick`-Semantik des RFC wird von der Host-WASM-Brücke implementiert.

## 14. Host-Adapter

Die Bibliothek ist nicht von winit abhängig. Der Host-Adapter ist verantwortlich für:

- Schlüsselcode-Übersetzung (Plattform → `Key`);
- scrollCalculate(pixel → row, §8.8);
- Cursorposition und Modifikatortasten;
- Vorbearbeitung und Einreichung von IME (Bereich von `focus_rect()`);
- Neuzeichnung der Tür, Änderungen der Oberflächengröße;
- Gestaffelte Verteilung (§14.2).

### 14.1 Der auf der Spielseite verbleibende Teil

`ModalPage`, `ScreenPage`, `GameScreen` Aufzählungen; Planmodus und Hotkeys; Netzwerk-Warteseiten; Ereignishaltung für simulierte Threads; RGB565-Rendering; SHP-Cursor; CSF-Text; Original-Layout-Wertetabelle (`RetailLayout`); Kartenklicks (§13.3).

### 14.2 Eingabeebenen

1. Wenn sich der IME in der Zusammensetzung befindet, übergibt der Host das Ereignis zuerst an den IME.
2. Rufen Sie `Gui::input(event, now)` an; wenn `consumed` wahr ist, beenden.
3. Wenn `passthrough` `Some(node)` ist, wird es an den Host des Empfangsbereichs (Schlachtfeld oder Radar im Spiel) übergeben.
4. Ansonsten überlassen Sie es dem Spiel (Hotkeys, Befehle, Kartenklicks).

## 15. ABI-Übersetzung von RFC

### 15.1 Aufrufkorrespondenz

| RFC-Schnittstelle | Bibliotheksaufruf |
|---|---|
| `client_node_find(name)` | `find` |
| `client_node_create(kind, parent)` | `create(kind, parent, owner)` |
| `client_node_remove(id)` | `remove` |
| `client_set`, `client_set_bytes` | `set` (Byte-Werte werden zu `Value::Bytes` oder `Value::Text`) |
| `client_get` | `get` |

### 15.2 Ereignisskorrespondenz

`Click`, `Hover`, `Dismiss` entsprechen `Activated`, `Hovered`, `Dismissed` (§3.2).

### 15.3 Eigentum

- `Owner` Vom Host festgelegt.
- Die Berechtigungsregeln von RFC werden von der Host-WASM-Bridge überprüft. Die Bibliothek lehnt nur nicht vorhandene Knoten, Typkonflikte und gesperrte Schreibvorgänge ab (`Refused`).
- `MapUI=overlay`: Der neue Top-Level-Knoten des Kartenmoduls wird mit `Popup` oder einem separaten Overlay-Wurzelknoten implementiert.

## 16. Offene Fragen

1. INI-Schlüssel von `ActivateOn=Press`: Ob hinzugefügt werden soll (es wird empfohlen, ihn hinzuzufügen).
2. Modulthema (Farbe, Schriftüberlagerung): Es wird empfohlen, sich für v6 zu entscheiden.
3. Ob INI für das Layout der Menüseite verwendet werden soll: Es wird empfohlen, zunächst die Codedefinition beizubehalten.
4. Weltraumanimation (`Decoration`): Es wird empfohlen, es auf der Spielseite `Custom` zu überlassen.
5. Welche Uhr für das RFC-Ereignis `Tick` verwendet werden soll: Es wird empfohlen, beides bereitzustellen, die Entscheidung liegt bei `Clock`.
6. `Radio` Kontrolle: Reservieren Sie den Deskriptor und implementieren Sie ihn nicht.
7. `Key` Vollständige Konsistenz mit RFC-Schlüsselnamen: müssen einzeln überprüft werden.
8. Der Unterschied zwischen der Glätte der Leistungsleiste (`Smooth`, linear) und dem Schritt des ursprünglichen CdTimers: Er muss mit der Originalversion im Prototyp verglichen werden, und bei Bedarf wird der Schrittmodus hinzugefügt.
9. Ob die Option Seiten-Scrollschritt (Standard 30 Pixel) eine Modulkonfiguration zulässt: Es wird empfohlen, in v7 zu entscheiden.

## 17. Migrationsschritte

Wie v2 §14 und in Schritt 0 hinzugefügt: Schreiben Sie zuerst die Testvorrichtungen von `UiEvent`, `Value`, `Prop`, um zu überprüfen, ob `NodeSpec` jeder Schnittstelle erstellt werden kann.

## 18. Änderungen gegenüber v4

| v4 Blind Review-Frage | v5-Entscheidung |
|---|---|
| Regeln zum Schließen von Schaltflächen werden nur für die Schaltflächen „Standard“ und „Abbrechen“ definiert. `MsgButton.result` ist nicht verbunden | Die Schaltfläche kann von `Result` begleitet werden; die Schaltfläche mit `Result` wird bei Aktivierung automatisch geschlossen (`AutoClose`), `Result` tritt in `DialogClosed` ein (§6.2) |
| Ohne Überprüfung schließen | `auto_close = false`, nach Host-Verifizierung `pop_dialog` (§6.2) |
| Text geht verloren, nachdem das Dialogfeld geschlossen wurde | `DialogClosed` Mit Werteschnappschuss des benannten Steuerelements (§6.3) |
| Der Konflikt zwischen Esc und Enter im Textfeld | Edit's Esc sendet zuerst `Cancelled` und drückt dann `EscapePolicy`; Enter sendet zuerst `Submitted` und aktiviert dann die Standardschaltfläche (§8.5) |
| `Fixed` hat keine Seite und keinen Offset | `Beside { rect, side, offset }` und `Near` (§6.1, §7.5) |
| Popup-Penetration und Abfolge von Ereignissen | Zuerst `Dismissed`, `DialogClosed` und dann an die untere Schicht übergeben (§6.4) |
| Aktivierter Bereich | Wirkt auf den Teilbaum und hat keinen Einfluss auf das Schließen des Dialogfelds selbst (§8.9) |
| Die Taste ist nicht gedrückt | `Toggled` Eigenschaften (§2.3, §5.5) |
| Neuanordnung der Seitenleiste und Kantenwechsel | `Hold` Kann zur Laufzeit geändert werden, Neuanordnung der Bibliothek (§7.2) |
| Die Energieleiste blinkt segmentweise | `Segment.blink` und `Anim::Flash` (§4.3, §9.2) |
| Scroll-Button-Executor | `Command` + `Target`, von der Bibliothek ausgeführt, gibt kein `Activated` aus (§5.5) |
| Das weiße Feld des Radars blockiert den Klick | `HitTest` Eigenschaften (§2.3, §12.5) |
| `set_custom` Fehlt | §2.1 hinzugefügt |
| `Clock` Undefiniert; `sticky` Bedeutung; `Count` Doppelter Name | `Clock` Aufzählung (§2.1); `sticky` und `expires` Regeln (§5.4); Anzahl der verworfenen Dateien wurde in `Dropped` geändert (§2.3) |
| `Art`, `Rows`, `Movable`, Zusammenführung von Layoutdateien | Schlüsselkorrespondenztabelle und `merge_layout` (§11.1, §11.7) |
| Keine vollständige Tabelle für `Art`, `Type` | Vollständige Tabelle für §11.1 |
| Fokusbereich auf HUD | Fokus nur innerhalb des Dialogfelds oder `Edit` (§8.4) |
| Ausschneiden von Dropdown-Boxen in Scroll-Containern | Nicht abgeschnitten; beim Scrollen geschlossen (§5.1) |
| Breite des untergeordneten Inline-Knotens | `Row` untergeordnete Knoten verwenden `Width`, `Column` untergeordnete Knoten verwenden `Height` (§7.2) |
| `Trackbar` Numerische Anzeige und kontinuierliche Emission | `ShowValue`; Höchstens einmal pro Frame (§5.7) |
| Widersprüchliche Regeln für Chat-Beiträge | Klare folgende Regeln (§5.4) |
| `List` Tastatur und Bildlaufleisten | Tastaturregeln und `ScrollBar` Standardanzeige (§5.3) |
| Doppelklicken Sie auf Intervall | Thema `double_click_ms` (§5.3) |
| `message_box`'s `cancel` Typ und Esc | `MsgButton.cancel: bool`; Esc ist geschlossen, wenn keine Abbrechen-Schaltfläche vorhanden ist (§6.5) |
| Überspringen der wörtlichen Anzeige | Drücken Sie , um die Anzeige abzuschließen (§9.2) |
| Das `reset_layout` des Layouts überschneidet sich mit der Reset-Schaltfläche | `reset_layout` löschen; nur der Reset-Button in der Bibliothek bleibt erhalten (§2.1, §11.6) |
| `Dragged` Sowohl konsumieren als auch emittieren | Die Bibliothek hat es verarbeitet und der Host kann es ignorieren (§3.1) |
| Klicken Sie auf den Pfad der Karte | `External` deckt nur die Minikarte ab; der Kartenklick erfolgt auf dem Host (§13.3) |
| Fehlende Attribute `Target` und `Result` | §2.3 hinzugefügt |
| Gleiten und Dauer | `duration_ms` bestimmt die Dauer, `Wave` bestimmt nur die Abtastung (§9.2) |
| Dem Wert fehlen Size, Fit, ActivateOn, FontRole, Align | `Value`-Variante hinzufügen (§2.3); `Width` akzeptiert `Value::Int` (§7.3) |
| `History`, `FadeMs`, `MaxRows` sind nicht in der Attributtabelle | Zur Attributtabelle hinzufügen (§2.3) |
| `Theme` fehlt `double_click_ms`; das Dialogfeld hat keinen Titel | `Theme.double_click_ms` (§4.1); `Title` Attribute sind die gleichen wie `DialogSpec.title` (§2.3, §6.1) |
| `Count` ist mit den drei `Segments` redundant | das wiederholte `Count` löschen; die Segmentanzahl entspricht der Länge von `Segments` (§4.3, §5.6) |
| Eine gebundene Leistungsanzeige kollidiert mit `Anim::Fill` | `Smooth`-Eigenschaft: die Bibliothek glättet intern; eine gebundene Bar lehnt `Anim::Fill` ab (§5.6) |
| Die Gleiteinheit und der Startpunkt sind undefiniert | Logische Canvas-Pixel; `slide_in` Vom Rand des Ansichtsfensters hineingleiten (§9.2) |
| Animation blockiert den Eingabebereich | `Slide` blockiert das gesamte Dialogfeld; `Reveal` blockiert nicht (§9.2) |
| Buchstabentasten dringen ein, wenn die Modalbox geöffnet wird | `Modal` verbraucht alle Schlüssel und Texte; `Page` verbraucht nur Navigationstasten (§8.6) |
| Der HUD-Fokuskonflikt zwischen §8.4 und §8.6 | Fokus nur im obersten Dialogfeld oder in einem `Edit`, das `set_focus` setzt (§8.4) |
| `DialogClosed` Werte-Snapshot-Bereich | Alle benannten Knoten im Dialogbaum, einschließlich ausgeblendeter und deaktivierter Knoten, einschließlich `List.Selected` (§6.3) |
| Der Besetztstatus und `EscapePolicy` können nach Drücken von | nicht geändert werden Busy-Box-Modus; beim Pushen behoben, Änderungen müssen erneut gepusht werden (§6.2) |
| `Gui` Thread | Wird nur im UI-Thread verwendet; simuliert Thread über Host-Kanal (§2.1) |
| `Edit.Text` legt fest, ob Code `TextChanged` auslöst | Nicht gesendet; nur Benutzereingaben werden gesendet (§8.3) |
| Position des Eingabeaufforderungsfelds am Cursor | Zeiger unten rechts 12×16, umdrehen und festklemmen (§4.4) |
| Dem Layout fehlen die Endbearbeitungsoberfläche und die Basislinie | `end_edit(side, save)`; `load_layout` Modulbasislinie aufzeichnen (§2.1, §11.6) |
| `Tabs`, `Radar`, `Panel` Zuordnung | `Panel`→`Panel`; `Radar`→`External`; `Tabs`→`Row` Vier Schaltflächen hinzufügen (§11.1) |
| Verhalten, wenn `[Layouts]` fehlt; Kodierung | Alle `RetailLayout`, kein Problem; UTF-8 und BOM (§11.1) |
| Anordnung der oberen und unteren Kanten der Seitenleiste | Links und rechts vertikal, oben und unten horizontal (§11.2) |
| Zeitpunkt des Bild-Uploads | `preload(names, renderer)`; Standardmäßig wird beim ersten Zeichnen hochgeladen (§12.2) |
| Mittleres Texturformat | Identisch mit Rendering-Format (§12.3) |
| Alle Frame-Daten des Radar-Viewport-Frames | `Prop::Rect` wird an `CustomDraw` übergeben (§12.6) |
| `ExternalPointer.local` Koordinatenraum | Texturpixelkoordinaten (§12.5) |
| `OverrideChange.section` Format | Vollständiger Abschnittsname `Mine.Side` (§11.7) |
| Die Definitionsorte von `ActivateOn`, `FontRole`, `Fit` | definiert in §8.2, §12.4 bzw. §12.2 |

## 19. Inhalte, die nicht in diesem Dokument enthalten sind

Spielregeln, Simulation, Erstellungsreihenfolge, Leistungs- und Produktionslogik, Radarnebel- und Ping-Verlauf, Online-Protokoll, Startvorgang, Dekodierung des Ressourcenformats, zufällige Kartengenerierung (RMG), Seed- und Kartenspeicherformat, WASM-Laufzeit selbst.
