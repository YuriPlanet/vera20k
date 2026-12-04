//! The screen-space edit snapshot shared by Android Autofill and the IME.
//!
//! The game draws its own edit boxes, so both the Autofill virtual structure
//! and a future IME cursor anchor need the same geometry: a stable id, screen
//! rectangle, text, caret, focus and the semantic hint. Keep that data here in
//! one owner; `android_autofill` publishes it and the IME anchor can later
//! consume the same snapshot without a second field walk.

pub const HINT_USERNAME: &str = "username";
pub const HINT_NEW_USERNAME: &str = "newUsername";
pub const HINT_PASSWORD: &str = "password";
pub const HINT_NEW_PASSWORD: &str = "newPassword";
pub const HINT_EMAIL: &str = "emailAddress";

/// Android `InputType` values the virtual fields use.
pub const INPUT_TEXT: i32 = 0x0000_0001;
pub const INPUT_NUMBER: i32 = 0x0000_0002;
pub const INPUT_EMAIL: i32 = 0x0000_0021;
pub const INPUT_PASSWORD: i32 = 0x0000_0081;

/// A field rectangle in window/screen pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EditableRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// One editable field as the platform sees it.
#[derive(Clone, Debug, Default)]
pub struct EditableField {
    pub id: i32,
    pub rect: EditableRect,
    pub hint: &'static str,
    pub input_type: i32,
    pub text: String,
    /// Caret in UTF-16 units, matching Android's selection offsets.
    pub caret: usize,
    /// Open composition in UTF-16 units, when the IME owns one.
    pub composing: Option<(usize, usize)>,
    pub visible: bool,
    /// Whether Autofill sees this field; the IME snapshot keeps it regardless.
    pub autofill: bool,
    pub focused: bool,
}

/// The fields of the dialog that currently owns text input.
#[derive(Clone, Debug, Default)]
pub struct EditableSnapshot {
    pub fields: Vec<EditableField>,
    pub focused: i32,
}

impl EditableSnapshot {
    pub fn empty() -> Self {
        Self {
            fields: Vec::new(),
            focused: -1,
        }
    }
}
