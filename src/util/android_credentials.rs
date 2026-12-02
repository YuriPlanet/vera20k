//! Android's system credential provider for the WOL sign-in form.
//!
//! The activity owns the `CredentialManager` calls; this module is the
//! platform-neutral queue the shell reads. Desktop builds install no hooks and
//! answer no results.

use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

/// One answer from the system provider. `error` is set when the request was
/// refused or no provider exists; a cancelled request has both fields empty.
pub struct CredentialResult {
    pub name: Option<String>,
    pub password: Option<String>,
    pub error: Option<String>,
}

/// What the Android crate installs.
pub struct Hooks {
    pub request: fn(),
    pub cancel: fn(),
    pub save: fn(&str, &str),
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();
static RESULTS: Mutex<Vec<CredentialResult>> = Mutex::new(Vec::new());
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
    if let Some(hooks) = HOOKS.get() {
        (hooks.request)();
    }
}

/// Cancel any in-flight saved-password request.
pub fn cancel() {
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
pub fn push_result(name: Option<String>, password: Option<String>, error: Option<String>) {
    if let Ok(mut queue) = RESULTS.lock() {
        queue.push(CredentialResult {
            name,
            password,
            error,
        });
    }
}

/// Take the answers received since the last call.
pub fn take() -> Vec<CredentialResult> {
    RESULTS
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn loaded_digest_suppresses_identical_resave_only() {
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
    fn push_and_take_drain_queue() {
        let _ = take();
        push_result(Some("Tanya".into()), Some("s3cret-pw".into()), None);
        push_result(None, None, Some("cancelled".into()));
        let results = take();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].name.as_deref(), Some("Tanya"));
        assert_eq!(results[0].password.as_deref(), Some("s3cret-pw"));
        assert_eq!(results[1].error.as_deref(), Some("cancelled"));
        assert!(take().is_empty());
    }
}
