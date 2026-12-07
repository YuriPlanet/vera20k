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
    pub hold: fn(),
    pub commit: fn(),
    pub cancel: fn(),
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();
struct VirtualField {
    form_id: i32,
    hint: &'static str,
    android_id: i32,
}

struct Session {
    fields: Vec<VirtualField>,
    next_android_id: i32,
    last_signature: Option<u64>,
    submitted: bool,
    batches: Vec<Vec<(i32, String)>>,
}

impl Session {
    const fn new() -> Self {
        Self {
            fields: Vec::new(),
            next_android_id: 1,
            last_signature: None,
            submitted: false,
            batches: Vec::new(),
        }
    }

    fn publish(&mut self, snapshot: &EditableSnapshot, signature: u64) -> Option<Vec<i32>> {
        if self.submitted {
            return None;
        }
        let visible = || {
            snapshot
                .fields
                .iter()
                .filter(|field| field.autofill && field.visible)
        };
        let same_fields = self
            .fields
            .iter()
            .map(|field| (field.form_id, field.hint))
            .eq(visible().map(|field| (field.id, field.hint)));
        if same_fields && self.last_signature == Some(signature) {
            return None;
        }
        if !same_fields {
            // Android can answer after a form switch. Never reuse its IDs for another
            // form, even when both forms have the same username and password rows.
            self.fields.clear();
            self.batches.clear();
            let first = self.next_android_id;
            if let Some(end) = i32::try_from(visible().count())
                .ok()
                .and_then(|n| first.checked_add(n))
            {
                self.fields
                    .extend(
                        visible()
                            .zip(first..end)
                            .map(|(field, android_id)| VirtualField {
                                form_id: field.id,
                                hint: field.hint,
                                android_id,
                            }),
                    );
                self.next_android_id = end;
            }
        }
        self.last_signature = Some(signature);
        Some(self.fields.iter().map(|field| field.android_id).collect())
    }

    fn receive(&mut self, values: Vec<(i32, String)>) {
        if self.submitted || values.is_empty() {
            return;
        }
        let batch: Option<Vec<_>> = values
            .into_iter()
            .map(|(id, text)| {
                self.fields
                    .iter()
                    .find(|field| field.android_id == id)
                    .map(|field| (field.form_id, text))
            })
            .collect();
        if let Some(batch) = batch {
            self.batches.push(batch);
        }
    }

    fn submit(&mut self) {
        self.batches.clear();
        self.submitted = true;
    }

    fn finish(&mut self) -> bool {
        self.last_signature = None;
        self.fields.clear();
        self.batches.clear();
        std::mem::take(&mut self.submitted)
    }
}

static SESSION: Mutex<Session> = Mutex::new(Session::new());

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn is_editing() -> bool {
    HOOKS.get().is_some() && SESSION.lock().is_ok_and(|session| !session.submitted)
}

/// Keep the submitted fields while the login dialog closes and the lobby replies.
pub fn await_authentication() {
    let Some(hooks) = HOOKS.get() else { return };
    if let Ok(mut session) = SESSION.lock() {
        if session.submitted {
            return;
        }
        session.submit();
    }
    (hooks.hold)();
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
    let Some(ids) = SESSION
        .lock()
        .ok()
        .and_then(|mut session| session.publish(snapshot, signature))
    else {
        return;
    };
    (hooks.begin)();
    let mut android_focus = -1;
    for (field, id) in snapshot
        .fields
        .iter()
        .filter(|field| field.autofill && field.visible)
        .zip(ids)
    {
        if field.id == focused {
            android_focus = id;
        }
        (hooks.add)(
            id,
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
    (hooks.end)(android_focus);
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
    if let Some(hooks) = HOOKS.get() {
        (hooks.cancel)();
    }
}

/// One atomic Autofill dataset filled by the system into virtual fields.
pub fn push_batch(batch: Vec<(i32, String)>) {
    if let Ok(mut session) = SESSION.lock() {
        session.receive(batch);
    }
}

pub fn take_batches() -> Vec<Vec<(i32, String)>> {
    SESSION
        .lock()
        .map(|mut session| std::mem::take(&mut session.batches))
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
        let form = sample_snapshot(0, None, "typed");
        let empty = EditableSnapshot::empty();
        let mut session = Session::new();
        assert!(
            session
                .publish(&form, autofill_signature(&form).0)
                .is_some()
        );
        assert!(
            session
                .publish(&form, autofill_signature(&form).0)
                .is_none()
        );
        session.submit();
        assert!(
            session
                .publish(&empty, autofill_signature(&empty).0)
                .is_none()
        );
        assert!(
            session
                .publish(&form, autofill_signature(&form).0)
                .is_none()
        );
        assert!(session.finish());
        assert!(!session.finish());
        assert!(
            session
                .publish(&form, autofill_signature(&form).0)
                .is_some()
        );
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
    fn fills_belong_to_the_form_that_published_the_ids() {
        let mut session = Session::new();
        let mut form = sample_snapshot(0, None, "");
        let first = session.publish(&form, autofill_signature(&form).0).unwrap()[0];
        form.fields[0].text = "edit".into();
        assert_eq!(
            session.publish(&form, autofill_signature(&form).0).unwrap(),
            [first]
        );
        session.receive(vec![(first, "queued".into())]);
        session.finish();
        let second = session.publish(&form, autofill_signature(&form).0).unwrap()[0];
        assert_ne!(first, second);
        session.receive(vec![(second, "mixed".into()), (first, "stale".into())]);
        assert!(session.batches.is_empty());
        session.receive(vec![(second, "current".into())]);
        assert_eq!(session.batches, [vec![(3, "current".to_owned())]]);
        form.fields[0].hint = crate::util::android_editable::HINT_NEW_PASSWORD;
        let changed = session.publish(&form, autofill_signature(&form).0).unwrap()[0];
        assert_ne!(second, changed);
        assert!(session.batches.is_empty());
        session.receive(vec![(second, "late".into())]);
        assert!(session.batches.is_empty());
    }
}
