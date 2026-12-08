//! Library test fixtures of the rules crate, which the engine and the client
//! re-export: the checkout's fixture files (`util::test_fixture`) and the
//! helpers that need the rules.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError};

pub use crate::util::test_fixture::*;

/// Serialize declared section/key string inputs into the production INI parser.
/// This does not tokenize values or resolve any referenced rule/catalog names.
pub fn ini_sections(sections: &serde_json::Value) -> crate::rules::ini_parser::IniFile {
    let mut text = String::new();
    for (name, entries) in sections
        .as_object()
        .expect("fixture sections are an object")
    {
        text.push_str(&format!("[{name}]\n"));
        for (key, value) in entries.as_object().expect("fixture section is an object") {
            text.push_str(&format!(
                "{key}={}\n",
                value.as_str().expect("fixture INI values are strings")
            ));
        }
    }
    crate::rules::ini_parser::IniFile::from_str(&text)
}

/// A copy of the value `load` returns for `key`, built once per test process.
///
/// For fixture values that depend only on `key` and on inputs that do not
/// change while tests run (the checkout's files, `ini/`, `RA2_DIR`), so every
/// later build would make the same value. Concurrent first callers wait for
/// one build; a build that panics is retried. A value built while the thread
/// reads Rules the Ares way (`rules::ares_switch::ares_way`) is kept apart
/// from the stock-way one.
pub fn once_per_process<K, T>(key: K, load: impl FnOnce() -> Option<T>) -> Option<T>
where
    K: Ord + Send + 'static,
    T: Clone + Send + Sync + 'static,
{
    use std::any::{Any, TypeId};
    use std::sync::Arc;

    type Slots = BTreeMap<TypeId, Box<dyn Any + Send>>;
    static SLOTS: Mutex<Slots> = Mutex::new(BTreeMap::new());
    let slot = {
        let mut slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let by_key = slots
            .entry(TypeId::of::<(K, T)>())
            .or_insert_with(|| Box::new(BTreeMap::<(K, bool), Arc<OnceLock<Option<T>>>>::new()))
            .downcast_mut::<BTreeMap<(K, bool), Arc<OnceLock<Option<T>>>>>()
            .expect("slot map type follows its TypeId");
        let ares_way = crate::rules::ares_switch::ares_way();
        Arc::clone(by_key.entry((key, ares_way)).or_default())
    };
    slot.get_or_init(load).clone()
}
