//! Connected archive/cache lifecycle checks. Native selection and retirement
//! goldens live in tools/rules_oracle/ares_side_sidebar.json; fixture MIX bytes
//! are synthetic and exercise the production mount and CRC-cache owners.

use super::AssetManager;
use super::test_support::TestDirectory;
use std::sync::Arc;

#[test]
fn ares_sidebar_failure_preserves_native_partial_mount_and_save_candidate_rollback() {
    let dir = TestDirectory::new("ares-sidebar-failure");
    dir.write_mix("sidec03.mix", "SIDEBAR.PAL", b"third");
    dir.write_mix("sidec05md.mix", "SIDEBAR.PAL", b"partial-md");
    let mut assets = AssetManager::from_loose_root_for_test(dir.path());
    assert!(assets.activate_sidebar_archives(3).unwrap());
    let prior = assets.load_file_from_mix("SIDEBAR.PAL").unwrap();
    assert!(!assets.activate_sidebar_archives(0).unwrap());
    assert_eq!(assets.active_sidebar_archives, ["sidec03.mix"]);
    let rejected: Result<(), ()> = assets.prepare_saved_load(|candidate| {
        assert!(!candidate.activate_sidebar_archives(5).unwrap());
        assert_eq!(candidate.active_sidebar_archives, ["sidec05md.mix"]);
        assert!(Arc::ptr_eq(
            &prior.bytes,
            &candidate.load_file_from_mix("SIDEBAR.PAL").unwrap().bytes
        ));
        Err(())
    });
    assert!(rejected.is_err());
    assert_eq!(assets.active_sidebar_archives, ["sidec03.mix"]);
    assert!(Arc::ptr_eq(
        &prior.bytes,
        &assets.load_file_from_mix("SIDEBAR.PAL").unwrap().bytes
    ));
    // Outside the explicit save transaction, failure is not rolled back.
    assert!(!assets.activate_sidebar_archives(5).unwrap());
    assert_eq!(assets.active_sidebar_archives, ["sidec05md.mix"]);
}

#[test]
fn ares_sidebar_signed_selector_preserves_native_int_min_wraparound() {
    let dir = TestDirectory::new("ares-sidebar-signed");
    let corpus = crate::test_fixture::json("tools/rules_oracle/ares_side_sidebar.json");
    let row = corpus["selector"]["rows"]
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert_eq!(
        row["input"]["mix_file_index"].as_i64(),
        Some(i64::from(i32::MIN))
    );
    dir.write_mix(
        row["selection"]["mix_name"].as_str().unwrap(),
        "SIDEBAR.PAL",
        b"wrapped",
    );
    let mut assets = AssetManager::from_loose_root_for_test(dir.path());
    assert!(assets.activate_sidebar_archives(i32::MIN).unwrap());
    assert_eq!(
        &*assets.load_file_from_mix("SIDEBAR.PAL").unwrap().bytes,
        b"wrapped"
    );
    assert!(!assets.activate_sidebar_archives(-1).unwrap());
}
