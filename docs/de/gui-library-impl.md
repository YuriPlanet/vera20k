---
layout: default
title: "vera20k-gui: reservierte Schnittstellenbibliothek (aktuelle Situation)"
lang: de
---

# vera20k-gui: reservierte Schnittstellenbibliothek (aktuelle Situation)

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieser Artikel beschreibt die API und das Verhalten, die derzeit von `crates/gui/` (Crate `vera20k-gui`) bereitgestellt werden. Siehe `docs/en/gui-library-api.md` für den Designentwurf (v6); in diesem Artikel werden die implementierten Teile und tatsächlichen Unterschiede aufgeführt. Die nicht implementierten Teile des Entwurfs sind in §9 aufgeführt.

Die Bibliothek ist nur für den Knotenbaum, das Eingaberouting, den Dialogstapel und den Steuerungsstatus verantwortlich. **Das Zeichnen erfolgt vollständig durch den Host**: Der Host liest den Baum (Eigenschaften, `list_view`, `combo_drop_down`, `caret_visible` usw.) und zeichnet ihn mit seinem eigenen Renderer. Gui hat keine `Renderer`, `Theme`, Ressourcen oder wörtlichen Maße.

Das Steuerungsverhalten wird von der Shell-Owner-Draw-Steuerung von gamemd übertragen, und jedes Modul gibt neben dem Code die native Funktionsadresse an.

## 1. Modul

| Modul | Inhalt |
|---|---|
| `gui` | `Gui`, Eingabe- und Ereignistypen, Dialogfeldstapel |
| `node` | `Tree`, `NodeId`, `NodeKind`, `Prop`, `Value`, `Refused` |
| `spec` | `NodeSpec` und `create_tree`, `find_id`, `id_of` |
| `shell` | Öffentliche Kontrollgeometrie und Verhaltensunterstützung: `geom` (`RectPx`=`Rect`, `ShellScale`, `ScaledRects` und `scaled_rects!`, `fit_window`, `layout_on`), `list` (Listen- und Bildlaufleistengeometrie), `combobox` (Dropdown-Fenster), `new_edit` (Neuer Text, Cursor und horizontales Scrollen bearbeiten), `trackbar`, `button` (Tastenrahmen und Blinken) |
| `time` | Host-Uhr (nativ `std::time`, im Browser `web-time`) |
| `widget` (Privat) | Verschiedene Bedienelemente reagieren auf Drücken, Ziehen, Loslassen, Rad, Taste und Timer |

`ShellScale` erkennt keine Spielgröße: Es skaliert die vom Host im Fenster angegebene Basisgröße (`ShellScale::unscaled(w, h)`, `ShellScale::fit(base_w, base_h, screen_w, screen_h)`, `in_window`) proportional; wenn `is_unscaled` alles beim Alten bleibt. Die Pixelkonstanten in `list`, `combobox`, `trackbar` sind die **Standardmessungen**, die von der nativen Gamemd-Steuerung gemessen werden, und der Host kann sie gemäß seinem eigenen Text (`RowHeight`, `ListMetrics`) festlegen.

Das Layoutwissen des Yuri's Revenge-Frontends befindet sich nicht in der Bibliothek, sondern im `src/ui/shell/` der Engine: `geom` (800×600-Benchmark `SHELL_BASE_W/H`, `RETAIL_SCALE`, `shell_scale`, nur 800×600 und 640×480 behalten das ursprüngliche Layout bei `shell_scale_for_window` (`AllowModeToggle`), `fit_window`, DLU→Pixel, rechtes Feld mit SDBTNANM-Schaltflächenspalte), `checkbox` (`CheckboxFace`: `cue_i`/`cce_i*.pcx` Erscheinen des Kontrollkästchens mit `0x4E5` Zwei-Zustands-Regel), `descriptor` (Dialogressourcen-ID `DialogResourceId` und Verankerungsregeln), `layout` (Layoutprozess und Statuszeilen), `paging`, `static_reveal`, `warning_monitor`.

