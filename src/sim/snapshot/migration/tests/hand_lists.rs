//! The history against the lists that were kept by hand, for every older
//! layout, while both exist.

use std::collections::BTreeSet;

use super::super::writer_lists::{self, previous_layout as hand_kept_layout};
use super::early_hand_lists::early_layout;
use super::*;

type Field = (&'static str, &'static str);

/// Fields added to a struct that older saves lack as a whole. The history says
/// when each joined; the hand-kept lists named one only for the layouts that
/// hold the enclosing field, since the codec never asks about a field inside an
/// absent one.
const INSIDE_AN_ABSENT_FIELD: [(Field, Field); 6] = [
    (
        ("SavedExtModules", "projectiles"),
        ("Simulation", "ext_modules"),
    ),
    (
        ("SavedExtModules", "motions"),
        ("Simulation", "ext_modules"),
    ),
    (
        ("SavedExtModules", "messages"),
        ("Simulation", "ext_modules"),
    ),
    (
        ("SavedExtModules", "automation_allowed"),
        ("Simulation", "ext_modules"),
    ),
    (
        ("ModifierStore", "native_rots"),
        ("Simulation", "ext_modules"),
    ),
    (
        ("NPatchInputs", "setting"),
        ("ProcessedRulesLayers", "npatch_inputs"),
    ),
];

/// Writers that followed the move of the managers to the envelope, and the
/// bunker's air weapon before it. The hand-kept lists had them among the
/// writers that came before both, so their saves were read with the managers
/// on each entity.
const AFTER_THE_MANAGER_STORES: [u32; 5] = [
    0xB868_EF26,
    0xE0D6_64DC,
    0xDCC4_2271,
    0x84E5_8A65,
    0xC63F_75CC,
];

/// The writer that added a mind-control link's threat frame. Its hand-kept
/// list was the previous writer's, which still names that field.
const MIND_CONTROL_THREAT_FRAME: (u32, Field) =
    (0x9D4F_5675, ("MindControlLink", "controlled_threat_frame"));

/// What the three column writers lack and their hand-kept lists did not name:
/// fields and orders that joined the saves after those lists were written.
const UNLISTED_FOR_THE_COLUMN_WRITERS: [Field; 14] = [
    ("AnimObject", "phobos_attached_position"),
    ("AnimObject", "phobos_firepower_mult"),
    ("TerrainAnimationState", "animation_length"),
    ("TerrainAnimationState", "has_damaged_frames"),
    ("TerrainObjectState", "crumbling"),
    ("TerrainObjectState", "passable"),
    ("TerrainObjectType", "can_be_built_on"),
    ("TerrainObjectType", "crumbling_sound"),
    ("TerrainObjectType", "has_crumbling_frames"),
    ("TerrainObjectType", "is_passable"),
    ("TerrainTypeReadState", "can_be_built_on"),
    ("TerrainTypeReadState", "has_crumbling_frames"),
    ("TerrainTypeReadState", "is_passable"),
    ("TerrainTypeReadState", "phobos_terrain_ext"),
];
const UNLISTED_ORDERS_FOR_THE_COLUMN_WRITERS: [Field; 6] = [
    ("SavedCameoId", "ClassifiedObject"),
    ("Command", "CameoAtFactory"),
    ("OrderCommand", "PlanWaypoint"),
    ("OrderCommand", "PlanConnectCell"),
    ("OrderCommand", "PlanConnectObject"),
    ("OrderCommand", "PlanCommit"),
];

const ONE_F64: &[u8] = &1.0_f64.to_le_bytes();

/// One layout's lists in a form two sources can be compared in.
#[derive(Debug, PartialEq)]
struct Lacks {
    fields: BTreeSet<Field>,
    /// The bytes an absent field reads, where they are not zero.
    fills: BTreeSet<(Field, &'static [u8])>,
    variants: Vec<Field>,
    managers_on_each_entity: bool,
}

fn named(lists: &[&'static [(&'static str, &'static [&'static str])]]) -> BTreeSet<Field> {
    lists
        .iter()
        .copied()
        .flatten()
        .flat_map(|&(owner, fields)| fields.iter().map(move |&field| (owner, field)))
        .collect()
}

