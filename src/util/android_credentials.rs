//! Android's system credential provider for the WOL sign-in form.
//!
//! The activity owns the `CredentialManager` calls; this module is the
//! platform-neutral queue the shell reads. Desktop builds install no hooks and
//! answer no results.

use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

/// One answer from the system provider. `error` is set when the request was
/// refused or no provider exists. Cancelling discards its pending answer.
pub struct CredentialResult {
    pub name: Option<String>,
    pub password: Option<String>,
    pub error: Option<String>,
}

/// What the Android crate installs.
pub struct Hooks {
    pub request: fn(i64),
    pub cancel: fn(),
    pub save: fn(&str, &str),
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();
struct CredentialRequest {
    id: i64,
    result: Option<CredentialResult>,
}

impl CredentialRequest {
    fn advance(&mut self) -> i64 {
        self.id = self.id.wrapping_add(1);
        self.result = None;
        self.id
    }

    fn receive(&mut self, id: i64, result: CredentialResult) {
        if self.id == id {
            self.result = Some(result);
        }
    }
}

static REQUEST: Mutex<CredentialRequest> = Mutex::new(CredentialRequest {
    id: 0,
    result: None,
});
/// Hash of the credential last filled by the system provider, so a sign-in
/// using that exact saved credential does not immediately re-prompt to save it.
static LOADED_DIGEST: Mutex<Option<u64>> = Mutex::new(None);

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

fn credential_digest(name: &str, password: &str) -> u64 {
    let mut hasher = Fnv1a::new();
    name.to_ascii_lowercase().hash(&mut hasher);
    password.hash(&mut hasher);
    hasher.finish()
}

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

/// Ask for a saved password. Does nothing on platforms without a provider.
pub fn request() {
    let Some(hooks) = HOOKS.get() else { return };
    let Ok(id) = REQUEST.lock().map(|mut request| request.advance()) else {
        return;
    };
    (hooks.request)(id);
}

/// Cancel any in-flight saved-password request.
pub fn cancel() {
    // Invalidate queued replies before the activity handles its UI-thread cancellation.
    if let Ok(mut request) = REQUEST.lock() {
        request.advance();
    }
    if let Some(hooks) = HOOKS.get() {
        (hooks.cancel)();
    }
}

/// Remember that `(name, password)` was supplied by the system provider.
pub fn note_loaded(name: &str, password: &str) {
    if let Ok(mut digest) = LOADED_DIGEST.lock() {
        *digest = Some(credential_digest(name, password));
    }
}

/// Clear any remembered provider-supplied credential digest.
pub fn clear_loaded() {
    if let Ok(mut digest) = LOADED_DIGEST.lock() {
        *digest = None;
    }
}

/// Offer a successful sign-in to the system provider unless it matches the
/// credential the provider itself just supplied.
pub fn save(name: &str, password: &str) {
    if name.is_empty() || password.is_empty() {
        return;
    }
    let unchanged = LOADED_DIGEST
        .lock()
        .ok()
        .and_then(|mut digest| digest.take())
        .is_some_and(|loaded| loaded == credential_digest(name, password));
    if unchanged {
        return;
    }
    if let Some(hooks) = HOOKS.get() {
        (hooks.save)(name, password);
    }
}

/// Queue an answer from the Android callback.
pub fn push_result(id: i64, name: Option<String>, password: Option<String>, error: Option<String>) {
    if let Ok(mut request) = REQUEST.lock() {
        request.receive(
            id,
            CredentialResult {
                name,
                password,
                error,
            },
        );
    }
}

/// Take the current sign-in form's answer once.
pub fn take() -> Option<CredentialResult> {
    REQUEST.lock().ok()?.result.take()
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    // These two tests use the same provider state across several calls.
    // Keep each sequence intact while the rest of the suite runs in parallel.
    static DIGEST_TEST: Mutex<()> = Mutex::new(());

    #[test]
    fn loaded_digest_suppresses_identical_resave_only() {
        let _guard = DIGEST_TEST.lock().unwrap();
        clear_loaded();
        note_loaded("Tanya", "s3cret-pw");
        let same = LOADED_DIGEST
            .lock()
            .unwrap()
            .is_some_and(|d| d == credential_digest("tanya", "s3cret-pw"));
        let changed = LOADED_DIGEST
            .lock()
            .unwrap()
            .is_some_and(|d| d == credential_digest("Tanya", "new-pw-123"));
        assert!(same);
        assert!(!changed);
        save("Tanya", "s3cret-pw");
        assert_eq!(*LOADED_DIGEST.lock().unwrap(), None);
    }

    #[test]
    fn clear_loaded_and_empty_inputs_behave_safely() {
        let _guard = DIGEST_TEST.lock().unwrap();
        clear_loaded();
        note_loaded("Tanya", "s3cret-pw");
        clear_loaded();
        assert_eq!(*LOADED_DIGEST.lock().unwrap(), None);
        // Empty username or password is a no-op and never panics.
        save("", "s3cret-pw");
        save("Tanya", "");
        cancel();
    }

    #[test]
    fn cancelled_picker_cannot_fill_a_reopened_form() {
        let answer = |name: &str| CredentialResult {
            name: Some(name.into()),
            password: None,
            error: None,
        };
        let mut request = CredentialRequest {
            id: 0,
            result: None,
        };
        let first = request.advance();
        request.receive(first, answer("first"));
        request.advance();
        assert!(request.result.is_none());
        let reopened = request.advance();
        request.receive(reopened, answer("current"));
        request.receive(first, answer("late"));
        assert_eq!(
            request.result.take().unwrap().name.as_deref(),
            Some("current")
        );
        assert!(request.result.is_none());
    }
}