Die Bibliothekstests verwenden nur Dinge in `crates/gui/`. Testen nativer Ausführungsergebnisse mit `tools/storage_oracle/` (Dialog-Reflow, statische Timer und native Steuerelemente für Schaltflächenrahmen, Listenschiebereglerhöhen und Schieberegler) in der Gruppe `src/ui/shell/native_fixtures.rs` (`tests_ui`) der Engine.

## 2. Bäume und Knoten

- `Gui::new(max_nodes)`: Wenn die Anzahl der Knoten die Obergrenze erreicht, gibt `create` `Refused::Limit` zurück.
- `create(kind, parent)`, `set(id, prop, value)`, `get(id, prop)`, `remove(id)` (zusammen mit Teilbäumen). `NodeId` Bei Algebra gibt die alte ID nach dem Löschen `Refused::Stale` zurück; wenn der Attributwerttyp oder Knotentyp nicht übereinstimmt, wird `Refused::WrongKind` zurückgegeben.
- `NodeSpec` Deklarativ einen Teilbaum beschreiben: `NodeSpec::new(kind).id(..).label(..).tooltip(..).with(prop, value).child(..)`; `create_tree(&spec, parent)` Alles oder nichts vervollständigen, `NodeId` der Wurzel zurückgeben.
- Das Steuerelement wird über die Ganzzahl-ID des Hosts angesprochen (`Prop::Id`, normalerweise die Dialogressourcen-ID): `find_id(root, id)` sucht nach dem ersten in der Baumreihenfolge, `id_of(node)` schaut zurück. Es gibt keine lokalen Namen oder Handle-Typen.
- `Rect` ist das Bildschirmpixel (nicht relativ zum übergeordneten Knoten). `Visible` und `Enabled` werden entlang der Vorfahren vererbt.
- `Label`, `Text`, `Tooltip` sind CSF-Schlüssel oder wörtlicher Text, der vom Host analysiert und gezeichnet wird.

### 2.1 `NodeKind`

`Panel`, `Dialog` (Behälter); `Text`; `Button`, `Checkbox`, `Combo`, `List`, `Trackbar`, `Edit`, `ScrollBar` (interaktiv). `ScrollBar` ist eine unabhängige vertikale Bildlaufleiste, die die vom Host selbst angeordneten Zeilen umdreht.

### 2.2 `Prop`

