//! Virtual Autofill fields for the WOL account form.
//!
//! The game draws its own edits, so the Android crate exposes them to the
//! system as `ViewStructure` children through this platform-neutral queue.
//! [`EditableSnapshot`] is the shared owner of the field geometry; a future IME
//! cursor anchor consumes the same snapshot.

use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

use crate::util::android_editable::EditableSnapshot;

pub struct Hooks {
    pub begin: fn(),
    pub add: fn(i32, &str, i32, i32, i32, i32, i32, bool, &str),
    pub end: fn(i32),
    pub commit: fn(),
    pub cancel: fn(),
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();
static BATCHES: Mutex<Vec<Vec<(i32, String)>>> = Mutex::new(Vec::new());
#[derive(Clone, Copy, PartialEq, Eq)]
enum Session {
    Editing(Option<u64>),
    AwaitingAuthentication,
}

impl Session {
    fn publish(&mut self, signature: u64) -> bool {
        let Self::Editing(last) = self else {
            return false;
        };
        if *last == Some(signature) {
            return false;
        }
        *last = Some(signature);
        true
    }

    fn finish(&mut self) -> bool {
        matches!(
            std::mem::replace(self, Self::Editing(None)),
            Self::AwaitingAuthentication
        )
    }
}

static SESSION: Mutex<Session> = Mutex::new(Session::Editing(None));

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn is_editing() -> bool {
    HOOKS.get().is_some()
        && SESSION
            .lock()
            .is_ok_and(|session| matches!(*session, Session::Editing(_)))
}

/// Keep the submitted fields while the login dialog closes and the lobby replies.
pub fn await_authentication() {
    if HOOKS.get().is_some()
        && let Ok(mut session) = SESSION.lock()
    {
        *session = Session::AwaitingAuthentication;
    }
}

struct Fnv1a(u64);

impl Fnv1a {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Fnv1a {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

fn autofill_signature(snapshot: &EditableSnapshot) -> (u64, i32) {
    let focused = snapshot
        .fields
        .iter()
        .find(|field| field.autofill && field.id == snapshot.focused)
        .map_or(-1, |field| field.id);
    let mut hasher = Fnv1a::new();
    focused.hash(&mut hasher);
    for field in &snapshot.fields {
        if !field.autofill {
            continue;
        }
        field.id.hash(&mut hasher);
        field.hint.hash(&mut hasher);
        field.input_type.hash(&mut hasher);
        field.rect.hash(&mut hasher);
        field.text.hash(&mut hasher);
        field.visible.hash(&mut hasher);
        field.focused.hash(&mut hasher);
    }
    (hasher.finish(), focused)
}

/// Replace the virtual field set. Call every frame; the Android side only
/// receives it when the Autofill-visible portion of the snapshot changed.
pub fn sync(snapshot: &EditableSnapshot) {
    let Some(hooks) = HOOKS.get() else {
        return;
    };
    let (signature, focused) = autofill_signature(snapshot);
    if !SESSION
        .lock()
        .is_ok_and(|mut session| session.publish(signature))
    {
        return;
    }
    (hooks.begin)();
    for field in &snapshot.fields {
        if !field.autofill {
            continue;
        }
        (hooks.add)(
            field.id,
            field.hint,
            field.input_type,
            field.rect.left,
            field.rect.top,
            field.rect.width,
            field.rect.height,
            field.visible,
            &field.text,
        );
    }
    (hooks.end)(focused);
}

pub fn commit() {
    if let Some(hooks) = HOOKS.get() {
        if SESSION.lock().is_ok_and(|mut session| session.finish()) {
            (hooks.commit)();
        } else {
            (hooks.cancel)();
        }
    }
}

pub fn cancel() {
    if let Ok(mut session) = SESSION.lock() {
        session.finish();
    }
    if let Ok(mut batches) = BATCHES.lock() {
        batches.clear();
    }
    if let Some(hooks) = HOOKS.get() {
        (hooks.cancel)();
    }
}

/// One atomic Autofill dataset filled by the system into virtual fields.
pub fn push_batch(batch: Vec<(i32, String)>) {
    if batch.is_empty() {
        return;
    }
    if let Ok(mut queue) = BATCHES.lock() {
        queue.push(batch);
    }
}

pub fn take_batches() -> Vec<Vec<(i32, String)>> {
    BATCHES
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use crate::util::android_editable::{
        EditableField, EditableRect, HINT_PASSWORD, INPUT_PASSWORD,
    };

    fn sample_snapshot(
        caret: usize,
        composing: Option<(usize, usize)>,
        text: &str,
    ) -> EditableSnapshot {
        EditableSnapshot {
            fields: vec![EditableField {
                id: 3,
                rect: EditableRect {
                    left: 10,
                    top: 20,
                    width: 200,
                    height: 40,
                },
                hint: HINT_PASSWORD,
                input_type: INPUT_PASSWORD,
                text: text.to_owned(),
                caret,
                composing,
                visible: true,
                autofill: true,
                focused: true,
            }],
            focused: 3,
        }
    }

    #[test]
    fn signature_ignores_caret_and_composition_changes() {
        let (a, fa) = autofill_signature(&sample_snapshot(0, None, "abc"));
        let (b, fb) = autofill_signature(&sample_snapshot(3, Some((0, 3)), "abc"));
        let (c, _) = autofill_signature(&sample_snapshot(3, None, "abcd"));
        assert_eq!((a, fa), (b, fb));
        assert_ne!(a, c);
    }

    #[test]
    fn submitted_fields_survive_the_popup_close_and_empty_connect_backdrop() {
        let (form, _) = autofill_signature(&sample_snapshot(0, None, "typed"));
        let (empty, _) = autofill_signature(&EditableSnapshot::empty());
        let mut session = Session::Editing(None);
        assert!(session.publish(form));
        assert!(!session.publish(form));
        session = Session::AwaitingAuthentication;
        assert!(!session.publish(empty));
        assert!(!session.publish(form));
        assert!(session.finish());
        assert!(!session.finish());
        assert!(session.publish(form));
    }

    #[test]
    fn signature_ignores_non_autofill_fields_and_unfocused_hidden_ids() {
        let mut snap = sample_snapshot(0, None, "secret");
        snap.fields.push(EditableField {
            id: 1,
            rect: EditableRect {
                left: 10,
                top: 0,
                width: 200,
                height: 20,
            },
            hint: "newUsername",
            input_type: 1,
            text: "Alice".into(),
            caret: 0,
            composing: None,
            visible: true,
            autofill: false,
            focused: true,
        });
        snap.focused = 1;
        let (sig1, focused1) = autofill_signature(&snap);
        assert_eq!(focused1, -1);

        snap.fields[1].text = "Bob".into();
        let (sig2, focused2) = autofill_signature(&snap);
        assert_eq!(focused2, -1);
        assert_eq!(sig1, sig2);
    }

    #[test]
    fn batches_preserve_dataset_boundaries() {
        let _ = take_batches();
        push_batch(vec![]);
        push_batch(vec![(2, "acct".into()), (3, "secret".into())]);
        push_batch(vec![(2, "a@b.com".into())]);
        let batches = take_batches();
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0], vec![(2, "acct".into()), (3, "secret".into())]);
        assert_eq!(batches[1], vec![(2, "a@b.com".into())]);
        assert!(take_batches().is_empty());
    }
}
