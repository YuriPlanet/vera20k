//! Process-local OS input-method (IME) state owned by [`super::PlatformState`].
//!
//! Presentation-only: never serialized or read by the deterministic simulation.

use crate::ui::shell::geom::RectPx;

/// The composition colour `[0xAC4618]`, COLORREF `0x9F9F` that
/// ShellDialog__SubclassChildByClass `0x0060F9A0` sets.
pub(crate) const COMPOSITION_RGB: [u8; 3] = [0x9F, 0x9F, 0x00];

/// An edit that takes IME input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImeTarget {
    InGameChat,
    #[cfg(not(target_os = "android"))]
    WolLobbyEdit,
    #[cfg(not(target_os = "android"))]
    SetupChat,
    #[cfg(not(target_os = "android"))]
    LanLobbyChat,
    #[cfg(not(target_os = "android"))]
    ChooseMapSearch,
    #[cfg(not(target_os = "android"))]
    MainMenuConversionName,
    #[cfg(not(target_os = "android"))]
    InGameConversionName,
    /// Android only: the focused `Edit` of a GUI page, whichever screen owns it
    /// (`app::input::ime`); the text goes to that screen's own input path. It
    /// takes the place of the desktop's per-screen targets.
    #[cfg(target_os = "android")]
    Gui,
}

/// Process-local input-method state. Presentation-only: never serialized or
/// read by the deterministic simulation.
#[derive(Debug, Default)]
pub(crate) struct ImeState {
    /// The value last handed to `Window::set_ime_allowed`.
    allowed: bool,
    target: Option<ImeTarget>,
    /// The composition string `0x00B73318`, in UTF-16 units.
    composition: Vec<u16>,
    /// The composition cursor `0x00B73568`, in UTF-16 units.
    cursor: usize,
    /// The area last handed to `Window::set_ime_cursor_area`.
    area: Option<RectPx>,
    /// Android: the buffer last read from the input method (`util::android_ime`).
    #[cfg(target_os = "android")]
    android_text: String,
    /// Android: the edit that buffer was seeded from.
    #[cfg(target_os = "android")]
    android_target: Option<ImeTarget>,
    /// Android: frames left to re-assert the seeded text while the platform
    /// still reports the previous edit's.
    #[cfg(target_os = "android")]
    android_reseed: u8,
    /// Android: the platform's buffer has echoed the seed at least once, so a
    /// difference from here on is the player's typing.
    #[cfg(target_os = "android")]
    android_synced: bool,
    /// Android: whether the input method was last told to hide the focused
    /// edit's text (a password box).
    #[cfg(target_os = "android")]
    android_secret: Option<bool>,
}

impl ImeState {
    pub(crate) fn target(&self) -> Option<ImeTarget> {
        self.target
    }

    pub(crate) fn allowed(&self) -> bool {
        self.allowed
    }

    pub(crate) fn area(&self) -> Option<RectPx> {
        self.area
    }

    pub(crate) fn set_target(&mut self, target: Option<ImeTarget>) {
        self.target = target;
    }

    pub(crate) fn set_allowed(&mut self, allowed: bool) {
        self.allowed = allowed;
        self.area = None;
    }

    pub(crate) fn set_area(&mut self, rect: RectPx) {
        self.area = Some(rect);
    }

    pub(crate) fn set_preedit(&mut self, composition: Vec<u16>, cursor: usize) {
        self.composition = composition;
        self.cursor = cursor;
    }

    /// The open composition and its cursor, when `target` owns it.
    pub(crate) fn composition(&self, target: ImeTarget) -> Option<(&[u16], usize)> {
        (self.target == Some(target) && !self.composition.is_empty())
            .then_some((self.composition.as_slice(), self.cursor))
    }

    /// The open composition and its cursor, whichever edit owns it (the
    /// focused edit of the screen that routed the input method).
    pub(crate) fn open_composition(&self) -> Option<(&[u16], usize)> {
        let target = self.target?;
        self.composition(target)
    }

    /// While a composition is open, keys go to the input method (Windows
    /// delivers them as VK_PROCESSKEY), not to the edit.
    pub(crate) fn composing(&self) -> bool {
        !self.composition.is_empty()
    }

    /// OwnerDraw__CancelIMEComposition `0x00777E00`.
    pub(crate) fn cancel(&mut self) {
        self.composition.clear();
        self.cursor = 0;
    }

    #[cfg(target_os = "android")]
    pub(crate) fn clear_android(&mut self) -> bool {
        let was_editing = self.android_target.take().is_some();
        self.android_text.clear();
        self.android_reseed = 0;
        self.android_synced = false;
        self.android_secret = None;
        was_editing
    }

    #[cfg(target_os = "android")]
    pub(crate) fn update_android_secret(&mut self, secret: bool) -> bool {
        if self.android_secret != Some(secret) {
            self.android_secret = Some(secret);
            true
        } else {
            false
        }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn android_target(&self) -> Option<ImeTarget> {
        self.android_target
    }

    #[cfg(target_os = "android")]
    pub(crate) fn start_android_seed(&mut self, focused: ImeTarget, text: String) {
        self.android_text = text;
        self.android_target = Some(focused);
        self.android_reseed = 8;
        self.android_synced = false;
    }

    #[cfg(target_os = "android")]
    pub(crate) fn android_synced(&self) -> bool {
        self.android_synced
    }

    #[cfg(target_os = "android")]
    pub(crate) fn android_text(&self) -> &str {
        &self.android_text
    }

    #[cfg(target_os = "android")]
    pub(crate) fn set_android_text(&mut self, text: String) {
        self.android_text = text;
    }

    #[cfg(target_os = "android")]
    pub(crate) fn set_android_synced(&mut self, synced: bool) {
        self.android_synced = synced;
    }

    #[cfg(target_os = "android")]
    pub(crate) fn take_android_reseed(&mut self) -> bool {
        if self.android_reseed > 0 {
            self.android_reseed -= 1;
            true
        } else {
            false
        }
    }
}
