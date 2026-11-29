---
layout: default
title: "vera20k-gui: reserved interface library (current situation)"
lang: en
---

# vera20k-gui: reserved interface library (current situation) <a id="vera20k-gui保留式界面库现状"></a>

**English** · [简体中文](gui-library-impl.md) · [Deutsch](de/gui-library-impl.md)

*Machine first translation; terms, code and paths are kept as-is. The Chinese source is authoritative where wording differs.*


This article describes the API and behavior currently provided by `gui/` (crate `vera20k-gui`). See `docs/gui-library-api.md` for the design draft (v6); this article records the implemented parts and actual differences, and the unimplemented parts of the draft are listed in §9.

The library is only responsible for the node tree, input routing, dialog stack and control state. **Drawing is all done by the host**: The host reads the tree (properties, `list_view`, `combo_drop_down`, `caret_visible`, etc.) and draws it with its own renderer. Curry has no `Renderer`, `Theme`, resources or literal measurements.

The control behavior is transplanted from the shell owner-draw control of gamemd, and each module indicates the native function address next to the code.

## 1. Module <a id="1-模块"></a>

| Module | Content |
|---|---|
| `gui` | `Gui`, input and event types, dialog box stack |
| `node` | `Tree`, `NodeId`, `NodeKind`, `Prop`, `Value`, `Refused` |
| `spec` | `NodeSpec` and `create_tree`, `find_id`, `id_of` |
| `shell` | Public control geometry and behavior assistance: `geom` (`RectPx`=`Rect`, `ShellScale`, `ScaledRects` and `scaled_rects!`, `fit_window`, `layout_on`), `list` (list and scroll bar geometry), `combobox` (drop-down window), `new_edit` (NewEdit text, cursor and horizontal scrolling), `trackbar`, `button` (button frame and flashing) |
| `time` | Host clock (native `std::time`, browser `web-time`) |
| `widget` (Private) | Various controls react to press, drag, release, wheel, key and timer |

`ShellScale` does not recognize any game size: it scales the base size (`ShellScale::unscaled(w, h)`, `ShellScale::fit(base_w, base_h, screen_w, screen_h)`, `in_window`) given by the host into the window proportionally; when `is_unscaled` everything remains the same. The pixel constants in `list`, `combobox`, `trackbar` are the **default measurements** measured from the gamemd native control, and the host can set them according to its own text (`RowHeight`, `ListMetrics`).

The layout knowledge of Yuri's Revenge front-end is not in the library, but in the engine's `src/ui/shell/`: `geom` (800×600 benchmark `SHELL_BASE_W/H`, `RETAIL_SCALE`, `shell_scale`, only 800×600 and 640×480 maintain the original layout `shell_scale_for_window` (`AllowModeToggle`), `fit_window`, DLU→pixel, right panel with SDBTNANM button column), `checkbox` (`CheckboxFace`: `cue_i`/`cce_i*.pcx` appearance of checkbox with `0x4E5` two-state rule), `descriptor` (dialog resource id `DialogResourceId` and anchoring rules), `layout` (layout process and status lines), `paging`, `static_reveal`, `warning_monitor`.

The library tests only use things in `gui/`. Testing of native execution results with `tools/storage_oracle/` (dialog reflow, static timers, and native controls for button frames, list slider heights, and sliders) in the `src/ui/shell/native_fixtures.rs` (`tests_ui` group) of the engine.

## 2. Trees and nodes <a id="2-树与节点"></a>

- `Gui::new(max_nodes)`: When the number of nodes reaches the upper limit, `create` returns `Refused::Limit`.
- `create(kind, parent)`, `set(id, prop, value)`, `get(id, prop)`, `remove(id)` (together with subtrees). `NodeId` With algebra, the old id after deletion returns `Refused::Stale`; if the attribute value type or node type does not match, `Refused::WrongKind` is returned.
- `NodeSpec` Declaratively describe a subtree: `NodeSpec::new(kind).id(..).label(..).tooltip(..).with(prop, value).child(..)`; `create_tree(&spec, parent)` Complete all or nothing, return the root's `NodeId`.
- The control is addressed using the host's integer id (`Prop::Id`, usually the dialog resource id): `find_id(root, id)` looks for the first one in tree order, `id_of(node)` looks back. There are no local names or handle types.
- `Rect` is the screen pixel (not relative to the parent node). `Visible` and `Enabled` are inherited along ancestors.
- `Label`, `Text`, `Tooltip` are CSF keys or literal text, parsed and drawn by the host.

