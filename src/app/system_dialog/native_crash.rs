//! The Windows crash helper's own window.
//!
//! A plain Win32 top-level window with the system title bar, a GDI+ client
//! area drawn to match the approved VERA20k crash-dialog mock-up, and its own
//! hit-tested buttons. It runs in the `--crash-helper` child after the parent
//! has written the minidump, so nothing here touches the crashing game.

use super::{
    NativeDialogContent, NativeDialogText, native_crash_text, native_export_folder,
    native_export_summary, native_hang_text, split_path_lines,
};
use crate::util::crash::{CrashDialogInfo, HangDialogInfo};
use crate::util::diagnostics::{ExportReport, export_runtime_diagnostics_for_dialog};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

static DIALOG_CLASS_SEQ: AtomicUsize = AtomicUsize::new(0);

type Handle = *mut c_void;
type GpGraphics = *mut c_void;
type GpBrush = *mut c_void;
type GpPen = *mut c_void;
type GpPath = *mut c_void;
type GpFont = *mut c_void;
type GpFontFamily = *mut c_void;
type GpStringFormat = *mut c_void;
type GpBitmap = *mut c_void;

// Logical client size (96 DPI); the title bar adds the native caption.
const CLIENT_W: i32 = 660;
const CLIENT_H: i32 = 396;
const PANEL_X: f32 = 28.0;
const PANEL_W: f32 = 604.0;
const PANEL_TOP: f32 = 86.0;
const LABEL_X: f32 = 46.0;
const VALUE_X: f32 = 128.0;
const BUTTON_H: f32 = 32.0;
const CONTENT_RIGHT: f32 = 632.0;
const DETAILS_RIGHT: f32 = 614.0;
const FATAL_PAD_X: f32 = 16.0;
const FATAL_PAD_Y: f32 = 14.0;
const FATAL_GAP: f32 = 12.0;
const FATAL_FOLDER_ROW_H: f32 = 46.0;
const FATAL_BODY_MIN_H: f32 = 18.0;
const FATAL_SCROLLBAR_W: f32 = 5.0;
const FATAL_SCROLLBAR_GAP: f32 = 9.0;
const FATAL_BODY_GUTTER: f32 = FATAL_SCROLLBAR_W + FATAL_SCROLLBAR_GAP;
const FATAL_SCROLLBAR_MIN_H: f32 = 20.0;
const FATAL_SCROLL_STEP: f32 = 48.0;
const HEADER_TEXT_X: f32 = 78.0;
const SUBTITLE_H: f32 = 36.0;
const COPY_TIMER: usize = 1;
const PROJECT_HOMEPAGE_URL: &str = "https://github.com/YuriPlanet/vera20k";

const WS_POPUP: u32 = 0x8000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_APPWINDOW: u32 = 0x0004_0000;
const SW_SHOWNORMAL: i32 = 1;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_SHOWWINDOW: u32 = 0x0040;
const HWND_TOPMOST: Handle = -1isize as Handle;
const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: Handle = -4isize as Handle;

const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETCURSOR: u32 = 0x0020;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_TIMER: u32 = 0x0113;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCDESTROY: u32 = 0x0082;
const WM_DPICHANGED: u32 = 0x02E0;
const WM_SETICON: u32 = 0x0080;
const WM_APP_EXPORT_DONE: u32 = 0x8001;

const VK_SHIFT: i32 = 0x10;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_SPACE: u32 = 0x20;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_END: u32 = 0x23;
const VK_HOME: u32 = 0x24;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;

const TME_LEAVE: u32 = 0x0000_0002;
const SRCCOPY: u32 = 0x00CC_0020;
const CF_UNICODETEXT: u32 = 13;
const GMEM_MOVEABLE: u32 = 0x0002;
const IMAGE_ICON: u32 = 1;
const LR_DEFAULTCOLOR: u32 = 0;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;
const IDI_APPLICATION: *const u16 = 32512 as *const u16;
const IDC_ARROW: *const u16 = 32512 as *const u16;
const IDC_HAND: *const u16 = 32649 as *const u16;
const HTCLIENT: u32 = 1;
const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_CAPTION_COLOR: u32 = 35;
const DWMWA_TEXT_COLOR: u32 = 36;
const DWMWCP_ROUND: i32 = 2;

const COLOR_WINDOW: u32 = 0xFFF7_F7F8;
const COLOR_PANEL_BORDER: u32 = 0xFFDE_DEE2;
const COLOR_ROW_SEP: u32 = 0xFFEC_ECEF;
const COLOR_FOOTER_SEP: u32 = 0xFFE4_E4E7;
const COLOR_TITLE_TEXT: u32 = 0xFF1A_1A1A;
const COLOR_BODY_TEXT: u32 = 0xFF4C_4C4C;
const COLOR_LABEL_TEXT: u32 = 0xFF6B_6B6B;
const COLOR_VALUE_TEXT: u32 = 0xFF1E_1E1E;
const COLOR_PATH_TEXT: u32 = 0xFF33_3333;
const COLOR_PRIVACY_TEXT: u32 = 0xFF65_6565;
const COLOR_BUTTON_TEXT: u32 = 0xFF22_2222;
const COLOR_BUTTON_BG: u32 = 0xFFFC_FCFC;
const COLOR_BUTTON_BORDER: u32 = 0xFFC8_C8CD;
const COLOR_BUTTON_HOVER: u32 = 0xFFF2_F2F4;
const COLOR_BUTTON_PRESSED: u32 = 0xFFE9_E9EC;
const COLOR_COPY_BG: u32 = 0xFFFB_FBFB;
const COLOR_COPY_BORDER: u32 = 0xFFC9_C9CE;
const COLOR_ACCENT: u32 = 0xFF00_67C0;
const COLOR_ACCENT_HOVER: u32 = 0xFF11_70C8;
const COLOR_ACCENT_PRESSED: u32 = 0xFF00_5A9E;
const COLOR_LINK_HOVER: u32 = 0xFF00_5A9E;
const COLOR_LINK_PRESSED: u32 = 0xFF00_44_78;
const COLOR_WHITE: u32 = 0xFFFF_FFFF;

const STRING_FORMAT_NO_WRAP: i32 = 0x1000;
const STRING_ALIGN_NEAR: i32 = 0;
const STRING_ALIGN_CENTER: i32 = 1;
const STRING_TRIM_NONE: i32 = 0;
const STRING_TRIM_ELLIPSIS_CHARACTER: i32 = 3;
const STRING_TRIM_ELLIPSIS_PATH: i32 = 5;

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct MonitorInfo {
    cb_size: u32,
    rc_monitor: Rect,
    rc_work: Rect,
    dw_flags: u32,
}

#[repr(C)]
struct Msg {
    hwnd: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
    l_private: u32,
}

#[repr(C)]
struct PaintStruct {
    hdc: Handle,
    f_erase: i32,
    rc_paint: Rect,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
}

#[repr(C)]
struct TrackMouseEventData {
    cb_size: u32,
    flags: u32,
    hwnd_track: Handle,
    hover_time: u32,
}

type WndProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    wnd_proc: Option<WndProc>,
    cls_extra: i32,
    wnd_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu_name: *const u16,
    class_name: *const u16,
    icon_small: Handle,
}

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

unsafe extern "system" {
    fn RegisterClassExW(class: *const WndClassExW) -> u16;
    fn UnregisterClassW(class_name: *const u16, instance: Handle) -> i32;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        param: *mut c_void,
    ) -> Handle;
    fn DestroyWindow(hwnd: Handle) -> i32;
    fn DefWindowProcW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn GetMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn UpdateWindow(hwnd: Handle) -> i32;
    fn SetForegroundWindow(hwnd: Handle) -> i32;
    fn SetFocus(hwnd: Handle) -> Handle;
    fn InvalidateRect(hwnd: Handle, rect: *const Rect, erase: i32) -> i32;
    fn PostMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn SetProcessDpiAwarenessContext(context: Handle) -> i32;
    fn SetProcessDPIAware() -> i32;
    fn GetClientRect(hwnd: Handle, rect: *mut Rect) -> i32;
    fn GetWindowRect(hwnd: Handle, rect: *mut Rect) -> i32;
    fn BeginPaint(hwnd: Handle, paint: *mut PaintStruct) -> Handle;
    fn EndPaint(hwnd: Handle, paint: *const PaintStruct) -> i32;
    fn GetDC(hwnd: Handle) -> Handle;
    fn ReleaseDC(hwnd: Handle, hdc: Handle) -> i32;
    fn SetPropW(hwnd: Handle, name: *const u16, data: Handle) -> i32;
    fn GetPropW(hwnd: Handle, name: *const u16) -> Handle;
    fn RemovePropW(hwnd: Handle, name: *const u16) -> Handle;
    fn SetCapture(hwnd: Handle) -> Handle;
    fn GetCapture() -> Handle;
    fn ReleaseCapture() -> i32;
    fn TrackMouseEvent(event: *mut TrackMouseEventData) -> i32;
    fn SetTimer(hwnd: Handle, id: usize, elapse: u32, func: *const c_void) -> usize;
    fn KillTimer(hwnd: Handle, id: usize) -> i32;
    fn GetKeyState(virtual_key: i32) -> i16;
    fn GetDpiForWindow(hwnd: Handle) -> u32;
    fn AdjustWindowRectExForDpi(
        rect: *mut Rect,
        style: u32,
        menu: i32,
        ex_style: u32,
        dpi: u32,
    ) -> i32;
    fn SetWindowPos(
        hwnd: Handle,
        insert_after: Handle,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn ScreenToClient(hwnd: Handle, point: *mut Point) -> i32;
    fn SetCursor(cursor: Handle) -> Handle;
    fn MonitorFromPoint(point: Point, flags: u32) -> Handle;
    fn GetMonitorInfoW(monitor: Handle, info: *mut MonitorInfo) -> i32;
    fn SendMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    fn LoadImageW(
        instance: Handle,
        name: *const u16,
        image_type: u32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> Handle;
    fn LoadIconW(instance: Handle, name: *const u16) -> Handle;
    fn DestroyIcon(icon: Handle) -> i32;
    fn ClipCursor(rect: *const Rect) -> i32;
    fn OpenClipboard(hwnd: Handle) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, memory: Handle) -> Handle;
    fn CloseClipboard() -> i32;
    fn CreateCompatibleDC(hdc: Handle) -> Handle;
    fn CreateCompatibleBitmap(hdc: Handle, width: i32, height: i32) -> Handle;
    fn SelectObject(hdc: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn DeleteDC(hdc: Handle) -> i32;
    fn BitBlt(
        dest: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: Handle,
        source_x: i32,
        source_y: i32,
        rop: u32,
    ) -> i32;
    fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
    fn GlobalLock(memory: Handle) -> *mut c_void;
    fn GlobalUnlock(memory: Handle) -> i32;
    fn GlobalFree(memory: Handle) -> Handle;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: Handle,
        attribute: u32,
        value: *const c_void,
        value_size: u32,
    ) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: Handle,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show_command: i32,
    ) -> Handle;
}