| Eigentum | Wird für | verwendet Bedeutung |
|---|---|---|
| `Id` | Alle | Host-ID |
| `Visible`, `Enabled` | Alle | Vererbt; Deaktivierte Knoten können weiterhin mit der Maus bewegt werden (Statuszeilenhilfe), Druckvorgänge werden nicht akzeptiert |
| `Rect`, `HitRect` | Alle | Position; Zeigertrefferbereich (Standard ist `Rect`) |
| `Text`, `Label`, `Tooltip`, `Color`, `DisabledColor`, `Align`, `TextInset` | Anzeige | Für Host-Zeichnung |
| `Toggled` | Knopf | Beleuchtet das vom Host festgelegte Erscheinungsbild (die aktuell ausgewählte Schaltfläche). |
| `Default`, `Cancel` | Knopf | keinen Befehl enthält |
| `Checked` | Kontrollkästchen | Prüfen |
| `Pos`, `Min`, `Max`, `Step`, `ShowValue`, `ScaleScreen` | Trackbar (`Pos`, `Max` wird auch in ScrollBar verwendet) | Werte und Bereiche |
| `Items`, `RowCount`, `Selected`, `Top`, `VisibleRows` | List, Combo (`RowCount`, `VisibleRows` werden auch für ScrollBar-Schieberegler verwendet) | Zeile, Auswahl, Erste Zeile |
| `RowHeight` | Liste, Kombination | Zeilenhöhe (von ScrollBar nicht akzeptiert) |
| `NoSelectionFill`, `MultiSelect`, `SelectedRows`, `WheelStep` | Liste | Chatverlauf, Mehrfachauswahl, Anzahl der Scrollradzeilen pro Raster (Standard 3) |
| `Open`, `OpenAnywhere`, `PopupBottom`, `PopupWiden`, `PopupFlipBelow`, `PopupRect`, `PopupHidden`, `Swatches` | Kombi | Dropdown-Fenster |
| `WheelPicks` | Kombi | Wenn das Dropdown-Fenster geöffnet wird, wählt das Scrollrad benachbarte Zeilen aus und schließt sich lautlos (§4.2) |
| `FocusTarget` | Alle (Etiketten) | Konzentrieren Sie sich beim Drücken zunächst auf das Bearbeitungsfeld der Host-ID (§4.1) |
| `MaxLen`, `MaxBytes`, `ByteOnly`, `Rejected`, `Allowed`, `Password`, `SelectOnFocus`, `AllSelected`, `Caret` | Bearbeiten | Eingabefilter und Cursor; `Top` ist die erste sichtbare Einheit |
| `KeepsBlink` | Bearbeiten | Tab startet den blinkenden Cursor nicht neu, wenn ihm der Fokus gegeben wird |
| `Multiline` | Bearbeiten | NewEdit Mehrzeiliger Stil: Enter fügt CRLF an das Ende an (`0x00614DEB`, nicht eingeschränkt durch `MaxLen`, der Cursor bewegt sich nicht), sendet `TextChanged` und `Submitted`; Entfernen Sie das letzte CR/LF und aktivieren Sie die Schaltfläche `Default` erst dann weiter, wenn der Text nicht leer ist |
| `TextInset` | Bearbeiten | Der innere Rand des Textbereichs des gerahmten Bearbeitungsfelds; `keep_caret_in_view` berechnet die Anzeigebreite basierend auf diesem |
| `TabStop` | Interaktiver Knoten | Tabstopppunkt (`Edit` Der Standardwert ist, andere Typen müssen festgelegt werden) |
| `PressThrough` | Alle | Bewegen Sie den Mauszeiger, aber durch Drücken und Loslassen gelangen Sie zum Knoten darunter |
| `Draggable`, `DragThreshold`, `DropTarget` | Alle | Drücken Sie, um den Pixelabstand vor dem Hochziehen nach oben zu ziehen und den gezogenen Knoten zu erhalten (§4.1) |

## 3. Dialogstapel

- `push_dialog(root, DialogKind::Page | Modal)`: `root` muss ein vorhandener `Dialog` Knoten sein. Nur das obere Dialogfeld empfängt Eingaben; `Modal` verbraucht alle verpassten Eingaben. Das `Modal`, dessen Wurzelknoten auf `Rect` gesetzt ist, gibt `PressedOutside { dialog }` aus, wenn es außerhalb des Rechtecks gedrückt wird.
- `pop_dialog` (Knoten gleichzeitig löschen), `raise_dialog`, `top_dialog`, `dialog_root`, `dialogs`.
- Jedes Dialogfeld speichert seinen eigenen Zeigerstatus: Erfassen, Hover, Fokus, offenes Dropdown-Fenster. Von einem Modal abgedeckte Seiten behalten ihr gedrücktes Aussehen und ihren Fokus. `reset_pointer`, `drop_pointer_in`, `cancel_pointer` Erfassung verwerfen und schweben.
- `set_dialog_scale(id, ShellScale)`: Native Steuerungsarithmetik, die Gerätekoordinaten wieder den Basisabmessungen zuordnet.
- `set_base_scale(ShellScale)`: Die unskalierte Zuordnung des Hosts, d. h. die Skalierung des neuen Dialogfelds vor `set_dialog_scale` und der Basis des Schiebereglers `ScaleScreen` entsprechend seiner rechteckigen Größe `in_window`; wenn es nicht festgelegt ist, ist es `ShellScale::IDENTITY` (das Rechteck wird so zugeordnet, wie es ist).

## 4. Eingabe