fn filled(
    fields: &BTreeSet<Field>,
    fills: &'static [(&'static str, &'static str, &'static [u8])],
) -> BTreeSet<(Field, &'static [u8])> {
    fills
        .iter()
        .map(|&(owner, field, bytes)| ((owner, field), bytes))
        .filter(|(field, bytes)| fields.contains(field) && bytes.iter().any(|&byte| byte != 0))
        .collect()
}

fn derived(layout: u32) -> Lacks {
    let lacking = lacking(layout).expect("an older layout in the history");
    let fields = named(&[lacking.absent_fields]);
    Lacks {
        fills: filled(&fields, lacking.absent_fills),
        fields,
        variants: lacking.absent_variants.to_vec(),
        managers_on_each_entity: lacking.uses_legacy_entity_manager_caches(),
    }
}

/// The hand-kept lists for `layout`, and whether they stand as they were kept.
fn kept_by_hand(layout: u32) -> (Lacks, bool) {
    let early = early_layout(layout);
    let is_early = early.is_some();
    let save_codec::PreviousLayout {
        absent_fields,
        common_absent_fields,
        always_absent_fields,
        absent_fills,
        removed_fields,
        absent_variants,
    } = early
        .or_else(|| hand_kept_layout(layout))
        .expect("a hand-kept list for every older layout");
    let mut fields = named(&[absent_fields, common_absent_fields, always_absent_fields]);
    let mut variants = absent_variants.to_vec();
    let mut managers_on_each_entity = !removed_fields.is_empty();
    let mut as_kept = true;
    for (inside, absent) in INSIDE_AN_ABSENT_FIELD {
        if fields.contains(&absent) {
            fields.insert(inside);
        }
    }
    let mut fills = filled(&fields, absent_fills);
    if AFTER_THE_MANAGER_STORES.contains(&layout) {
        assert!(managers_on_each_entity, "{layout:#010X}");
        managers_on_each_entity = false;
        variants.retain(|&variant| variant != ("WeaponSlot", "BunkerAir"));
        as_kept = false;
    }
    if layout == MIND_CONTROL_THREAT_FRAME.0 {
        assert!(fields.remove(&MIND_CONTROL_THREAT_FRAME.1));
        as_kept = false;
    }
    if is_early {
        for field in UNLISTED_FOR_THE_COLUMN_WRITERS {
            assert!(fields.insert(field), "{layout:#010X} {field:?}");
        }
        fills.insert((("AnimObject", "phobos_firepower_mult"), ONE_F64));
        variants.extend(UNLISTED_ORDERS_FOR_THE_COLUMN_WRITERS);
        as_kept = false;
    }
    (
        Lacks {
            fields,
            fills,
            variants,
            managers_on_each_entity,
        },
        as_kept,
    )
}

/// Every older layout's derived lists equal its hand-kept ones, but for the
/// nine layouts whose hand-kept lists disagreed with the history as recorded
/// above.
#[test]
fn the_history_gives_what_the_hand_kept_lists_gave() {
    assert_eq!(writer_lists::KRATOS_AIRCRAFT_ATTITUDE, CURRENT);
    let mut compared = 0;
    let mut equal_as_kept = 0;
    let mut differing = Vec::new();
    for layout in layouts().filter(|&layout| layout != CURRENT) {
        let (kept, as_kept) = kept_by_hand(layout);
        let derived = derived(layout);
        compared += 1;
        equal_as_kept += usize::from(as_kept && derived == kept);
        if derived != kept {
            let only = |ours: &BTreeSet<Field>, theirs: &BTreeSet<Field>| {
                ours.difference(theirs).copied().collect::<Vec<_>>()
            };
            differing.push(format!(
                "{layout:#010X}: only derived {:?}, only by hand {:?}, fills {:?} / {:?}, \
                 variants {:?} / {:?}, managers on each entity {} / {}",
                only(&derived.fields, &kept.fields),
                only(&kept.fields, &derived.fields),
                derived.fills.difference(&kept.fills).collect::<Vec<_>>(),
                kept.fills.difference(&derived.fills).collect::<Vec<_>>(),
                derived.variants,
                kept.variants,
                derived.managers_on_each_entity,
                kept.managers_on_each_entity,
            ));
        }
    }
    assert!(differing.is_empty(), "{}", differing.join("\n"));
    assert_eq!((compared, equal_as_kept), (110, 101));
}