### 2.1 `NodeKind` <a id="21-c96"></a>

`Panel`, `Dialog` (container); `Text`; `Button`, `Checkbox`, `Combo`, `List`, `Trackbar`, `Edit`, `ScrollBar` (interactive). `ScrollBar` is an independent vertical scroll bar that flips the rows arranged by the host itself.

### 2.2 `Prop` <a id="22-c108"></a>

| Property | Used for | Meaning |
|---|---|---|
| `Id` | All | Host id |
| `Visible`, `Enabled` | All | Inherited; disabled nodes can still be hovered (status line help), presses are not accepted |
| `Rect`, `HitRect` | All | Position; pointer hit area (default is `Rect`) |
| `Text`, `Label`, `Tooltip`, `Color`, `DisabledColor`, `Align`, `TextInset` | Display | For host drawing |
| `Toggled` | Button | Lights the appearance (the currently selected button), set by the host |
| `Default`, `Cancel` | Button | Enter / Escape activates it (IDOK / IDCANCEL); it can be hidden, indicating that there is no command carried by the button |
| `Checked` | Checkbox | Check |
| `Pos`, `Min`, `Max`, `Step`, `ShowValue`, `ScaleScreen` | Trackbar (`Pos`, `Max` also used in ScrollBar) | Values ​​and ranges |
| `Items`, `RowCount`, `Selected`, `Top`, `VisibleRows` | List, Combo (`RowCount`, `VisibleRows` are also used for ScrollBar’s sliders) | Row, Selection, First Row |
| `RowHeight` | List, Combo | Row height (not accepted by ScrollBar) |
| `NoSelectionFill`, `MultiSelect`, `SelectedRows`, `WheelStep` | List | Chat history, multi-selection, number of scroll wheel lines per grid (default 3) |
| `Open`, `OpenAnywhere`, `PopupBottom`, `PopupWiden`, `PopupFlipBelow`, `PopupRect`, `PopupHidden`, `Swatches` | Combo | Drop-down window |
| `WheelPicks` | Combo | When the drop-down window is opened, the scroll wheel selects adjacent rows and closes silently (§4.2) |
| `FocusTarget` | All (labels) | When pressing it, first give focus to the edit box of the host id (§4.1) |
| `MaxLen`, `MaxBytes`, `ByteOnly`, `Rejected`, `Allowed`, `Password`, `SelectOnFocus`, `AllSelected`, `Caret` | Edit | Input filtering and cursor; `Top` is the first visible unit |
| `KeepsBlink` | Edit | Tab does not restart the cursor blinking when giving it focus |
| `Multiline` | Edit | NewEdit Multi-line style: Enter appends CRLF to the end (`0x00614DEB`, not restricted by `MaxLen`, the cursor does not move), sends `TextChanged` and `Submitted`; remove the last CR/LF and only continue to activate the `Default` button after the text is not empty |
| `TextInset` | Edit | The inner margin of the text area of ​​the framed edit box; `keep_caret_in_view` calculates the display width based on this |
| `TabStop` | Interactive node | Tab stop point (`Edit` The default is, other types need to be set) |
| `PressThrough` | All | Hover, but pressing and releasing drops to the node below |
| `Draggable`, `DragThreshold`, `DropTarget` | All | Press to drag up, the pixel distance before dragging up, and receive the dragged node (§4.1) |

## 3. Dialog stack <a id="3-对话框栈"></a>