`input(InputEvent, now: UiMs) -> InputResult { consumed }`. Die Zeit wird vom Host bereitgestellt (Millisekunden); `poll(now)` führt den Timer aus (Bildlaufpfeil platzt) und gibt die nächste Frist zurück.

`InputEvent`: `PointerDown`, `PointerUp` (`MouseButton::Left`/`Right`), `PointerMove`, `Wheel { lines }` (die vom Host konvertierte Rasternummer ist positiv), `Key(Key)`, `Text(String)` (einschließlich IME-Übermittlung).

`Key`: `Enter`, `Escape`, `Tab`, `BackTab` (Umschalt+Tab), Richtungstasten, `Home`, `End`, `PageUp`, `PageDown`, `Backspace`, `Delete`.

### 4.1 Hinweise

- Treffer: Unter den sichtbaren Knoten enthält der Trefferbereich den Punkt und der Typ ist interaktiv (oder `Text` mit `Tooltip`), der **erste** in der Baumreihenfolge** (Shell-Steuerelemente überlappen sich nicht). `PressThrough` überspringen, wenn gedrückt.
- Schaltfläche: erfasst gleichzeitig `Pressed` beim Drücken; zeigt das gedrückte Erscheinungsbild (`shows_pressed`) an, während es noch darauf ist; sendet `Activated`, wenn es auf derselben Taste losgelassen und aktiviert wird. Die Aufnahme geht verloren, wenn sie deaktiviert wird, solange sie gedrückt gehalten wird.
- Kontrollkästchen: Zum Umschalten drücken (nur auf dem linken 18×18-Symbol, wenn `HitRect` eingestellt ist, den gesamten Bereich), `Changed { Bool }` senden.
- Schieberegler und `ScrollBar`: Ziehen Sie mit dem Schieberegler und springen Sie zur Position entlang der Spur. `Changed { final_: false }` während des Vorgangs, `final_: true` bei der Freigabe.
- Liste: Wählen Sie die Zeile zum Senden von `ListSelected` aus, doppelklicken Sie auf (`set_double_click`, um die Zeit und den Bereich festzulegen), um `ListDoubleClicked` zu senden, scrollen Sie, um `Scrolled` zu senden; Halten Sie den Pfeil der Bildlaufleiste gedrückt, um kontinuierlich zu senden.
- Kombinationsfeld: Drücken Sie auf den Pfeilbereich, um das Dropdown-Fenster zu öffnen (`ComboOpened`). Wenn das Dropdown-Fenster geöffnet wird, erhält es zunächst alle Zeigereingaben aus dem Dialogfeld; Wählen Sie die Zeile `Changed { Int }` aus und schließen Sie sie (`ComboClosed`).
- Bearbeitungsfeld: Drücken, um den Fokus zu erhalten und den blinkenden Cursor neu zu starten; Platzieren Sie den Cursor nicht entsprechend der Position.
- Tag: Wenn Sie mit der linken Maustaste auf den schwebenden `FocusTarget`-Knoten klicken (aktiviert oder nicht), legen Sie zunächst den Fokus auf `Edit` mit der Host-ID im selben Dialogfeld (wie bei `set_focus`: kein Ereignis, der Cursor blinkt weiter) und drücken Sie dann, um den Vorgang wie gewohnt durchzuführen.
- Bewegen Sie den Mauszeiger über die Änderungsnachricht `Hovered { entered }`.
- Ziehen: Drücken Sie auf den Knoten `Draggable` (und dieses Drücken wird vom geöffneten Dropdown-Fenster nicht empfangen), um ein Ziehen zu starten. Der Zeiger verlässt den gedrückten Punkt auf einer beliebigen Achse und erreicht `DragThreshold` des Knotens (Pixel; 0 bedeutet die erste Bewegung), bevor der Zug beginnt. Dann schließt die Bibliothek das offene Dropdown-Fenster ohne Ereignis und sendet `DragStarted`. Jede weitere Bewegung sendet `DragMoved { x, y, target }`; `target` ist der erste sichtbare `DropTarget`-Knoten in Baumreihenfolge unter dem Zeiger (er muss den Druck nicht angenommen haben). Wenn es beim Freigeben nach oben gezogen wurde, senden Sie zuerst `Dropped { node, target }` und führen Sie dann die Freigabe wie gewohnt durch. Drücken, ohne nach oben zu ziehen, ist immer noch ein Klick. `drop_pointer_in` / `cancel_pointer` Ziehen beenden. Der Host verwendet `drag()` (`DragView { node, at, carrying, target }`), um den gezogenen Inhalt zu zeichnen und zu bestimmen, ob das Ziel ihn akzeptiert.
- Drücken Sie außerhalb des modalen Felds: Wenn die Oberseite des Stapels `Modal` ist und sein Wurzelknoten auf `Rect` gesetzt ist, drücken Sie außerhalb des Rechtecks, um `PressedOutside { dialog }` zu senden (klicken Sie auf das geschlossene Feld außerhalb).