#[link(name = "gdiplus")]
unsafe extern "system" {
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut c_void,
    ) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(hdc: Handle, graphics: *mut GpGraphics) -> i32;
    fn GdipDeleteGraphics(graphics: GpGraphics) -> i32;
    fn GdipSetSmoothingMode(graphics: GpGraphics, mode: i32) -> i32;
    fn GdipSetTextRenderingHint(graphics: GpGraphics, hint: i32) -> i32;
    fn GdipSetInterpolationMode(graphics: GpGraphics, mode: i32) -> i32;
    fn GdipScaleWorldTransform(graphics: GpGraphics, sx: f32, sy: f32, order: i32) -> i32;
    fn GdipSetClipRect(
        graphics: GpGraphics,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        combine_mode: i32,
    ) -> i32;
    fn GdipResetClip(graphics: GpGraphics) -> i32;
    fn GdipGraphicsClear(graphics: GpGraphics, color: u32) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut GpBrush) -> i32;
    fn GdipDeleteBrush(brush: GpBrush) -> i32;
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut GpPen) -> i32;
    fn GdipSetPenLineJoin(pen: GpPen, join: i32) -> i32;
    fn GdipDeletePen(pen: GpPen) -> i32;
    fn GdipCreatePath(fill_mode: i32, path: *mut GpPath) -> i32;
    fn GdipAddPathArc(
        path: GpPath,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> i32;
    fn GdipClosePathFigure(path: GpPath) -> i32;
    fn GdipDeletePath(path: GpPath) -> i32;
    fn GdipFillPath(graphics: GpGraphics, brush: GpBrush, path: GpPath) -> i32;
    fn GdipDrawPath(graphics: GpGraphics, pen: GpPen, path: GpPath) -> i32;
    fn GdipDrawLine(graphics: GpGraphics, pen: GpPen, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    fn GdipCreateFontFamilyFromName(
        name: *const u16,
        collection: *mut c_void,
        family: *mut GpFontFamily,
    ) -> i32;
    fn GdipDeleteFontFamily(family: GpFontFamily) -> i32;
    fn GdipCreateFont(
        family: GpFontFamily,
        em_size: f32,
        style: i32,
        unit: i32,
        font: *mut GpFont,
    ) -> i32;
    fn GdipDeleteFont(font: GpFont) -> i32;
    fn GdipCreateStringFormat(attributes: i32, language: u16, format: *mut GpStringFormat) -> i32;
    fn GdipDeleteStringFormat(format: GpStringFormat) -> i32;
    fn GdipSetStringFormatAlign(format: GpStringFormat, align: i32) -> i32;
    fn GdipSetStringFormatLineAlign(format: GpStringFormat, align: i32) -> i32;
    fn GdipSetStringFormatFlags(format: GpStringFormat, flags: i32) -> i32;
    fn GdipSetStringFormatTrimming(format: GpStringFormat, trimming: i32) -> i32;
    fn GdipDrawString(
        graphics: GpGraphics,
        text: *const u16,
        length: i32,
        font: GpFont,
        layout: *const RectF,
        format: GpStringFormat,
        brush: GpBrush,
    ) -> i32;
    fn GdipMeasureString(
        graphics: GpGraphics,
        text: *const u16,
        length: i32,
        font: GpFont,
        layout: *const RectF,
        format: GpStringFormat,
        bounds: *mut RectF,
        codepoints_fitted: *mut i32,
        lines_filled: *mut i32,
    ) -> i32;
    fn GdipCreateBitmapFromHICON(icon: Handle, bitmap: *mut GpBitmap) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
    fn GdipDrawImageRectI(
        graphics: GpGraphics,
        image: *mut c_void,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Close,
    OpenCrashDir,
    OpenExportDir,
    Export,
    OpenProjectHomepage,
}

/// Shell work is deferred until after `wnd_proc` drops its `DialogState`
/// borrow: `ShellExecuteW` can pump messages and re-enter the window procedure.
enum DeferredOpen {
    Folder(String),
    Url(&'static str),
}

impl DeferredOpen {
    fn run(self) {
        match self {
            Self::Folder(path) => open_folder(&path),
            Self::Url(url) => open_target(url),
        }
    }
}

struct ButtonLayout {
    action: Action,
    rect: RectF,
    label: String,
    primary: bool,
    disabled: bool,
}

struct Layout {
    buttons: Vec<ButtonLayout>,
    copy: RectF,
    project_link: RectF,
    /// Left edge of values; grows when a translation needs wider labels.
    value_x: f32,
}

enum View {
    Crashed,
    Exporting,
    Exported(ExportReport),
    ExportFailed(String),
}

struct Fonts {
    ui_family: GpFontFamily,
    mono_family: GpFontFamily,
    title: GpFont,
    body: GpFont,
    label: GpFont,
    value: GpFont,
    path: GpFont,
    small: GpFont,
    button: GpFont,
    copy: GpFont,
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for font in [
                self.title,
                self.body,
                self.label,
                self.value,
                self.path,
                self.small,
                self.button,
                self.copy,
            ] {
                if !font.is_null() {
                    GdipDeleteFont(font);
                }
            }
            if !self.ui_family.is_null() {
                GdipDeleteFontFamily(self.ui_family);
            }
            if !self.mono_family.is_null() {
                GdipDeleteFontFamily(self.mono_family);
            }
        }
    }
}

struct DialogState {
    dpi: u32,
    crash_dir: PathBuf,
    text: NativeDialogText,
    /// Visible logical height of a fatal dialog's wrapped message; zero for
    /// the fixed crash/hang details layout.
    body_height: f32,
    /// Current and maximum vertical scroll offset of a fatal message taller
    /// than the visible body area.
    body_scroll: f32,
    body_scroll_max: f32,
    export_done_heading: String,
    export_done_subtitle: String,
    export_package_label: String,
    export_files_label: String,
    exporting_label: String,
    open_export_dir: String,
    export_failed_heading: String,
    project_link_label: String,
    fonts: Option<Fonts>,
    icon: Handle,
    small_icon: Handle,
    icons_owned: bool,
    icon_bitmap: GpBitmap,
    view: View,
    hover: Option<usize>,
    pressed: Option<usize>,
    copy_hover: bool,
    copy_pressed: bool,
    project_hover: bool,
    project_pressed: bool,
    copied: bool,
    focus: usize,
    keyboard_focus: bool,
    tracking_mouse: bool,
    layout: Option<Layout>,
}

impl Drop for DialogState {
    fn drop(&mut self) {
        unsafe {
            if !self.icon_bitmap.is_null() {
                GdipDisposeImage(self.icon_bitmap);
            }
            if self.icons_owned {
                if !self.icon.is_null() {
                    DestroyIcon(self.icon);
                }
                if !self.small_icon.is_null() && self.small_icon != self.icon {
                    DestroyIcon(self.small_icon);
                }
            }
        }
    }
}

fn fatal_body_height(body_height: f32) -> f32 {
    body_height.max(FATAL_BODY_MIN_H)
}

fn fatal_panel_height(body_height: f32, has_crash_dir: bool) -> f32 {
    let body = fatal_body_height(body_height);
    if has_crash_dir {
        FATAL_PAD_Y + body + FATAL_GAP + FATAL_FOLDER_ROW_H
    } else {
        FATAL_PAD_Y + body + FATAL_PAD_Y
    }
}

fn fatal_client_height(body_height: f32, has_crash_dir: bool) -> f32 {
    let privacy_y = PANEL_TOP + fatal_panel_height(body_height, has_crash_dir) + 14.0;
    let footer_line = privacy_y + 34.0;
    let button_y = footer_line + 20.0;
    button_y + BUTTON_H + 22.0
}

/// Split a fatal message's measured height into the visible body height and
/// the scrollable overflow so the dialog keeps its buttons inside
/// `max_client_h`.
fn fatal_body_metrics(content_height: f32, has_crash_dir: bool, max_client_h: f32) -> (f32, f32) {
    let max_body = if max_client_h.is_finite() {
        (max_client_h - (fatal_client_height(0.0, has_crash_dir) - FATAL_BODY_MIN_H))
            .max(FATAL_BODY_MIN_H)
    } else {
        f32::INFINITY
    };
    let visible = fatal_body_height(content_height).min(max_body);
    (visible, (content_height - visible).max(0.0))
}

fn scroll_body_offset(current: f32, delta: f32, max: f32) -> f32 {
    if max <= 0.0 {
        return 0.0;
    }
    if !delta.is_finite() {
        return current.clamp(0.0, max);
    }
    (current + delta).clamp(0.0, max)
}

/// Largest logical client height whose window, including caption and frame,
/// stays inside a monitor work area `work_h` device pixels tall at `dpi`.
fn max_client_logical_for_work(dpi: u32, work_h: i32) -> f32 {
    let scale = dpi.max(96) as f32 / 96.0;
    let frame_h = outer_size_for_client(dpi, 0.0).1;
    let mut logical = ((work_h - frame_h).max(1) as f32 / scale).floor().max(1.0);
    while logical > 1.0 && outer_size_for_client(dpi, logical).1 > work_h {
        logical -= 1.0;
    }
    logical
}

impl DialogState {
    fn fonts(&self) -> Option<&Fonts> {
        self.fonts.as_ref()
    }

    fn has_crash_dir(&self) -> bool {
        !self.crash_dir.as_os_str().is_empty()
    }

    fn is_fatal(&self) -> bool {
        matches!(self.text.content, NativeDialogContent::Fatal { .. })
    }

    fn fatal_panel_height(&self) -> f32 {
        fatal_panel_height(self.body_height, self.has_crash_dir())
    }

    fn view_client_height(&self) -> f32 {
        if self.is_fatal() && !matches!(self.view, View::Exported(_)) {
            fatal_client_height(self.body_height, self.has_crash_dir())
        } else {
            CLIENT_H as f32
        }
    }

    fn footer_line_y(&self) -> f32 {
        self.view_client_height() - 74.0
    }

    fn button_y(&self) -> f32 {
        self.view_client_height() - 54.0
    }

    fn body_scrollable(&self) -> bool {
        self.body_scroll_max > 0.0 && !matches!(self.view, View::Exported(_))
    }

    fn scroll_body(&mut self, delta: f32) -> bool {
        if !self.body_scrollable() {
            return false;
        }
        let next = scroll_body_offset(self.body_scroll, delta, self.body_scroll_max);
        if next == self.body_scroll {
            false
        } else {
            self.body_scroll = next;
            true
        }
    }

    fn view_copy_path(&self) -> String {
        match &self.view {
            View::Exported(report) => report.exported_to.display().to_string(),
            View::Crashed | View::Exporting | View::ExportFailed(_) => {
                self.crash_dir.display().to_string()
            }
        }
    }

    fn compute_layout(&self, canvas: &Canvas) -> Layout {
        let Some(fonts) = self.fonts() else {
            return Layout {
                buttons: Vec::new(),
                copy: RectF::new(0.0, 0.0, 0.0, 0.0),
                project_link: RectF::new(0.0, 0.0, 0.0, 0.0),
                value_x: VALUE_X,
            };
        };
        let labels: Vec<&str> = match (&self.view, &self.text.content) {
            (View::Exported(_), _) => vec![&self.export_package_label, &self.export_files_label],
            (
                View::Crashed | View::Exporting | View::ExportFailed(_),
                NativeDialogContent::Crash {
                    error_type_label,
                    address_label,
                    thread_label,
                    dump_label,
                    ..
                },
            ) => vec![
                error_type_label,
                address_label,
                thread_label,
                dump_label,
                &self.text.dir_label,
            ],
            (
                View::Crashed | View::Exporting | View::ExportFailed(_),
                NativeDialogContent::Fatal { .. },
            ) => {
                if self.has_crash_dir() {
                    vec![&self.text.dir_label]
                } else {
                    Vec::new()
                }
            }
        };
        let widest_label = labels
            .into_iter()
            .map(|label| unsafe { canvas.measure(fonts.label, label) })
            .fold(0.0f32, f32::max);
        let value_x = (LABEL_X + widest_label + 14.0).clamp(VALUE_X, 186.0);
        let items: Vec<(Action, String, f32, bool)> = match &self.view {
            View::Crashed | View::Exporting | View::ExportFailed(_) => {
                let mut items = vec![(Action::Close, self.text.close.clone(), 78.0, false)];
                if !self.is_fatal() || self.has_crash_dir() {
                    items.push((
                        Action::OpenCrashDir,
                        self.text.open_crash_dir.clone(),
                        122.0,
                        false,
                    ));
                }
                items.push((
                    Action::Export,
                    if matches!(self.view, View::Exporting) {
                        self.exporting_label.clone()
                    } else {
                        self.text.export_action.clone()
                    },
                    116.0,
                    true,
                ));
                items
            }
            View::Exported(_) => vec![
                (Action::Close, self.text.close.clone(), 78.0, false),
                (
                    Action::OpenExportDir,
                    self.open_export_dir.clone(),
                    122.0,
                    true,
                ),
            ],
        };
        let button_y = self.button_y();
        let mut buttons = Vec::with_capacity(items.len());
        let mut right = CONTENT_RIGHT;
        for (action, label, min_width, primary) in items.into_iter().rev() {
            let measured = unsafe { canvas.measure(fonts.button, &label) };
            let width = (measured + 24.0).max(min_width).ceil();
            right -= width;
            buttons.push(ButtonLayout {
                action,
                rect: RectF::new(right, button_y, width, BUTTON_H),
                label,
                primary,
                disabled: matches!(self.view, View::Exporting),
            });
            right -= 10.0;
        }
        buttons.reverse();

        let copy_measured = unsafe {
            canvas
                .measure(fonts.copy, &self.text.copy)
                .max(canvas.measure(fonts.copy, &self.text.copied))
        };
        let copy_width = (copy_measured + 24.0).max(78.0).ceil();
        let (copy_y, copy_visible) = match &self.view {
            View::Exported(_) => (PANEL_TOP + (48.0 - 26.0) / 2.0, true),
            View::Crashed | View::Exporting | View::ExportFailed(_) => match &self.text.content {
                NativeDialogContent::Crash { .. } => (228.0 + (46.0 - 26.0) / 2.0, true),
                NativeDialogContent::Fatal { .. } => {
                    let sep_y =
                        PANEL_TOP + FATAL_PAD_Y + fatal_body_height(self.body_height) + FATAL_GAP;
                    (
                        sep_y + (FATAL_FOLDER_ROW_H - 26.0) / 2.0,
                        self.has_crash_dir(),
                    )
                }
            },
        };
        let copy = if copy_visible {
            RectF::new(DETAILS_RIGHT - copy_width, copy_y, copy_width, 26.0)
        } else {
            RectF::new(0.0, 0.0, 0.0, 0.0)
        };
        let buttons_left = buttons
            .first()
            .map_or(CONTENT_RIGHT, |button| button.rect.x);
        let project_width = unsafe { canvas.measure(fonts.copy, &self.project_link_label) };
        let project_width = (project_width + 8.0)
            .max(24.0)
            .min((buttons_left - PANEL_X).max(24.0))
            .ceil();
        Layout {
            buttons,
            copy,
            project_link: RectF::new(PANEL_X - 4.0, button_y, project_width, BUTTON_H),
            value_x,
        }
    }

    unsafe fn ensure_layout_hwnd(&mut self, hwnd: Handle) {
        if self.layout.is_some() {
            return;
        }
        let layout = {
            let hdc = unsafe { GetDC(hwnd) };
            if hdc.is_null() {
                None
            } else {
                let computed = unsafe { Canvas::new(hdc, self.dpi) }
                    .map(|canvas| self.compute_layout(&canvas));
                unsafe {
                    ReleaseDC(hwnd, hdc);
                }
                computed
            }
        };
        if layout.is_some() {
            self.layout = layout;
        }
    }

    fn activate(&mut self, hwnd: Handle, index: usize) -> Option<DeferredOpen> {
        let action = self
            .layout
            .as_ref()
            .and_then(|layout| focus_action(layout, index))?;
        match action {
            // Post instead of destroying synchronously: `wnd_proc` still holds
            // a `&mut DialogState` and accesses it after `activate` returns.
            Action::Close => {
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                None
            }
            Action::OpenCrashDir => {
                Some(DeferredOpen::Folder(self.crash_dir.display().to_string()))
            }
            Action::OpenExportDir => match &self.view {
                View::Exported(report) => Some(DeferredOpen::Folder(
                    native_export_folder(report).display().to_string(),
                )),
                View::Crashed | View::Exporting | View::ExportFailed(_) => None,
            },
            Action::Export => {
                self.start_export(hwnd);
                None
            }
            Action::OpenProjectHomepage => Some(DeferredOpen::Url(PROJECT_HOMEPAGE_URL)),
        }
    }

    fn start_export(&mut self, hwnd: Handle) {
        if matches!(self.view, View::Exporting) {
            return;
        }
        unsafe {
            KillTimer(hwnd, COPY_TIMER);
        }
        self.copied = false;
        self.hover = None;
        self.pressed = None;
        self.copy_hover = false;
        self.copy_pressed = false;
        self.project_hover = false;
        self.project_pressed = false;
        self.keyboard_focus = false;
        self.view = View::Exporting;
        self.layout = None;
        unsafe {
            InvalidateRect(hwnd, ptr::null(), 0);
        }
        // The ZIP can be tens of megabytes and Deflate can take a moment; keep
        // the dialog responsive by exporting on a worker and posting the result
        // back. While exporting, the window refuses to close so the worker
        // cannot outlive the dialog and leave a staging directory behind.
        let window = hwnd as isize;
        std::thread::spawn(move || {
            let outcome = export_runtime_diagnostics_for_dialog();
            let pointer = Box::into_raw(Box::new(outcome));
            let posted =
                unsafe { PostMessageW(window as Handle, WM_APP_EXPORT_DONE, 0, pointer as isize) };
            if posted == 0 {
                // The window is gone and will never consume the result.
                unsafe {
                    drop(Box::from_raw(pointer));
                }
            }
        });
    }

    fn finish_export(&mut self, hwnd: Handle, outcome: Result<ExportReport, String>) {
        match outcome {
            Ok(report) => {
                self.view = View::Exported(report);
                self.focus = 1;
            }
            Err(error) => {
                let text =
                    crate::i18n::tr_fill("VERA:CrashDialogExportFailedText", &[("error", &error)]);
                self.view = View::ExportFailed(text);
                self.focus = if self.is_fatal() && !self.has_crash_dir() {
                    1
                } else {
                    2
                };
            }
        }
        self.layout = None;
        unsafe {
            InvalidateRect(hwnd, ptr::null(), 0);
        }
    }
}

struct Canvas {
    graphics: GpGraphics,
}

impl Canvas {
    unsafe fn new(hdc: Handle, dpi: u32) -> Option<Self> {
        let mut graphics = ptr::null_mut();
        if unsafe { GdipCreateFromHDC(hdc, &mut graphics) } != 0 || graphics.is_null() {
            return None;
        }
        unsafe {
            GdipSetSmoothingMode(graphics, 4);
            GdipSetTextRenderingHint(graphics, 3);
            GdipSetInterpolationMode(graphics, 7);
            let scale = dpi.max(96) as f32 / 96.0;
            if (scale - 1.0).abs() > 0.001 {
                GdipScaleWorldTransform(graphics, scale, scale, 1);
            }
        }
        Some(Self { graphics })
    }

    unsafe fn clear(&self, color: u32) {
        unsafe {
            GdipGraphicsClear(self.graphics, color);
        }
    }

    unsafe fn set_clip_rect(&self, rect: RectF) {
        unsafe {
            GdipSetClipRect(
                self.graphics,
                rect.x,
                rect.y,
                rect.w.max(0.0),
                rect.h.max(0.0),
                0,
            );
        }
    }

    unsafe fn reset_clip(&self) {
        unsafe {
            GdipResetClip(self.graphics);
        }
    }

    unsafe fn fill_round_rect(&self, rect: RectF, radius: f32, color: u32) {
        let path = unsafe { round_path(rect, radius) };
        let Some(path) = path else {
            return;
        };
        let mut brush = ptr::null_mut();
        unsafe {
            if GdipCreateSolidFill(color, &mut brush) == 0 && !brush.is_null() {
                GdipFillPath(self.graphics, brush, path);
                GdipDeleteBrush(brush);
            }
            GdipDeletePath(path);
        }
    }

    unsafe fn stroke_round_rect(&self, rect: RectF, radius: f32, color: u32, width: f32) {
        let Some(path) = (unsafe { round_path(rect, radius) }) else {
            return;
        };
        let mut pen = ptr::null_mut();
        unsafe {
            if GdipCreatePen1(color, width, 2, &mut pen) == 0 && !pen.is_null() {
                GdipSetPenLineJoin(pen, 2);
                GdipDrawPath(self.graphics, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    unsafe fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        let mut pen = ptr::null_mut();
        unsafe {
            if GdipCreatePen1(color, width, 2, &mut pen) == 0 && !pen.is_null() {
                GdipDrawLine(self.graphics, pen, x1, y1, x2, y2);
                GdipDeletePen(pen);
            }
        }
    }

    unsafe fn text_rect(
        &self,
        font: GpFont,
        color: u32,
        text: &str,
        rect: RectF,
        align: i32,
        line_align: i32,
        flags: i32,
        trimming: i32,
    ) {
        if text.is_empty() || font.is_null() {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut format = ptr::null_mut();
        let mut brush = ptr::null_mut();
        unsafe {
            if GdipCreateStringFormat(0, 0, &mut format) != 0 || format.is_null() {
                return;
            }
            if align != STRING_ALIGN_NEAR {
                GdipSetStringFormatAlign(format, align);
            }
            if line_align != STRING_ALIGN_NEAR {
                GdipSetStringFormatLineAlign(format, line_align);
            }
            if flags != 0 {
                GdipSetStringFormatFlags(format, flags);
            }
            if trimming != STRING_TRIM_NONE {
                GdipSetStringFormatTrimming(format, trimming);
            }
            if GdipCreateSolidFill(color, &mut brush) == 0 && !brush.is_null() {
                GdipDrawString(
                    self.graphics,
                    wide.as_ptr(),
                    wide.len() as i32,
                    font,
                    &rect,
                    format,
                    brush,
                );
                GdipDeleteBrush(brush);
            }
            GdipDeleteStringFormat(format);
        }
    }

    unsafe fn measure(&self, font: GpFont, text: &str) -> f32 {
        if text.is_empty() || font.is_null() {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut format = ptr::null_mut();
        let mut bounds = RectF::new(0.0, 0.0, 0.0, 0.0);
        let layout = RectF::new(0.0, 0.0, 10_000.0, 1000.0);
        unsafe {
            if GdipCreateStringFormat(0, 0, &mut format) != 0 || format.is_null() {
                return 0.0;
            }
            GdipSetStringFormatFlags(format, STRING_FORMAT_NO_WRAP);
            let status = GdipMeasureString(
                self.graphics,
                wide.as_ptr(),
                wide.len() as i32,
                font,
                &layout,
                format,
                &mut bounds,
                ptr::null_mut(),
                ptr::null_mut(),
            );
            GdipDeleteStringFormat(format);
            if status == 0 { bounds.w } else { 0.0 }
        }
    }

    /// Height of `text` wrapped to `width`, used to size the fatal dialog's
    /// message panel before the window is placed.
    unsafe fn measure_wrapped(&self, font: GpFont, text: &str, width: f32) -> f32 {
        if text.is_empty() || font.is_null() {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut format = ptr::null_mut();
        let mut bounds = RectF::new(0.0, 0.0, 0.0, 0.0);
        let layout = RectF::new(0.0, 0.0, width.max(1.0), 100_000.0);
        unsafe {
            if GdipCreateStringFormat(0, 0, &mut format) != 0 || format.is_null() {
                return 0.0;
            }
            let status = GdipMeasureString(
                self.graphics,
                wide.as_ptr(),
                wide.len() as i32,
                font,
                &layout,
                format,
                &mut bounds,
                ptr::null_mut(),
                ptr::null_mut(),
            );
            GdipDeleteStringFormat(format);
            if status == 0 { bounds.h } else { 0.0 }
        }
    }

    unsafe fn draw_icon(&self, bitmap: GpBitmap, x: i32, y: i32, size: i32) {
        if bitmap.is_null() {
            return;
        }
        unsafe {
            GdipDrawImageRectI(self.graphics, bitmap as *mut c_void, x, y, size, size);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        if !self.graphics.is_null() {
            unsafe {
                GdipDeleteGraphics(self.graphics);
            }
        }
    }
}

unsafe fn round_path(rect: RectF, radius: f32) -> Option<GpPath> {
    let mut path = ptr::null_mut();
    unsafe {
        if GdipCreatePath(0, &mut path) != 0 || path.is_null() {
            return None;
        }
        let diameter = radius * 2.0;
        GdipAddPathArc(path, rect.x, rect.y, diameter, diameter, 180.0, 90.0);
        GdipAddPathArc(
            path,
            rect.x + rect.w - diameter,
            rect.y,
            diameter,
            diameter,
            270.0,
            90.0,
        );
        GdipAddPathArc(
            path,
            rect.x + rect.w - diameter,
            rect.y + rect.h - diameter,
            diameter,
            diameter,
            0.0,
            90.0,
        );
        GdipAddPathArc(
            path,
            rect.x,
            rect.y + rect.h - diameter,
            diameter,
            diameter,
            90.0,
            90.0,
        );
        GdipClosePathFigure(path);
    }
    Some(path)
}

unsafe fn create_family(name: &str) -> Option<GpFontFamily> {
    let name = wide(name);
    let mut family = ptr::null_mut();
    let status =
        unsafe { GdipCreateFontFamilyFromName(name.as_ptr(), ptr::null_mut(), &mut family) };
    if status == 0 && !family.is_null() {
        Some(family)
    } else {
        None
    }
}

unsafe fn create_font(family: GpFontFamily, pixels: f32, bold: bool) -> Option<GpFont> {
    let mut font = ptr::null_mut();
    let style = i32::from(bold);
    let status = unsafe { GdipCreateFont(family, pixels, style, 2, &mut font) };
    if status == 0 && !font.is_null() {
        Some(font)
    } else {
        None
    }
}

unsafe fn create_fonts() -> Option<Fonts> {
    let ui_family = unsafe { create_family("Segoe UI") }?;
    // Build `Fonts` incrementally so a failure drops every GDI+ object already
    // created through `Fonts::drop` instead of leaking it.
    let mut fonts = Fonts {
        ui_family,
        mono_family: ptr::null_mut(),
        title: ptr::null_mut(),
        body: ptr::null_mut(),
        label: ptr::null_mut(),
        value: ptr::null_mut(),
        path: ptr::null_mut(),
        small: ptr::null_mut(),
        button: ptr::null_mut(),
        copy: ptr::null_mut(),
    };
    fonts.mono_family =
        unsafe { create_family("Consolas") }.or_else(|| unsafe { create_family("Segoe UI") })?;
    let ui_family = fonts.ui_family;
    let mono_family = fonts.mono_family;
    fonts.title = unsafe { create_font(ui_family, 18.0, true) }?;
    fonts.body = unsafe { create_font(ui_family, 13.0, false) }?;
    fonts.label = unsafe { create_font(ui_family, 12.0, false) }?;
    fonts.value = unsafe { create_font(mono_family, 13.0, false) }?;
    fonts.path = unsafe { create_font(mono_family, 12.0, false) }?;
    fonts.small = unsafe { create_font(ui_family, 11.5, false) }?;
    fonts.button = unsafe { create_font(ui_family, 13.0, false) }?;
    fonts.copy = unsafe { create_font(ui_family, 12.0, false) }?;
    Some(fonts)
}

fn load_icons(instance: Handle, dpi: u32) -> (Handle, Handle, bool) {
    let body_px = ((36 * dpi as i32 + 48) / 96).max(16);
    let small_px = ((16 * dpi as i32 + 48) / 96).max(12);
    let resource = 1usize as *const u16;
    let icon = unsafe {
        LoadImageW(
            instance,
            resource,
            IMAGE_ICON,
            body_px,
            body_px,
            LR_DEFAULTCOLOR,
        )
    };
    let small_icon = unsafe {
        LoadImageW(
            instance,
            resource,
            IMAGE_ICON,
            small_px,
            small_px,
            LR_DEFAULTCOLOR,
        )
    };
    if !icon.is_null() && !small_icon.is_null() {
        return (icon, small_icon, true);
    }
    unsafe {
        if !icon.is_null() {
            DestroyIcon(icon);
        }
        if !small_icon.is_null() {
            DestroyIcon(small_icon);
        }
        let fallback = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        (fallback, fallback, false)
    }
}

fn apply_dwm(hwnd: Handle) {
    let light: u32 = 0;
    let corner: i32 = DWMWCP_ROUND;
    // #F1F1F3 and #1F1F1F in COLORREF byte order (0x00BBGGRR).
    let caption: u32 = 0x00F3_F1F1;
    let caption_text: u32 = 0x001F_1F1F;
    unsafe {
        let attribute = |id: u32, value: *const c_void| {
            DwmSetWindowAttribute(hwnd, id, value, 4);
        };
        attribute(
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &light as *const u32 as *const c_void,
        );
        attribute(
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const i32 as *const c_void,
        );
        attribute(DWMWA_CAPTION_COLOR, &caption as *const u32 as *const c_void);
        attribute(
            DWMWA_TEXT_COLOR,
            &caption_text as *const u32 as *const c_void,
        );
    }
}

fn open_target(target: &str) {
    let operation = wide("open");
    let target = wide(target);
    unsafe {
        let _ = ShellExecuteW(
            ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn open_folder(path: &str) {
    open_target(path);
}

fn copy_to_clipboard(hwnd: Handle, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        let _ = EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if memory.is_null() {
            CloseClipboard();
            return false;
        }
        let destination = GlobalLock(memory) as *mut u16;
        if destination.is_null() {
            GlobalFree(memory);
            CloseClipboard();
            return false;
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), destination, wide.len());
        GlobalUnlock(memory);
        let ok = !SetClipboardData(CF_UNICODETEXT, memory).is_null();
        if !ok {
            GlobalFree(memory);
        }
        CloseClipboard();
        ok
    }
}

fn mouse_logical(lparam: isize, dpi: u32) -> (f32, f32) {
    let x = (lparam & 0xFFFF) as i16 as f32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
    let scale = dpi.max(96) as f32 / 96.0;
    (x / scale, y / scale)
}

fn hit_button(layout: &Layout, x: f32, y: f32) -> Option<usize> {
    layout
        .buttons
        .iter()
        .position(|button| !button.disabled && button.rect.contains(x, y))
}

fn enabled_button_action(layout: &Layout, index: usize) -> Option<Action> {
    layout
        .buttons
        .get(index)
        .filter(|button| !button.disabled)
        .map(|button| button.action)
}

fn hit_project_link(layout: &Layout, x: f32, y: f32) -> bool {
    layout.project_link.w > 0.0 && layout.project_link.contains(x, y)
}

fn focus_count(layout: &Layout) -> usize {
    layout.buttons.len() + usize::from(layout.project_link.w > 0.0)
}

fn focus_action(layout: &Layout, index: usize) -> Option<Action> {
    if let Some(action) = enabled_button_action(layout, index) {
        return Some(action);
    }
    (index == layout.buttons.len() && layout.project_link.w > 0.0)
        .then_some(Action::OpenProjectHomepage)
}

fn next_enabled_focus(layout: &Layout, focus: usize, forward: bool) -> usize {
    let count = focus_count(layout);
    if count == 0 {
        return 0;
    }
    let mut index = focus.min(count - 1);
    for _ in 0..count {
        index = if forward {
            (index + 1) % count
        } else {
            (index + count - 1) % count
        };
        if focus_action(layout, index).is_some() {
            return index;
        }
    }
    focus.min(count - 1)
}

fn draw_button(
    canvas: &Canvas,
    fonts: &Fonts,
    button: &ButtonLayout,
    hovered: bool,
    pressed: bool,
    focused: bool,
) {
    let (fill, border, text_color) = if button.disabled {
        let fill = if button.primary {
            0xFFE4_EBF3
        } else {
            COLOR_BUTTON_BG
        };
        (fill, COLOR_BUTTON_BORDER, COLOR_LABEL_TEXT)
    } else if button.primary {
        let fill = if pressed {
            COLOR_ACCENT_PRESSED
        } else if hovered {
            COLOR_ACCENT_HOVER
        } else {
            COLOR_ACCENT
        };
        (fill, fill, COLOR_WHITE)
    } else {
        let fill = if pressed {
            COLOR_BUTTON_PRESSED
        } else if hovered {
            COLOR_BUTTON_HOVER
        } else {
            COLOR_BUTTON_BG
        };
        let border = if pressed || hovered {
            0xFFB8_B8BF
        } else {
            COLOR_BUTTON_BORDER
        };
        (fill, border, COLOR_BUTTON_TEXT)
    };
    unsafe {
        canvas.fill_round_rect(button.rect, 4.0, fill);
        if !button.primary {
            canvas.stroke_round_rect(
                RectF::new(
                    button.rect.x + 0.5,
                    button.rect.y + 0.5,
                    button.rect.w - 1.0,
                    button.rect.h - 1.0,
                ),
                4.0,
                border,
                1.0,
            );
        }
        canvas.text_rect(
            fonts.button,
            text_color,
            &button.label,
            button.rect,
            STRING_ALIGN_CENTER,
            STRING_ALIGN_CENTER,
            STRING_FORMAT_NO_WRAP,
            STRING_TRIM_ELLIPSIS_CHARACTER,
        );
        if focused {
            canvas.stroke_round_rect(
                RectF::new(
                    button.rect.x - 3.0,
                    button.rect.y - 3.0,
                    button.rect.w + 6.0,
                    button.rect.h + 6.0,
                ),
                6.0,
                COLOR_ACCENT,
                1.5,
            );
        }
    }
}

fn draw_copy_button(canvas: &Canvas, fonts: &Fonts, state: &DialogState, rect: RectF) {
    let fill = if state.copy_pressed {
        COLOR_BUTTON_PRESSED
    } else if state.copy_hover {
        COLOR_BUTTON_HOVER
    } else {
        COLOR_COPY_BG
    };
    let border = if state.copy_hover || state.copy_pressed {
        0xFFB8_B8BF
    } else {
        COLOR_COPY_BORDER
    };
    let label = if state.copied {
        &state.text.copied
    } else {
        &state.text.copy
    };
    let color = if state.copied {
        COLOR_ACCENT
    } else {
        COLOR_PATH_TEXT
    };
    unsafe {
        canvas.fill_round_rect(rect, 4.0, fill);
        canvas.stroke_round_rect(
            RectF::new(rect.x + 0.5, rect.y + 0.5, rect.w - 1.0, rect.h - 1.0),
            4.0,
            border,
            1.0,
        );
        canvas.text_rect(
            fonts.copy,
            color,
            label,
            rect,
            STRING_ALIGN_CENTER,
            STRING_ALIGN_CENTER,
            STRING_FORMAT_NO_WRAP,
            STRING_TRIM_ELLIPSIS_CHARACTER,
        );
    }
}

fn draw_details_label(
    canvas: &Canvas,
    fonts: &Fonts,
    label: &str,
    top: f32,
    height: f32,
    value_x: f32,
) {
    unsafe {
        canvas.text_rect(
            fonts.label,
            COLOR_LABEL_TEXT,
            label,
            RectF::new(LABEL_X, top, (value_x - LABEL_X - 12.0).max(10.0), height),
            STRING_ALIGN_NEAR,
            STRING_ALIGN_CENTER,
            STRING_FORMAT_NO_WRAP,
            STRING_TRIM_ELLIPSIS_CHARACTER,
        );
    }
}

fn draw_value(
    canvas: &Canvas,
    font: GpFont,
    value: &str,
    top: f32,
    height: f32,
    right: f32,
    value_x: f32,
) {
    unsafe {
        canvas.text_rect(
            font,
            COLOR_VALUE_TEXT,
            value,
            RectF::new(value_x, top, (right - value_x).max(10.0), height),
            STRING_ALIGN_NEAR,
            STRING_ALIGN_CENTER,
            STRING_FORMAT_NO_WRAP,
            STRING_TRIM_ELLIPSIS_CHARACTER,
        );
    }
}

fn draw_path_block(
    canvas: &Canvas,
    fonts: &Fonts,
    parent: &str,
    leaf: &str,
    first_line_y: f32,
    width: f32,
    value_x: f32,
) {
    unsafe {
        let first = if parent.is_empty() { leaf } else { parent };
        canvas.text_rect(
            fonts.path,
            COLOR_PATH_TEXT,
            first,
            RectF::new(value_x, first_line_y, width.max(20.0), 17.0),
            STRING_ALIGN_NEAR,
            STRING_ALIGN_NEAR,
            STRING_FORMAT_NO_WRAP,
            STRING_TRIM_ELLIPSIS_PATH,
        );
        if !parent.is_empty() {
            canvas.text_rect(
                fonts.path,
                COLOR_PATH_TEXT,
                leaf,
                RectF::new(value_x, first_line_y + 17.0, width.max(20.0), 17.0),
                STRING_ALIGN_NEAR,
                STRING_ALIGN_NEAR,
                STRING_FORMAT_NO_WRAP,
                STRING_TRIM_ELLIPSIS_PATH,
            );
        }
    }
}

fn draw_project_link(
    canvas: &Canvas,
    fonts: &Fonts,
    state: &DialogState,
    rect: RectF,
    focused: bool,
) {
    if rect.w <= 0.0 {
        return;
    }
    let (color, underline_width) = if state.project_pressed {
        (COLOR_LINK_PRESSED, 1.5)
    } else if state.project_hover || focused {
        (COLOR_LINK_HOVER, 1.5)
    } else {
        (COLOR_ACCENT, 1.0)
    };
    let text_rect = RectF::new(rect.x + 4.0, rect.y, (rect.w - 8.0).max(8.0), rect.h);
    unsafe {
        canvas.text_rect(
            fonts.copy,
            color,
            &state.project_link_label,
            text_rect,
            STRING_ALIGN_NEAR,
            STRING_ALIGN_CENTER,
            STRING_FORMAT_NO_WRAP,
            STRING_TRIM_ELLIPSIS_CHARACTER,
        );
        let y = rect.y + rect.h - 6.0;
        canvas.line(
            text_rect.x,
            y,
            text_rect.x + text_rect.w,
            y,
            color,
            underline_width,
        );
        if focused {
            canvas.stroke_round_rect(
                RectF::new(rect.x + 0.5, rect.y + 0.5, rect.w - 1.0, rect.h - 1.0),
                3.0,
                COLOR_ACCENT,
                1.0,
            );
        }
    }
}

fn draw_fatal_scrollbar(canvas: &Canvas, state: &DialogState, view: RectF) {
    if state.body_scroll_max <= 0.0 || view.h <= 0.0 {
        return;
    }
    let content = view.h + state.body_scroll_max;
    let thumb_h = (view.h * view.h / content).clamp(FATAL_SCROLLBAR_MIN_H.min(view.h), view.h);
    let travel = (view.h - thumb_h).max(0.0);
    let progress = (state.body_scroll / state.body_scroll_max).clamp(0.0, 1.0);
    let x = view.x + view.w + FATAL_SCROLLBAR_GAP;
    let radius = FATAL_SCROLLBAR_W / 2.0;
    unsafe {
        canvas.fill_round_rect(
            RectF::new(x, view.y, FATAL_SCROLLBAR_W, view.h),
            radius,
            COLOR_ROW_SEP,
        );
        canvas.fill_round_rect(
            RectF::new(x, view.y + travel * progress, FATAL_SCROLLBAR_W, thumb_h),
            radius,
            COLOR_BUTTON_BORDER,
        );
    }
}

fn draw(canvas: &Canvas, state: &DialogState) {
    let Some(fonts) = state.fonts() else {
        return;
    };
    let Some(layout) = state.layout.as_ref() else {
        return;
    };
    let text_x = HEADER_TEXT_X;
    let text_w = CONTENT_RIGHT - text_x;
    let value_x = layout.value_x;
    let path_width = layout.copy.x - 12.0 - value_x;
    unsafe {
        canvas.clear(COLOR_WINDOW);
        canvas.draw_icon(state.icon_bitmap, PANEL_X as i32, 20, 36);
    }
    let (heading, subtitle) = match &state.view {
        View::Crashed => (&state.text.heading, &state.text.subtitle),
        View::Exporting => (&state.text.heading, &state.exporting_label),
        View::Exported(_) => (&state.export_done_heading, &state.export_done_subtitle),
        View::ExportFailed(error) => (&state.export_failed_heading, error),
    };
    unsafe {
        canvas.text_rect(
            fonts.title,
            COLOR_TITLE_TEXT,
            heading,
            RectF::new(text_x, 17.0, text_w, 28.0),
            STRING_ALIGN_NEAR,
            STRING_ALIGN_NEAR,
            STRING_FORMAT_NO_WRAP,
            STRING_TRIM_ELLIPSIS_CHARACTER,
        );
        canvas.text_rect(
            fonts.body,
            COLOR_BODY_TEXT,
            subtitle,
            RectF::new(text_x, 46.0, text_w, SUBTITLE_H),
            STRING_ALIGN_NEAR,
            STRING_ALIGN_NEAR,
            0,
            STRING_TRIM_ELLIPSIS_CHARACTER,
        );
    }

    let privacy_y = match (&state.view, &state.text.content) {
        (View::Exported(_), _) => {
            let panel = RectF::new(PANEL_X, PANEL_TOP, PANEL_W, 88.0);
            unsafe {
                canvas.fill_round_rect(panel, 6.0, COLOR_WHITE);
                canvas.stroke_round_rect(
                    RectF::new(PANEL_X + 0.5, PANEL_TOP + 0.5, PANEL_W - 1.0, 87.0),
                    6.0,
                    COLOR_PANEL_BORDER,
                    1.0,
                );
            }
            draw_details_label(
                canvas,
                fonts,
                &state.export_package_label,
                PANEL_TOP,
                48.0,
                value_x,
            );
            if let View::Exported(report) = &state.view {
                let (parent, leaf) = split_path_lines(&report.exported_to);
                draw_path_block(
                    canvas,
                    fonts,
                    &parent,
                    &leaf,
                    PANEL_TOP + 7.0,
                    path_width,
                    value_x,
                );
                unsafe {
                    canvas.line(
                        LABEL_X,
                        PANEL_TOP + 48.0,
                        DETAILS_RIGHT,
                        PANEL_TOP + 48.0,
                        COLOR_ROW_SEP,
                        1.0,
                    );
                }
                draw_details_label(
                    canvas,
                    fonts,
                    &state.export_files_label,
                    PANEL_TOP + 48.0,
                    40.0,
                    value_x,
                );
                let summary = native_export_summary(report);
                draw_value(
                    canvas,
                    fonts.body,
                    &summary,
                    PANEL_TOP + 48.0,
                    40.0,
                    DETAILS_RIGHT,
                    value_x,
                );
            }
            draw_copy_button(canvas, fonts, state, layout.copy);
            190.0
        }
        (
            View::Crashed | View::Exporting | View::ExportFailed(_),
            NativeDialogContent::Fatal { body },
        ) => {
            let panel_h = state.fatal_panel_height();
            let panel = RectF::new(PANEL_X, PANEL_TOP, PANEL_W, panel_h);
            unsafe {
                canvas.fill_round_rect(panel, 6.0, COLOR_WHITE);
                canvas.stroke_round_rect(
                    RectF::new(PANEL_X + 0.5, PANEL_TOP + 0.5, PANEL_W - 1.0, panel_h - 1.0),
                    6.0,
                    COLOR_PANEL_BORDER,
                    1.0,
                );
            }
            let body_y = PANEL_TOP + FATAL_PAD_Y;
            let body_view = RectF::new(
                PANEL_X + FATAL_PAD_X,
                body_y,
                fatal_body_width(state.body_scroll_max > 0.0),
                fatal_body_height(state.body_height),
            );
            unsafe {
                canvas.set_clip_rect(body_view);
                canvas.text_rect(
                    fonts.body,
                    COLOR_VALUE_TEXT,
                    body,
                    RectF::new(
                        body_view.x,
                        body_y - state.body_scroll,
                        body_view.w,
                        state.body_height + state.body_scroll_max + 2.0,
                    ),
                    STRING_ALIGN_NEAR,
                    STRING_ALIGN_NEAR,
                    0,
                    STRING_TRIM_NONE,
                );
                canvas.reset_clip();
            }
            draw_fatal_scrollbar(canvas, state, body_view);
            if state.has_crash_dir() {
                let sep_y = body_y + fatal_body_height(state.body_height) + FATAL_GAP;
                unsafe {
                    canvas.line(LABEL_X, sep_y, DETAILS_RIGHT, sep_y, COLOR_ROW_SEP, 1.0);
                }
                draw_details_label(
                    canvas,
                    fonts,
                    &state.text.dir_label,
                    sep_y,
                    FATAL_FOLDER_ROW_H,
                    value_x,
                );
                draw_path_block(
                    canvas,
                    fonts,
                    &state.text.crash_dir_parent,
                    &state.text.crash_dir_leaf,
                    sep_y + 7.0,
                    path_width,
                    value_x,
                );
                draw_copy_button(canvas, fonts, state, layout.copy);
            }
            PANEL_TOP + panel_h + 14.0
        }
        (
            View::Crashed | View::Exporting | View::ExportFailed(_),
            NativeDialogContent::Crash {
                error_type_label,
                address_label,
                thread_label,
                dump_label,
                error_type,
                address,
                thread_id,
                dump_name,
                dump_size,
            },
        ) => {
            let panel = RectF::new(PANEL_X, PANEL_TOP, PANEL_W, 188.0);
            unsafe {
                canvas.fill_round_rect(panel, 6.0, COLOR_WHITE);
                canvas.stroke_round_rect(
                    RectF::new(PANEL_X + 0.5, PANEL_TOP + 0.5, PANEL_W - 1.0, 187.0),
                    6.0,
                    COLOR_PANEL_BORDER,
                    1.0,
                );
            }
            let row1 = PANEL_TOP;
            let row2 = PANEL_TOP + 40.0;
            let row3 = PANEL_TOP + 74.0;
            let row4 = PANEL_TOP + 108.0;
            let row5 = PANEL_TOP + 142.0;
            draw_details_label(canvas, fonts, error_type_label, row1, 40.0, value_x);
            draw_value(
                canvas,
                fonts.body,
                error_type,
                row1,
                40.0,
                DETAILS_RIGHT,
                value_x,
            );
            unsafe {
                canvas.line(LABEL_X, row2, DETAILS_RIGHT, row2, COLOR_ROW_SEP, 1.0);
            }
            draw_details_label(canvas, fonts, address_label, row2, 34.0, value_x);
            draw_value(
                canvas,
                fonts.value,
                address,
                row2,
                34.0,
                DETAILS_RIGHT,
                value_x,
            );
            unsafe {
                canvas.line(LABEL_X, row3, DETAILS_RIGHT, row3, COLOR_ROW_SEP, 1.0);
            }
            draw_details_label(canvas, fonts, thread_label, row3, 34.0, value_x);
            draw_value(
                canvas,
                fonts.value,
                thread_id,
                row3,
                34.0,
                DETAILS_RIGHT,
                value_x,
            );
            unsafe {
                canvas.line(LABEL_X, row4, DETAILS_RIGHT, row4, COLOR_ROW_SEP, 1.0);
            }
            draw_details_label(canvas, fonts, dump_label, row4, 34.0, value_x);
            if let Some(size) = dump_size {
                draw_value(
                    canvas,
                    fonts.value,
                    dump_name,
                    row4,
                    34.0,
                    DETAILS_RIGHT,
                    value_x,
                );
                unsafe {
                    canvas.text_rect(
                        fonts.small,
                        COLOR_LABEL_TEXT,
                        size,
                        RectF::new(value_x + 106.0, row4, 160.0, 34.0),
                        STRING_ALIGN_NEAR,
                        STRING_ALIGN_CENTER,
                        STRING_FORMAT_NO_WRAP,
                        STRING_TRIM_ELLIPSIS_CHARACTER,
                    );
                }
            } else {
                draw_value(
                    canvas,
                    fonts.body,
                    dump_name,
                    row4,
                    34.0,
                    DETAILS_RIGHT,
                    value_x,
                );
            }
            unsafe {
                canvas.line(LABEL_X, row5, DETAILS_RIGHT, row5, COLOR_ROW_SEP, 1.0);
            }
            draw_details_label(canvas, fonts, &state.text.dir_label, row5, 46.0, value_x);
            draw_path_block(
                canvas,
                fonts,
                &state.text.crash_dir_parent,
                &state.text.crash_dir_leaf,
                row5 + 7.0,
                path_width,
                value_x,
            );
            draw_copy_button(canvas, fonts, state, layout.copy);
            288.0
        }
    };

    unsafe {
        canvas.text_rect(
            fonts.small,
            COLOR_PRIVACY_TEXT,
            &state.text.privacy,
            RectF::new(PANEL_X, privacy_y, PANEL_W, 32.0),
            STRING_ALIGN_NEAR,
            STRING_ALIGN_NEAR,
            0,
            STRING_TRIM_ELLIPSIS_CHARACTER,
        );
        canvas.line(
            PANEL_X,
            state.footer_line_y(),
            CONTENT_RIGHT,
            state.footer_line_y(),
            COLOR_FOOTER_SEP,
            1.0,
        );
    }
    for (index, button) in layout.buttons.iter().enumerate() {
        let hovered = state.hover == Some(index) && !state.copy_pressed;
        let pressed = state.pressed == Some(index);
        let focused = state.keyboard_focus && state.focus == index;
        draw_button(canvas, fonts, button, hovered, pressed, focused);
    }
    let project_focused = state.keyboard_focus && state.focus == layout.buttons.len();
    draw_project_link(canvas, fonts, state, layout.project_link, project_focused);
}

fn state_ptr(hwnd: Handle) -> *mut DialogState {
    let name = wide("Vera20kCrashDialogState");
    unsafe { GetPropW(hwnd, name.as_ptr()) as *mut DialogState }
}

/// Borrow the dialog state stored on `hwnd`. `wnd_proc` must drop the borrow
/// before calling Win32 APIs that can synchronously send messages or pump
/// (`DestroyWindow`, `SetWindowPos`, `SetFocus`, `ShellExecuteW`, clipboard).
unsafe fn state_mut<'a>(hwnd: Handle) -> Option<&'a mut DialogState> {
    let pointer = state_ptr(hwnd);
    if pointer.is_null() {
        None
    } else {
        Some(unsafe { &mut *pointer })
    }
}

fn paint(hwnd: Handle, state: &mut DialogState, hdc: Handle) {
    let mut client = Rect::default();
    if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
        return;
    }
    let width = client.right - client.left;
    let height = client.bottom - client.top;
    if width <= 0 || height <= 0 {
        return;
    }
    let memory_dc = unsafe { CreateCompatibleDC(hdc) };
    if memory_dc.is_null() {
        return;
    }
    let bitmap = unsafe { CreateCompatibleBitmap(hdc, width, height) };
    if bitmap.is_null() {
        unsafe {
            DeleteDC(memory_dc);
        }
        return;
    }
    let old = unsafe { SelectObject(memory_dc, bitmap) };
    let Some(canvas) = (unsafe { Canvas::new(memory_dc, state.dpi) }) else {
        unsafe {
            SelectObject(memory_dc, old);
            DeleteObject(bitmap);
            DeleteDC(memory_dc);
        }
        return;
    };
    if state.layout.is_none() {
        let layout = state.compute_layout(&canvas);
        state.layout = Some(layout);
    }
    draw(&canvas, state);
    unsafe {
        BitBlt(hdc, 0, 0, width, height, memory_dc, 0, 0, SRCCOPY);
    }
    drop(canvas);
    unsafe {
        SelectObject(memory_dc, old);
        DeleteObject(bitmap);
        DeleteDC(memory_dc);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut paint_struct: PaintStruct = unsafe { std::mem::zeroed() };
            let hdc = unsafe { BeginPaint(hwnd, &mut paint_struct) };
            if !hdc.is_null() {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    paint(hwnd, state, hdc);
                }
                unsafe {
                    EndPaint(hwnd, &paint_struct);
                }
            }
            0
        }
        WM_SIZE => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                state.layout = None;
                unsafe {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_DPICHANGED => {
            let mut suggested = None;
            let mut handled = false;
            {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    handled = true;
                    let dpi = ((wparam & 0xFFFF) as u32).max(96);
                    state.dpi = dpi;
                    if let Some(fonts) = unsafe { create_fonts() } {
                        state.fonts = Some(fonts);
                    }
                    state.layout = None;
                    if lparam != 0 {
                        suggested = Some(unsafe { *(lparam as *const Rect) });
                    }
                }
            }
            // SetWindowPos synchronously sends WM_SIZE/WM_WINDOWPOSCHANGED, so
            // call it after releasing the DialogState borrow.
            if let Some(suggested) = suggested {
                unsafe {
                    SetWindowPos(
                        hwnd,
                        ptr::null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            if handled {
                unsafe {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_SETCURSOR => {
            if (lparam & 0xFFFF) as u32 == HTCLIENT {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    let mut point = Point { x: 0, y: 0 };
                    let over_link = unsafe { GetCursorPos(&mut point) } != 0
                        && unsafe { ScreenToClient(hwnd, &mut point) } != 0
                        && state.layout.as_ref().is_some_and(|layout| {
                            let scale = state.dpi.max(96) as f32 / 96.0;
                            hit_project_link(layout, point.x as f32 / scale, point.y as f32 / scale)
                        });
                    if over_link {
                        let hand = unsafe { LoadCursorW(ptr::null_mut(), IDC_HAND) };
                        if !hand.is_null() {
                            unsafe {
                                SetCursor(hand);
                            }
                            return 1;
                        }
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEMOVE => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                unsafe {
                    state.ensure_layout_hwnd(hwnd);
                }
                let (x, y) = mouse_logical(lparam, state.dpi);
                let hover = state
                    .layout
                    .as_ref()
                    .and_then(|layout| hit_button(layout, x, y));
                let copy_hover = state
                    .layout
                    .as_ref()
                    .is_some_and(|layout| layout.copy.contains(x, y));
                let project_hover = state
                    .layout
                    .as_ref()
                    .is_some_and(|layout| hit_project_link(layout, x, y));
                let changed = state.hover != hover
                    || state.copy_hover != copy_hover
                    || state.project_hover != project_hover;
                state.hover = hover;
                state.copy_hover = copy_hover;
                state.project_hover = project_hover;
                if !state.tracking_mouse {
                    let mut track = TrackMouseEventData {
                        cb_size: std::mem::size_of::<TrackMouseEventData>() as u32,
                        flags: TME_LEAVE,
                        hwnd_track: hwnd,
                        hover_time: 0,
                    };
                    if unsafe { TrackMouseEvent(&mut track) } != 0 {
                        state.tracking_mouse = true;
                    }
                }
                if changed {
                    unsafe {
                        InvalidateRect(hwnd, ptr::null(), 0);
                    }
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                state.tracking_mouse = false;
                state.hover = None;
                state.copy_hover = false;
                state.project_hover = false;
                unsafe {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            if state_ptr(hwnd).is_null() {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            // SetFocus can synchronously deliver focus messages; do it before
            // borrowing DialogState.
            unsafe {
                SetFocus(hwnd);
            }
            let mut capture = false;
            let mut invalidate = false;
            {
                let Some(state) = (unsafe { state_mut(hwnd) }) else {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                };
                unsafe {
                    state.ensure_layout_hwnd(hwnd);
                }
                let (x, y) = mouse_logical(lparam, state.dpi);
                let button = state
                    .layout
                    .as_ref()
                    .and_then(|layout| hit_button(layout, x, y));
                let copy = state
                    .layout
                    .as_ref()
                    .is_some_and(|layout| layout.copy.contains(x, y));
                let project = state
                    .layout
                    .as_ref()
                    .is_some_and(|layout| hit_project_link(layout, x, y));
                let project_focus = state
                    .layout
                    .as_ref()
                    .map_or(state.focus, |layout| layout.buttons.len());
                state.keyboard_focus = false;
                if button.is_some() || copy || project {
                    capture = true;
                    state.pressed = button;
                    state.copy_pressed = copy && button.is_none();
                    state.project_pressed = project && button.is_none() && !copy;
                    if let Some(index) = button {
                        state.focus = index;
                    } else if project {
                        state.focus = project_focus;
                    }
                    invalidate = true;
                }
            }
            if capture {
                unsafe {
                    SetCapture(hwnd);
                }
            }
            if invalidate {
                unsafe {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let captured = unsafe { GetCapture() } == hwnd;
            if captured {
                unsafe {
                    ReleaseCapture();
                }
            }
            let mut deferred = None;
            let mut copy_path = None;
            let mut invalidate;
            {
                let Some(state) = (unsafe { state_mut(hwnd) }) else {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                };
                let pressed = state.pressed.take();
                let copy_pressed = state.copy_pressed;
                state.copy_pressed = false;
                let project_pressed = state.project_pressed;
                state.project_pressed = false;
                let (x, y) = mouse_logical(lparam, state.dpi);
                let over_button = state
                    .layout
                    .as_ref()
                    .and_then(|layout| hit_button(layout, x, y));
                let over_copy = state
                    .layout
                    .as_ref()
                    .is_some_and(|layout| layout.copy.contains(x, y));
                let over_project = state
                    .layout
                    .as_ref()
                    .is_some_and(|layout| hit_project_link(layout, x, y));
                let project_focus = state
                    .layout
                    .as_ref()
                    .map_or(state.focus, |layout| layout.buttons.len());
                if let Some(index) = pressed {
                    if over_button == Some(index) {
                        state.focus = index;
                        deferred = state.activate(hwnd, index);
                    }
                } else if copy_pressed && over_copy {
                    copy_path = Some(state.view_copy_path());
                } else if project_pressed && over_project {
                    state.focus = project_focus;
                    deferred = state.activate(hwnd, project_focus);
                }
                invalidate = !state.crash_dir.as_os_str().is_empty();
            }
            // Clipboard and shell calls can re-enter the window procedure; run
            // them only after the DialogState borrow has ended.
            if let Some(path) = copy_path {
                let copied = copy_to_clipboard(hwnd, &path);
                if copied && let Some(state) = unsafe { state_mut(hwnd) } {
                    state.copied = true;
                    unsafe {
                        SetTimer(hwnd, COPY_TIMER, 1500, ptr::null());
                    }
                }
                invalidate = true;
            }
            if let Some(target) = deferred {
                target.run();
            }
            if invalidate {
                unsafe {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_TIMER => {
            if wparam == COPY_TIMER {
                if let Some(state) = unsafe { state_mut(hwnd) } {
                    state.copied = false;
                }
                unsafe {
                    KillTimer(hwnd, COPY_TIMER);
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CHAR => 0,
        WM_MOUSEWHEEL => {
            let mut changed = false;
            if let Some(state) = unsafe { state_mut(hwnd) } {
                let delta = ((wparam >> 16) as u16) as i16 as f32;
                if delta != 0.0 && state.body_scrollable() {
                    changed = state.scroll_body(-delta / 120.0 * FATAL_SCROLL_STEP);
                }
            }
            if changed {
                unsafe {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_KEYDOWN => {
            let mut deferred = None;
            let mut invalidate = false;
            let mut close = false;
            let mut call_default = false;
            {
                let Some(state) = (unsafe { state_mut(hwnd) }) else {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                };
                unsafe {
                    state.ensure_layout_hwnd(hwnd);
                }
                let count = state
                    .layout
                    .as_ref()
                    .map_or(0, |layout| focus_count(layout));
                if count == 0 {
                    call_default = true;
                } else {
                    let key = wparam as u32;
                    match key {
                        VK_TAB => {
                            let backwards = unsafe { GetKeyState(VK_SHIFT) } < 0;
                            state.focus = state.layout.as_ref().map_or(state.focus, |layout| {
                                next_enabled_focus(layout, state.focus, !backwards)
                            });
                            state.keyboard_focus = true;
                            state.hover = None;
                            state.pressed = None;
                            state.project_hover = false;
                            state.project_pressed = false;
                            invalidate = true;
                        }
                        VK_LEFT | VK_RIGHT => {
                            state.focus = state.layout.as_ref().map_or(state.focus, |layout| {
                                next_enabled_focus(layout, state.focus, key == VK_RIGHT)
                            });
                            state.keyboard_focus = true;
                            state.hover = None;
                            state.project_hover = false;
                            state.project_pressed = false;
                            invalidate = true;
                        }
                        VK_RETURN | VK_SPACE => {
                            let index = state.focus.min(count - 1);
                            deferred = state.activate(hwnd, index);
                        }
                        VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END
                            if state.body_scrollable() =>
                        {
                            let delta = match key {
                                VK_UP => -FATAL_SCROLL_STEP,
                                VK_DOWN => FATAL_SCROLL_STEP,
                                VK_PRIOR => -state.body_height,
                                VK_NEXT => state.body_height,
                                VK_HOME => -state.body_scroll_max,
                                _ => state.body_scroll_max,
                            };
                            if state.scroll_body(delta) {
                                invalidate = true;
                            }
                        }
                        VK_ESCAPE => close = true,
                        _ => call_default = true,
                    }
                }
            }
            if call_default {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            if close {
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
            }
            if let Some(target) = deferred {
                target.run();
            }
            if invalidate {
                unsafe {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_APP_EXPORT_DONE => {
            let pointer = lparam as *mut Result<ExportReport, String>;
            if !pointer.is_null() {
                let outcome = unsafe { *Box::from_raw(pointer) };
                let resize = if let Some(state) = unsafe { state_mut(hwnd) } {
                    state.finish_export(hwnd, outcome);
                    Some((state.dpi, state.view_client_height()))
                } else {
                    None
                };
                // SetWindowPos sends WM_SIZE synchronously, so resize only
                // after the DialogState borrow above has ended.
                if let Some((dpi, logical_h)) = resize {
                    resize_window_to_logical_height(hwnd, dpi, logical_h);
                }
            }
            0
        }
        WM_CLOSE => {
            let exporting = unsafe { state_mut(hwnd) }
                .is_some_and(|state| matches!(state.view, View::Exporting));
            if !exporting {
                unsafe {
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        WM_NCDESTROY => {
            let name = wide("Vera20kCrashDialogState");
            let pointer = unsafe { RemovePropW(hwnd, name.as_ptr()) } as *mut DialogState;
            if !pointer.is_null() {
                unsafe {
                    drop(Box::from_raw(pointer));
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Show the crash window and wait until the player closes it. Returns `false`
/// without showing anything when the window or its fonts could not be created,
/// so the caller can fall back to the message box.
pub(super) fn show(info: &CrashDialogInfo) -> bool {
    show_prepared(native_crash_text(info))
}

/// Show the same window for a hang dump written while the game is still
/// running. The helper calls the callback on its own loop; the app spawns a
/// thread so multiple hangs or a later crash never queue behind this window.
pub(super) fn show_hang(info: &HangDialogInfo) -> bool {
    show_prepared(native_hang_text(info))
}

/// Show a fatal error (Rust panic, startup failure or a lost graphics device)
/// in the same self-drawn window as native crashes, with wrapped message text
/// and the crash folder row when one exists.
pub(super) fn show_fatal(text: NativeDialogText) -> bool {
    show_prepared(text)
}

fn fatal_body_width(scrollable: bool) -> f32 {
    let gutter = if scrollable { FATAL_BODY_GUTTER } else { 0.0 };
    PANEL_W - 2.0 * FATAL_PAD_X - gutter
}

fn measure_fatal_body(canvas: &Canvas, fonts: &Fonts, body: &str, width: f32) -> f32 {
    if body.is_empty() {
        return 0.0;
    }
    let measured = unsafe { canvas.measure_wrapped(fonts.body, body, width) };
    measured.ceil().max(0.0)
}

/// A first paragraph that wraps past the subtitle rectangle keeps the window
/// compact only by dropping text; move it into the wrapped body instead.
fn merge_overflowing_subtitle(subtitle: &mut String, body: &mut String, subtitle_height: f32) {
    if subtitle.is_empty() || subtitle_height <= SUBTITLE_H {
        return;
    }
    let first = std::mem::take(subtitle);
    if body.is_empty() {
        *body = first;
    } else {
        *body = format!("{first}\n\n{body}");
    }
}

fn measure_fatal_body_logical(
    hwnd: Handle,
    fonts: &Fonts,
    text: &mut NativeDialogText,
    width: f32,
) -> f32 {
    let NativeDialogText {
        subtitle, content, ..
    } = text;
    let NativeDialogContent::Fatal { body } = content else {
        return 0.0;
    };
    if body.is_empty() && subtitle.is_empty() {
        return 0.0;
    }
    let hdc = unsafe { GetDC(hwnd) };
    if hdc.is_null() {
        return FATAL_BODY_MIN_H;
    }
    let measured = match unsafe { Canvas::new(hdc, 96) } {
        Some(canvas) => {
            if !subtitle.is_empty() {
                let width = CONTENT_RIGHT - HEADER_TEXT_X;
                let height = unsafe { canvas.measure_wrapped(fonts.body, subtitle, width) };
                merge_overflowing_subtitle(subtitle, body, height);
            }
            measure_fatal_body(&canvas, fonts, body, width)
        }
        None => FATAL_BODY_MIN_H,
    };
    unsafe {
        ReleaseDC(hwnd, hdc);
    }
    measured
}

fn outer_size_for_client(dpi: u32, logical_h: f32) -> (i32, i32) {
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style = WS_EX_TOPMOST | WS_EX_APPWINDOW;
    let scale = dpi.max(96) as f32 / 96.0;
    let client_w = (CLIENT_W as f32 * scale).round().max(CLIENT_W as f32) as i32;
    let client_h = (logical_h * scale).round().max(logical_h) as i32;
    let mut window_rect = Rect {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut window_rect, style, 0, ex_style, dpi);
    }
    (
        (window_rect.right - window_rect.left).max(client_w),
        (window_rect.bottom - window_rect.top).max(client_h),
    )
}

fn resize_window_to_logical_height(hwnd: Handle, dpi: u32, logical_h: f32) {
    let (outer_w, outer_h) = outer_size_for_client(dpi, logical_h);
    let mut current = Rect::default();
    if unsafe { GetWindowRect(hwnd, &mut current) } == 0 {
        return;
    }
    let current_w = (current.right - current.left).max(0);
    let current_h = (current.bottom - current.top).max(0);
    if current_w == outer_w && current_h == outer_h {
        return;
    }
    let x = current.left + (current_w - outer_w) / 2;
    let y = current.top + (current_h - outer_h) / 2;
    unsafe {
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            x,
            y,
            outer_w,
            outer_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn show_prepared(text: NativeDialogText) -> bool {
    // The helper is a plain Win32 process without a DPI-aware manifest. Opt in
    // before creating any window so the system does not bitmap-stretch the
    // dialog on high-DPI displays.
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            let _ = SetProcessDPIAware();
        }
    }
    let mut token: usize = 0;
    let startup = GdiplusStartupInput {
        gdiplus_version: 1,
        debug_event_callback: ptr::null_mut(),
        suppress_background_thread: 0,
        suppress_external_codecs: 0,
    };
    if unsafe { GdiplusStartup(&mut token, &startup, ptr::null_mut()) } != 0 {
        return false;
    }
    let shown = unsafe { show_inner(text) };
    unsafe {
        GdiplusShutdown(token);
    }
    shown
}

unsafe fn show_inner(mut text: NativeDialogText) -> bool {
    let class_name = wide(&format!(
        "Vera20kCrashDialog{}",
        DIALOG_CLASS_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    let cursor = unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) };
    let class = WndClassExW {
        cb_size: std::mem::size_of::<WndClassExW>() as u32,
        style: 0,
        wnd_proc: Some(wnd_proc),
        cls_extra: 0,
        wnd_extra: 0,
        instance,
        icon: ptr::null_mut(),
        cursor,
        background: ptr::null_mut(),
        menu_name: ptr::null(),
        class_name: class_name.as_ptr(),
        icon_small: ptr::null_mut(),
    };
    if unsafe { RegisterClassExW(&class) } == 0 {
        return false;
    }
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style = WS_EX_TOPMOST | WS_EX_APPWINDOW;
    let title = wide("VERA20k");
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            0,
            0,
            CLIENT_W,
            CLIENT_H,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null_mut(),
        )
    };
    if hwnd.is_null() {
        unsafe {
            UnregisterClassW(class_name.as_ptr(), instance);
        }
        return false;
    }
    let dpi = {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 { 96 } else { dpi.max(96) }
    };
    unsafe {
        ClipCursor(ptr::null());
    }
    let (icon, small_icon, icons_owned) = load_icons(instance, dpi);
    if !icon.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG, icon as isize);
        }
    }
    if !small_icon.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL, small_icon as isize);
        }
    }
    let icon_bitmap = if icon.is_null() {
        ptr::null_mut()
    } else {
        let mut bitmap = ptr::null_mut();
        let status = unsafe { GdipCreateBitmapFromHICON(icon, &mut bitmap) };
        if status == 0 && !bitmap.is_null() {
            bitmap
        } else {
            ptr::null_mut()
        }
    };
    let fonts = unsafe { create_fonts() };
    if fonts.is_none() {
        unsafe {
            if !icon_bitmap.is_null() {
                GdipDisposeImage(icon_bitmap);
            }
            if icons_owned {
                if !icon.is_null() {
                    DestroyIcon(icon);
                }
                if !small_icon.is_null() && small_icon != icon {
                    DestroyIcon(small_icon);
                }
            }
            DestroyWindow(hwnd);
            UnregisterClassW(class_name.as_ptr(), instance);
        }
        return false;
    }
    let is_fatal = matches!(text.content, NativeDialogContent::Fatal { .. });
    let has_crash_dir = !text.crash_dir.as_os_str().is_empty();
    let mut position = Point { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut position);
    }
    let monitor = unsafe { MonitorFromPoint(position, MONITOR_DEFAULTTOPRIMARY) };
    let mut monitor_info = MonitorInfo {
        cb_size: std::mem::size_of::<MonitorInfo>() as u32,
        rc_monitor: Rect::default(),
        rc_work: Rect::default(),
        dw_flags: 0,
    };
    let has_monitor =
        !monitor.is_null() && unsafe { GetMonitorInfoW(monitor, &mut monitor_info) } != 0;
    let max_client_h = if has_monitor {
        max_client_logical_for_work(dpi, monitor_info.rc_work.bottom - monitor_info.rc_work.top)
    } else {
        f32::INFINITY
    };
    let content_height = match fonts.as_ref() {
        Some(fonts) => measure_fatal_body_logical(hwnd, fonts, &mut text, fatal_body_width(false)),
        None => 0.0,
    };
    let (mut body_height, mut body_scroll_max) = if is_fatal {
        fatal_body_metrics(content_height, has_crash_dir, max_client_h)
    } else {
        (0.0, 0.0)
    };
    if body_scroll_max > 0.0
        && let Some(fonts) = fonts.as_ref()
    {
        let content_height =
            measure_fatal_body_logical(hwnd, fonts, &mut text, fatal_body_width(true));
        (body_height, body_scroll_max) =
            fatal_body_metrics(content_height, has_crash_dir, max_client_h);
    }
    let state = Box::new(DialogState {
        dpi,
        crash_dir: text.crash_dir.clone(),
        text,
        body_height,
        body_scroll: 0.0,
        body_scroll_max,
        export_done_heading: crate::i18n::tr("VERA:CrashDialogExportDoneHeading"),
        export_done_subtitle: crate::i18n::tr("VERA:CrashDialogExportDoneSubtitle"),
        export_package_label: crate::i18n::tr("VERA:CrashDialogExportPackage"),
        export_files_label: crate::i18n::tr("VERA:CrashDialogExportFiles"),
        exporting_label: crate::i18n::tr("VERA:CrashDialogExporting"),
        open_export_dir: crate::i18n::tr("VERA:CrashDialogOpenExportDir"),
        export_failed_heading: crate::i18n::tr("VERA:CrashDialogExportFailedHeading"),
        project_link_label: crate::i18n::tr("VERA:CrashDialogProjectHomepage"),
        fonts,
        icon,
        small_icon,
        icons_owned,
        icon_bitmap,
        view: View::Crashed,
        hover: None,
        pressed: None,
        copy_hover: false,
        copy_pressed: false,
        project_hover: false,
        project_pressed: false,
        copied: false,
        focus: if is_fatal && !has_crash_dir { 1 } else { 2 },
        keyboard_focus: false,
        tracking_mouse: false,
        layout: None,
    });
    let pointer = Box::into_raw(state);
    let prop = wide("Vera20kCrashDialogState");
    if unsafe { SetPropW(hwnd, prop.as_ptr(), pointer as Handle) } == 0 {
        unsafe {
            drop(Box::from_raw(pointer));
            DestroyWindow(hwnd);
            UnregisterClassW(class_name.as_ptr(), instance);
        }
        return false;
    }
    apply_dwm(hwnd);
    let logical_h = if is_fatal {
        fatal_client_height(body_height, has_crash_dir)
    } else {
        CLIENT_H as f32
    };
    let (outer_w, outer_h) = outer_size_for_client(dpi, logical_h);
    let work = if has_monitor {
        monitor_info.rc_work
    } else {
        Rect {
            left: 0,
            top: 0,
            right: outer_w,
            bottom: outer_h,
        }
    };
    let x = work.left + ((work.right - work.left) - outer_w) / 2;
    let y = work.top + ((work.bottom - work.top) - outer_h) / 2;
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x.max(work.left),
            y.max(work.top),
            outer_w,
            outer_h,
            SWP_SHOWWINDOW,
        );
        UpdateWindow(hwnd);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
    }
    let mut msg: Msg = unsafe { std::mem::zeroed() };
    loop {
        let result = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    unsafe {
        UnregisterClassW(class_name.as_ptr(), instance);
    }
    true
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    fn make_layout(disabled: [bool; 3]) -> Layout {
        let actions = [Action::Close, Action::OpenCrashDir, Action::Export];
        Layout {
            buttons: actions
                .into_iter()
                .zip(disabled)
                .map(|(action, disabled)| ButtonLayout {
                    action,
                    rect: RectF::new(0.0, 0.0, 1.0, 1.0),
                    label: String::new(),
                    primary: false,
                    disabled,
                })
                .collect(),
            copy: RectF::new(0.0, 0.0, 0.0, 0.0),
            project_link: RectF::new(20.0, 20.0, 80.0, 32.0),
            value_x: 0.0,
        }
    }

    #[test]
    fn disabled_buttons_ignore_keyboard_activation() {
        let layout = make_layout([false, true, false]);
        assert!(matches!(
            enabled_button_action(&layout, 0),
            Some(Action::Close)
        ));
        assert!(enabled_button_action(&layout, 1).is_none());
        assert!(matches!(
            enabled_button_action(&layout, 2),
            Some(Action::Export)
        ));
    }

    #[test]
    fn keyboard_focus_skips_disabled_buttons() {
        let layout = make_layout([false, true, false]);
        assert_eq!(next_enabled_focus(&layout, 0, true), 2);
        assert_eq!(next_enabled_focus(&layout, 2, false), 0);

        let exporting = make_layout([true, true, true]);
        assert_eq!(next_enabled_focus(&exporting, 2, true), 3);
        assert_eq!(next_enabled_focus(&exporting, 2, false), 3);
        assert_eq!(next_enabled_focus(&exporting, 3, true), 3);
    }

    #[test]
    fn project_link_is_in_keyboard_order_and_hit_test() {
        let layout = make_layout([false, false, false]);
        assert_eq!(focus_count(&layout), 4);
        assert_eq!(next_enabled_focus(&layout, 2, true), 3);
        assert_eq!(next_enabled_focus(&layout, 3, true), 0);
        assert!(matches!(
            focus_action(&layout, 3),
            Some(Action::OpenProjectHomepage)
        ));
        assert!(hit_project_link(&layout, 30.0, 30.0));
        assert!(!hit_project_link(&layout, 10.0, 30.0));
    }

    fn test_state(layout: Layout) -> DialogState {
        let text = || String::new();
        DialogState {
            dpi: 96,
            crash_dir: PathBuf::from("crash-dir"),
            text: NativeDialogText {
                crash_dir: PathBuf::from("crash-dir"),
                heading: text(),
                subtitle: text(),
                dir_label: text(),
                crash_dir_parent: text(),
                crash_dir_leaf: text(),
                copy: text(),
                copied: text(),
                open_crash_dir: text(),
                privacy: text(),
                export_action: text(),
                close: text(),
                content: NativeDialogContent::Crash {
                    error_type_label: text(),
                    address_label: text(),
                    thread_label: text(),
                    dump_label: text(),
                    error_type: text(),
                    address: text(),
                    thread_id: text(),
                    dump_name: text(),
                    dump_size: None,
                },
            },
            body_height: 0.0,
            body_scroll: 0.0,
            body_scroll_max: 0.0,
            export_done_heading: text(),
            export_done_subtitle: text(),
            export_package_label: text(),
            export_files_label: text(),
            exporting_label: text(),
            open_export_dir: text(),
            export_failed_heading: text(),
            project_link_label: text(),
            fonts: None,
            icon: ptr::null_mut(),
            small_icon: ptr::null_mut(),
            icons_owned: false,
            icon_bitmap: ptr::null_mut(),
            view: View::Crashed,
            hover: None,
            pressed: None,
            copy_hover: false,
            copy_pressed: false,
            project_hover: false,
            project_pressed: false,
            copied: false,
            focus: 0,
            keyboard_focus: false,
            tracking_mouse: false,
            layout: Some(layout),
        }
    }

    #[test]
    fn activation_defers_shell_opens() {
        let mut state = test_state(make_layout([false, false, false]));
        assert!(matches!(
            state.activate(ptr::null_mut(), 1),
            Some(DeferredOpen::Folder(path)) if path == "crash-dir"
        ));
        assert!(matches!(
            state.activate(ptr::null_mut(), 3),
            Some(DeferredOpen::Url(url)) if url == PROJECT_HOMEPAGE_URL
        ));
        assert!(state.activate(ptr::null_mut(), 0).is_none());
    }

    #[test]
    fn the_fixed_crash_layout_keeps_the_original_window_height() {
        assert_eq!(fatal_panel_height(116.0, true), 188.0);
        assert_eq!(fatal_client_height(116.0, true), CLIENT_H as f32);
        assert_eq!(fatal_body_width(false), PANEL_W - 2.0 * FATAL_PAD_X);
        assert_eq!(
            fatal_body_width(true),
            fatal_body_width(false) - FATAL_BODY_GUTTER
        );
    }

    #[test]
    fn a_fatal_panel_grows_with_the_message_and_keeps_the_folder_row() {
        let short = fatal_client_height(0.0, false);
        let long = fatal_client_height(120.0, false);
        let with_folder = fatal_client_height(120.0, true);
        assert!(long > short, "{long} <= {short}");
        assert!(
            with_folder > long,
            "the crash folder row must make the dialog taller: {with_folder} <= {long}"
        );
        assert_eq!(
            with_folder - long,
            FATAL_GAP + FATAL_FOLDER_ROW_H - FATAL_PAD_Y
        );
        assert!(fatal_panel_height(120.0, true) > fatal_panel_height(120.0, false));
        assert_eq!(fatal_body_height(0.0), FATAL_BODY_MIN_H);
        assert_eq!(fatal_body_height(200.0), 200.0);
    }

    #[test]
    fn a_subtitle_that_overflows_moves_into_the_wrapped_body() {
        let mut subtitle = "a long first paragraph".to_owned();
        let mut body = "the remaining details".to_owned();
        merge_overflowing_subtitle(&mut subtitle, &mut body, SUBTITLE_H + 1.0);
        assert!(subtitle.is_empty());
        assert_eq!(body, "a long first paragraph\n\nthe remaining details");

        let mut subtitle = "short".to_owned();
        let mut body = "details".to_owned();
        merge_overflowing_subtitle(&mut subtitle, &mut body, SUBTITLE_H);
        assert_eq!(subtitle, "short");
        assert_eq!(body, "details");

        let mut subtitle = "only paragraph".to_owned();
        let mut body = String::new();
        merge_overflowing_subtitle(&mut subtitle, &mut body, SUBTITLE_H + 1.0);
        assert!(subtitle.is_empty());
        assert_eq!(body, "only paragraph");
    }

    #[test]
    fn fatal_body_scrolls_instead_of_ellipsizing_overflow() {
        let (visible, overflow) = fatal_body_metrics(600.0, true, 396.0);
        assert_eq!(visible, 116.0);
        assert_eq!(overflow, 484.0);

        let (visible, overflow) = fatal_body_metrics(100.0, true, 396.0);
        assert_eq!(visible, 100.0);
        assert_eq!(overflow, 0.0);

        let (visible, overflow) = fatal_body_metrics(0.0, false, f32::INFINITY);
        assert_eq!(visible, FATAL_BODY_MIN_H);
        assert_eq!(overflow, 0.0);

        let (visible, overflow) = fatal_body_metrics(900.0, false, f32::INFINITY);
        assert_eq!(visible, 900.0);
        assert_eq!(overflow, 0.0);
    }

    #[test]
    fn body_scroll_stays_within_the_measured_overflow() {
        assert_eq!(scroll_body_offset(0.0, 48.0, 100.0), 48.0);
        assert_eq!(scroll_body_offset(80.0, 48.0, 100.0), 100.0);
        assert_eq!(scroll_body_offset(20.0, -48.0, 100.0), 0.0);
        assert_eq!(scroll_body_offset(50.0, 48.0, 0.0), 0.0);
        assert_eq!(scroll_body_offset(150.0, 0.0, 100.0), 100.0);
    }

    #[test]
    fn the_dialog_height_stays_inside_the_monitor_work_area() {
        for dpi in [96, 120, 144, 168, 192] {
            let work_h = 1040;
            let max = max_client_logical_for_work(dpi, work_h);
            assert!(
                outer_size_for_client(dpi, max).1 <= work_h,
                "dpi {dpi}: max {max}"
            );
            assert!(
                outer_size_for_client(dpi, max + 1.0).1 > work_h,
                "dpi {dpi}: max {max}"
            );
        }
    }
}