- `push_dialog(root, DialogKind::Page | Modal)`: `root` must be an existing `Dialog` node. Only the top dialog box receives input; `Modal` consumes all missed input. The `Modal` whose root node is set to `Rect` will emit `PressedOutside { dialog }` when it is pressed outside the rectangle.
- `pop_dialog` (delete nodes at the same time), `raise_dialog`, `top_dialog`, `dialog_root`, `dialogs`.
- Each dialog box saves its own pointer state: capture, hover, focus, open drop-down window. Pages covered by a modal retain their pressed appearance and focus. `reset_pointer`, `drop_pointer_in`, `cancel_pointer` discard capture and hover.
- `set_dialog_scale(id, ShellScale)`: Native control arithmetic that maps device coordinates back to base dimensions.
- `set_base_scale(ShellScale)`: The host's unscaled mapping, that is, the scaling of the new dialog box before `set_dialog_scale`, and the base of the slider `ScaleScreen` according to its rectangular size `in_window`; when not set, it is `ShellScale::IDENTITY` (the rectangle is mapped as it is).

## 4. Enter <a id="4-输入"></a>

`input(InputEvent, now: UiMs) -> InputResult { consumed }`. The time is provided by the host (milliseconds); `poll(now)` runs the timer (scrolling arrow bursts) and returns the next deadline.

`InputEvent`: `PointerDown`, `PointerUp` (`MouseButton::Left`/`Right`), `PointerMove`, `Wheel { lines }` (the grid number converted by the host is positive), `Key(Key)`, `Text(String)` (including IME submission).

`Key`: `Enter`, `Escape`, `Tab`, `BackTab` (Shift+Tab), direction keys, `Home`, `End`, `PageUp`, `PageDown`, `Backspace`, `Delete`.

### 4.1 Pointers <a id="41-指针"></a>

- Hit: Among the nodes that are visible, the hit area contains the point, and the type is interactive (or `Text` with `Tooltip`), the **first one** in tree order** (shell controls do not overlap). Skip `PressThrough` when pressed.
- Button: captures concurrently `Pressed` on press; displays pressed appearance (`shows_pressed`) while still on it; sends `Activated` when released on the same button and enabled. Capture is lost when disabled while held down.
- Check box: Press to switch (only on the left 18×18 icon, if `HitRect` is set, the entire area), send `Changed { Bool }`.
- Slider and `ScrollBar`: Drag by the slider, jump to the position by the track; `Changed { final_: false }` during the process, `final_: true` when released.
- List: Select the line to send `ListSelected`, double-click (`set_double_click` to set the time and range) to send `ListDoubleClicked`, scroll to send `Scrolled`; press and hold the scroll bar arrow to send continuously.
- Combo box: Press the arrow area to open the drop-down window (`ComboOpened`). When the drop-down window is opened, it first receives all pointer inputs from the dialog box; select the row `Changed { Int }` and close it (`ComboClosed`).
- Edit box: Press to get focus and restart cursor flashing; do not place cursor according to position.
- Tag: When left-clicking on the hovering `FocusTarget` node (enabled or not), first give the focus to `Edit` with the host id in the same dialog box (same as `set_focus`: no event, the cursor keeps flashing phase), and then press to process as usual.
- Hover change message `Hovered { entered }`.
- Drag: Press the `Draggable` node (and this press is not received by the open drop-down window) to start a drag; the pointer leaves the pressed point on any axis and reaches `DragThreshold` (pixel, 0 is the first move) of the node before dragging: close the open drop-down window (no event) and concurrently send `DragStarted`, and each subsequent move sends `DragMoved { x, y, target }`, `target` The first visible `DropTarget` node in the tree order under the pointer (it does not have to receive a press). If it has been dragged up when releasing, send `Dropped { node, target }` first, and then handle the release as usual; pressing without dragging up is still a click. `drop_pointer_in` / `cancel_pointer` End dragging. The host uses `drag()` (`DragView { node, at, carrying, target }`) to draw the dragged content and determines whether the target accepts it.
- Press outside the modal box: When the top of the stack is `Modal` and its root node is set to `Rect`, press outside the rectangle to send `PressedOutside { dialog }` (click the closed box outside).