### 4.2 Walze

Scrollt durch die Zeile `WheelStep`, wenn Sie auf einem schwebenden `List` landen; ansonsten nicht verbraucht (außer bei Modalboxen). Wenn das Kombinationsfeld, zu dem das geöffnete Dropdown-Fenster gehört, auf `WheelPicks` eingestellt ist, empfängt das Scrollrad die Eingabe unabhängig von der Zeigerposition. Es wählt die angrenzende Zeile aus (ein Schritt nach oben ist die vorherige Zeile, begrenzt auf die Zeilen), schließt das Dropdown-Fenster ohne `ComboClosed` (also ohne Schließklang) und sendet `Changed { Int }` nur, wenn sich die Auswahl geändert hat. Zusätzlicher Host-Eintrag: `wheel_list(node, lines, now)` (unabhängig von der Zeigerposition, je nach Zoom des Dialogfelds, in dem sich die Liste befindet), `wheel_popup(rows, x, y, now)` (offenes Dropdown-Fenster).

### 4.3 Tastatur

- Der Fokus liegt ausschließlich auf `Edit`. Ein ausgeblendetes oder deaktiviertes (einschließlich Vorgänger) fokussiertes Bearbeitungsfeld behält den Fokus, erhält jedoch keine Tasten oder Text. Geben Sie die Bearbeitungstaste und den Text in das fokussierte Bearbeitungsfeld ein und filtern Sie nach `MaxLen`, `MaxBytes` (der Host verwendet `set_byte_len`, um die Codepagelänge anzugeben), `ByteOnly`, `Rejected`, `Allowed`; Textänderungen werden an `TextChanged` gesendet.
- Wenn sich das Dropdown-Fenster öffnet, erhält es zuerst `Enter` und `Escape`: `Enter` wählt die heiße Zeile aus und schließt sie (`ComboClosed`, `Changed`) und aktiviert die Schaltfläche `Default` nicht mehr; `Escape` schließt es einfach (kein Ereignis).
- `Enter`: Das Fokusbearbeitungsfeld sendet zuerst `Submitted` und aktiviert dann die erste `Default`-Schaltfläche in der Dialogbaumsequenz (muss aktiviert sein, kann ausgeblendet werden). `Multiline` Das Bearbeitungsfeld fügt zuerst CRLF hinzu, und wenn der Text nur CR/LF ist, stoppt Enter hier (WOL-Paging-Antwortfeld `0x11E`).
- `Escape`: Das Fokusbearbeitungsfeld sendet zuerst `Cancelled` und aktiviert dann die Schaltfläche `Cancel`.
- `Tab` / `BackTab`: Vom Fokus-Bearbeitungsfeld oder dem Nicht-Bearbeitungsfeld-Stopppunkt, an dem der letzte Tab gestoppt wurde, vorwärts/rückwärts in Baumreihenfolge zwischen den sichtbaren und aktivierten Stopps im oberen Dialogfeld und Schleife (GetNextDlgTabItem); wenn keines verfügbar ist, fahren Sie zum ersten Haltepunkt. Der Fokus verlässt das Bearbeitungsfeld, wenn er an einer anderen Stelle als `Edit` angehalten wird, und der nächste Tab wird vom Andockpunkt aus fortgesetzt. Der Host vergisst es, wenn er den Fokus setzt. Die Registerkarte bewegt sich nicht, wenn das fokussierte Bearbeitungsfeld selbst kein Dock ist. Senden Sie `FocusMoved { from, to }`.
- Tastatur für das Dropdown-Fenster (vom Host ausgewählt): `key_popup(key, now)`: Hotline nach oben und unten bewegen, Enter zum Auswählen, Esc zum Schließen (`ComboClosed` senden).
- Verbrauch: Der vom Bearbeitungsfeld akzeptierte Schlüssel, die Schaltfläche wird aktiviert, der Fokus wird verschoben oder die Oberseite des Stapels ist `Modal`.

