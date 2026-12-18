use std::collections::BTreeSet;
use std::hash::Hash;

use super::{DigestPart, LATER_PARTS, PartHasher};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn fold_one(_: &RuleSet, hasher: &mut PartHasher<'_>) {
    1_u8.hash(hasher);
}

fn fold_nothing(_: &RuleSet, _: &mut PartHasher<'_>) {}

const OLDER: u32 = 0x8000_0001;
const NEWER: u32 = 0x8000_0002;

fn part(tag: &'static str, under: u32, fold: fn(&RuleSet, &mut PartHasher<'_>)) -> DigestPart {
    DigestPart {
        tag,
        under,
        keys: &[],
        fold,
    }
}

#[test]
fn the_digest_folds_every_later_part_after_the_inline_ones() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    assert_eq!(
        rules.simulation_config_hash(),
        rules.digest_with(LATER_PARTS)
    );
}

#[test]
fn a_part_that_folds_nothing_keeps_the_digest_and_its_tag_goes_in_with_a_value() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    let none = rules.digest_with(&[]);
    assert_eq!(
        rules.digest_with(&[part("test-nothing-v1", NEWER, fold_nothing)]),
        none
    );
    let one = rules.digest_with(&[part("test-one-v1", NEWER, fold_one)]);
    assert_ne!(one, none);
    assert_ne!(
        rules.digest_with(&[part("test-other-v1", NEWER, fold_one)]),
        one,
        "the tag folds with the value"
    );
}

/// A save may lack only the newest parts, and only those added under its own
/// layout: every part added under an older layout predates every save
/// written in a later one.
#[test]
fn a_save_check_drops_only_the_newest_parts_of_the_save_layout() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    let parts = [
        part("test-older-v1", OLDER, fold_one),
        part("test-newer-v1", NEWER, fold_one),
        part("test-newest-v1", NEWER, fold_one),
    ];
    let kept = |count: usize| rules.digest_with(&parts[..count]);
    let digests: BTreeSet<u64> = (0..=parts.len()).map(kept).collect();
    assert_eq!(digests.len(), parts.len() + 1);
    assert!(rules.matches_without_newest(&parts, NEWER, kept(2)));
    assert!(rules.matches_without_newest(&parts, NEWER, kept(1)));
    assert!(!rules.matches_without_newest(&parts, NEWER, kept(0)));
    assert!(!rules.matches_without_newest(&parts, NEWER, kept(2) ^ 1));
    assert!(!rules.matches_without_newest(&parts, OLDER, kept(2)));
    assert!(!rules.matches_without_newest(&parts, OLDER, kept(1)));
    // The whole digest is the caller's own comparison.
    assert!(!rules.matches_without_newest(&parts, NEWER, kept(3)));
}

#[test]
fn later_part_tags_are_unique_and_versioned() {
    let mut tags = BTreeSet::new();
    for part in LATER_PARTS {
        let version = part.tag.rsplit_once("-v").map(|(_, version)| version);
        assert!(
            version.is_some_and(|version| version.parse::<u32>().is_ok()),
            "{}: a part's tag ends in its version, such as `-v1`",
            part.tag
        );
        assert!(tags.insert(part.tag), "{}: two parts share a tag", part.tag);
    }
}