### 4.2 Roller <a id="42-滚轮"></a>

Scrolls the `WheelStep` row when landing on a hovered `List`; otherwise not consumed (except for modal boxes). When the combo box to which the open drop-down window belongs is set to `WheelPicks`, the scroll wheel will receive it regardless of the pointer position: select the adjacent row (one space up is the previous row, limited to the row), close the drop-down window without `ComboClosed` (no closing sound effect), and only send `Changed { Int }` when the selection is changed. Host additional entrance: `wheel_list(node, lines, now)` (regardless of the pointer position, according to the zoom of the dialog box where the list is located), `wheel_popup(rows, x, y, now)` (open drop-down window).

### 4.3 Keyboard <a id="43-键盘"></a>

- The focus is solely on `Edit`. A hidden or disabled (including ancestor) focused edit box retains focus, but does not receive keys or text. Give the edit key and text to the focused edit box, and filter by `MaxLen`, `MaxBytes` (the host uses `set_byte_len` to give the code page length), `ByteOnly`, `Rejected`, `Allowed`; text changes are sent to `TextChanged`.
- When the drop-down window opens it gets `Enter` and `Escape` first: `Enter` selects the hot row and closes it (`ComboClosed`, `Changed`), and no longer activates the `Default` button; `Escape` just closes it (no event).
- `Enter`: The focus edit box first sends `Submitted`, and then activates the first `Default` button in the dialog tree sequence (must be enabled, can be hidden). `Multiline` The edit box first appends CRLF, and when the text is only CR/LF, Enter stops here (WOL paging reply box `0x11E`).
- `Escape`: The focus edit box first sends `Cancelled`, and then activates the `Cancel` button.
- `Tab` / `BackTab`: From the focus edit box, or the non-edit box stop point where the last Tab was stopped, forward/backward in tree order among the visible and enabled stops in the top dialog box and loop (GetNextDlgTabItem); when neither is available, go to the first stop point. The focus leaves the edit box when stopped at a location other than `Edit`, and the next Tab continues from the docking point; the host forgets it when it sets the focus. Tab does not move when the focused edit box itself is not a dock. Send `FocusMoved { from, to }`.
- Keyboard for the drop-down window (selected by the host): `key_popup(key, now)`: Move hotline up and down, Enter to select, Escape to close (send `ComboClosed`).
- Consumption: the key accepted by the edit box, the button is activated, the focus is moved, or the top of the stack is `Modal`.

### 4.4 Focus and cursor <a id="44-焦点与光标"></a>

`focus`, `focus_in(dialog)`, `set_focus` (blinking without restarting), `focus_edit` / `focus_edit_in` (blinking for two seconds when restarting NewEdit when the focus changes), `caret_visible(node, now)`, `caret_visible_in`.

The horizontal scrolling of the edit box (NewEdit `scroll_to_caret`, `0x00623880` is drawn from the first visible unit) is calculated by the gui: `keep_caret_in_view(node, measure)` Set `Top` to the first unit that makes the text before the cursor fit into the text area. The text area is the width of the node `Rect`, which is converted back to the base pixel width according to its dialog box scaling, minus 3 pixels of NewEdit; the framed edit box with `TextInset` is changed to minus 2 pixels of the left and right padding and the cursor. `measure` is the text width of the host font (passed by the engine `BitFont::text_width`). The font is owned by the renderer and is variable every frame (`begin_frame`, scene reconstruction, web fonts arrive one after another), the GUI cannot hold it for a long time, so the host lends it the measurement function at the original scrolling opportunity; repeated calls will not change the result.

## 5. Events <a id="5-事件"></a>