### 4.4 Fokus und Cursor

`focus`, `focus_in(dialog)`, `set_focus` (blinkt ohne Neustart), `focus_edit` / `focus_edit_in` (blinkt zwei Sekunden lang beim Neustart von NewEdit, wenn sich der Fokus ändert), `caret_visible(node, now)`, `caret_visible_in`.

Das horizontale Scrollen des Bearbeitungsfelds (NewEdit `scroll_to_caret`, `0x00623880` wird von der ersten sichtbaren Einheit gezeichnet) wird von der GUI berechnet: `keep_caret_in_view(node, measure)` Setzen Sie `Top` auf die erste Einheit, die dafür sorgt, dass der Text vor dem Cursor in den Textbereich passt. Der Textbereich ist die Breite des Knotens `Rect`, der entsprechend der Skalierung seines Dialogfelds zurück in die Basispixelbreite konvertiert wird, minus 3 Pixel von NewEdit; das umrahmte Bearbeitungsfeld mit `TextInset` wird auf minus 2 Pixel des linken und rechten Abstands und des Cursors geändert. `measure` ist die Textbreite der Host-Schriftart (übergeben von der Engine `BitFont::text_width`). Die Schriftart gehört dem Renderer und ist in jedem Frame variabel ((`begin_frame`, Szenenrekonstruktion, Web-Schriftarten kommen nacheinander an). Die GUI kann sie nicht für längere Zeit halten, sodass der Host ihr die Messfunktion bei der ursprünglichen Scroll-Möglichkeit verleiht; Wiederholte Aufrufe ändern das Ergebnis nicht.

## 5. Ereignisse

`drain_events()` gibt die `UiEvent`-Werte in der Reihenfolge ihres Auftretens zurück: `Activated`, `Hovered`, `Pressed`, `Changed { value, final_ }`, `ListSelected`, `ListDoubleClicked`, `Scrolled { top }`, `ComboOpened`, `ComboClosed`, `TextChanged`, `Submitted`, `Cancelled`, `FocusMoved`, `PressedOutside`, `DragStarted`, `DragMoved`, `Dropped`. Ruft der Host selbst `set` auf, entsteht kein Ereignis. Soundeffekte spielt der Host anhand der Ereignisse ab.

Ereignisse, die nicht entfernt wurden, werden zusammengeführt (`append_events`, das `DialogController` der Engine wird auch beim Sammeln verwendet): Der nicht entfernte Eintritts-Hover wird beim Verlassen ausgeglichen; das `Scrolled` neben demselben Knoten behält nur den neuesten (die erste Zeile wird vom Knoten gelesen). Andere Ereignisse werden nicht zusammengeführt.

## 6. Lese- und Host-Unterstützung

- Status: `pressed`, `hovered`, `pressed_in`, `hovered_in`, `dragging`, `drag`, `shows_pressed`, `popup`.
- Liste: `list_view` (`ListView { rows, top, selected, pressed }`), `list_geometry`, `list_row_at`, `selected_rows` / `set_selected_rows`. Dazu kommen `log_rows(node, rows, dropped)` (Chat-Protokoll: am Ende neuen Zeilen folgen, sonst dieselbe Zeile weiter anzeigen) und `ensure_row_visible(node, row)` (die ganze Zeile mit minimalem Scrollen zeigen: über der ersten Zeile wird sie zur ersten, unter der letzten sichtbaren zur letzten; die erste Zeile bleibt auf den Scrollbereich begrenzt; kein Ereignis).
- Dropdown-Fenster: `combo_drop_down(node)` (`ComboDropDown` Geometrie, Hot Row, gedrückte Bildlaufleistenkomponenten), `open_popup(node, top)`, `close_popup` (Host-Vorgang, keine Ereignisse).
- Bildlaufleiste: `scrollbar_view(node)` (`ScrollBarView { bar, thumb, held }`, je nach Zoom des Dialogfensters).
- Bearbeitungsfeld: `edit_state(node)` (`NewEdit`: Text, Cursor, `Top`, Maske, ob der obere Fokus des Stapels gehalten werden soll), `set_edit_state(node, &NewEdit)` (Text zurückschreiben, Cursor, `Top`, kein Ereignis).
- Drücken Sie: `hit_at(root, x, y, press)`, damit der Host Hover- und Statuszeilen-Beurteilungen unterhalb des Dropdown-Fensters vornehmen kann.

## 7. Engine-seitiger Zugang (vera20k)

- `ui::shell::controller::DialogController` Beim Erstellen von `Gui` legen Sie `set_base_scale(RETAIL_SCALE)` fest, ordnen Sie die Dialog-ID der Engine dem Dialogstapel von `Gui` zu und geben Sie `push`, `push_modal`, `push_overlay`, `reset_to`, `ensure_active`, `on_input`, `poll`, read an und schreiben Sie Eigenschaften und Fokus nach Steuer-ID.
- Nur Tastaturadapter: `controller::gui_key(KeyCode, shift)` und `gui_input(code, shift, text)`. System-Doppelklick-Zeit und -Bereich (`set_double_click`s Eingabe): `controller::host_double_click_limits`.
- `ui::shell::page`: `ensure_built`, `sync_rects` (Steuerelemente ohne Rechteck ausblenden), `page_events` (`UiEvent` in `PageEvent` und Soundeffekte nach Steuerelement-ID konvertieren).
- Das Nachrichtenfeld (`ui::shell::modal::ShellBox`) verfügt über eine versteckte IDOK-Schaltfläche (`Default`+`Cancel`), sodass Enter und Esc beide die Antwort 1 erhalten, konsistent mit MessageBoxProc `0x005D36A0`.

## 8. Vereinbarung

- Eingabe und Zeit werden vom Host gespeist, Test und Wiedergabe sind steuerbar.
- Verhaltensänderungen unterliegen dem nativen Code und die Adresse wird neben dem Code angegeben. Das für den Spieler sichtbare Verhalten (Pixel, Interaktionen, Schlüsseleffekte auf jedem Bildschirm) bleibt während der Migration unverändert.

## 9. Noch nicht realisiert/zukünftig

Die folgenden Elemente aus früheren Entwürfen wurden nicht implementiert und werden bei Bedarf für bestimmte Bildschirme hinzugefügt:

- Thema, Renderer, Ressourcen- und Textmessung, Knotentypen wie `Image`, `Bar`, `ChatLog`, `ScrollArea`, `CameoGrid`, `Custom`, Animation und Spieluhr, Hover-Blinken;
- Layout-Engine (Anker, `Row`/`Column`, automatische Größe), `veraui.ini` Layoutdatei und Player-Layoutbearbeitung;
- `DialogSpec`, lokaler Name, `initial_focus`, `ModalResult`, `message_box`, `EscapePolicy`, `Dismissed`;
- Tastaturfokus für Schaltflächen und Listen, `Space`, Richtungstasten für Schieberegler/Listen/Kombinationsfelder (siehe `key_popup` für Kombinationsfelder);
- ABI-Übersetzung der In-Game-Schnittstelle (Seitenleiste, Minikarte, Tooltip) und WASM RFC.
