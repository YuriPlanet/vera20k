//! The Behind indicator Anim a Techno retains (`TechnoClass+0x12C`).
//!
//! The link now lives in the `EntityStore` rare-links column
//! (`sim/entity_store/rare_links.rs`); reads and writers go through
//! `EntityStore::rare_links` / `retain_behind_anim` / `take_behind_anim` /
//! `expire_behind_anim`, not through `GameEntity` accessors.