`drain_events()` Return in order of occurrence `UiEvent`：`Activated`、`Hovered`、`Pressed`、`Changed { value, final_ }`、`ListSelected`、`ListDoubleClicked`、`Scrolled { top }`、`ComboOpened`、 `ComboClosed`, `TextChanged`, `Submitted`, `Cancelled`, `FocusMoved`, `PressedOutside`, `DragStarted`, `DragMoved`, `Dropped`. The host itself calls `set` without generating an event. Sound effects are played by the host based on events.

Events that have not been taken away will be merged (`append_events`, the engine's `DialogController` is also used when accumulating): the entry hover that has not been taken away will be offset when leaving; the `Scrolled` next to the same node will only keep the latest one (the first row is read from the node). Other events are not merged.

## 6. Reading and host assistance <a id="6-读取与宿主辅助"></a>

- Status: `pressed`, `hovered`, `pressed_in`, `hovered_in`, `dragging`, `drag`, `shows_pressed`, `popup`.
- List: `list_view` (`ListView { rows, top, selected, pressed }`), `list_geometry`, `list_row_at`, `selected_rows` / `set_selected_rows`, `log_rows(node, rows, dropped)` (Chat log: follow new line at the end, otherwise keep displaying the same line), `ensure_row_visible(node, row)` (display the entire line with minimum scrolling: above the first line becomes the first line, below the last visible line becomes the last line; the first line is limited to the scroll range; no event).
- Drop-down window: `combo_drop_down(node)` (`ComboDropDown` geometry, hot row, pressed scroll bar components), `open_popup(node, top)`, `close_popup` (host operation, no events).
- Scroll bar: `scrollbar_view(node)` (`ScrollBarView { bar, thumb, held }`, according to the zoom of the dialog box).
- Edit box: `edit_state(node)` (`NewEdit`: text, cursor, `Top`, mask, whether to hold the top focus of the stack), `set_edit_state(node, &NewEdit)` (write back text, cursor, `Top`, no event).
- Hit: `hit_at(root, x, y, press)`, for the host to make hover and status line judgments below the drop-down window.

## 7. Engine side access (vera20k) <a id="7-引擎侧接入vera20k"></a>

- `ui::shell::controller::DialogController` When creating `Gui`, set `set_base_scale(RETAIL_SCALE)`, map the engine’s dialog id to the dialog stack of `Gui`, and provide `push`, `push_modal`, `push_overlay`, `reset_to`, `ensure_active`, `on_input`, `poll`, read and write properties and focus by control id.
- Only keyboard adapters: `controller::gui_key(KeyCode, shift)` and `gui_input(code, shift, text)`. System double-click time and range (`set_double_click`’s input): `controller::host_double_click_limits`.
- `ui::shell::page`: `ensure_built`, `sync_rects` (hide controls without rectangle), `page_events` (convert `UiEvent` to `PageEvent` and sound effects by control id).
- The message box (`ui::shell::modal::ShellBox`) has a hidden IDOK button (`Default`+`Cancel`), so Enter and Escape both get answer 1, consistent with MessageBoxProc `0x005D36A0`.

## 8. Agreement <a id="8-约定"></a>

- Input and time are fed by the host, and testing and playback are controllable.
- Behavior changes are subject to the native code, and the address is indicated next to the code. Player-visible behavior (pixels, interactions, key effects on each screen) remains unchanged during the migration.

## 9. Not yet realized/future <a id="9-尚未实现-未来"></a>

The following items from earlier drafts were not implemented and will be added as needed for specific screens:

- Theme, renderer, resource and text measurement, node types such as `Image`, `Bar`, `ChatLog`, `ScrollArea`, `CameoGrid`, `Custom`, animation and game clock, hover flashing;
- Layout engine (anchor, `Row`/`Column`, automatic size), `veraui.ini` layout file and player layout editing;
- `DialogSpec`, local name, `initial_focus`, `ModalResult`, `message_box`, `EscapePolicy`, `Dismissed`;
- Keyboard focus for buttons and lists, `Space`, direction keys for sliders/lists/combo boxes (see `key_popup` for combo boxes);
- ABI translation of the in-game interface (sidebar, minimap, tooltip) and WASM RFC.
