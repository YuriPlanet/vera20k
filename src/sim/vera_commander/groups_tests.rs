use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::StringInterner;
use crate::sim::vera_commander::view::{Remembered, Seen};

const RULES: &str = "\
[VehicleTypes]
0=MTNK
[BuildingTypes]
0=GAREFN
[MTNK]
Strength=300
Cost=700
Speed=7
Primary=105mm
Armor=heavy
[GAREFN]
Strength=900
Cost=2000
Refinery=yes
[105mm]
Damage=65
ROF=65
Range=5.75
Warhead=AP
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

fn setup() -> (StringInterner, Profiles) {
    let rules = RuleSet::from_ini(&IniFile::from_str(RULES)).unwrap();
    let mut interner = StringInterner::new();
    for name in ["MTNK", "GAREFN"] {
        interner.intern(name);
    }
    let profiles = Profiles::new(&interner, &rules);
    (interner, profiles)
}

fn view(frame: u32, own: Vec<Own>, seen: Vec<Seen>) -> View {
    View {
        formation: Default::default(),
        frame,
        owner: InternedId::default(),
        enemies: Vec::new(),
        own,
        allies: Vec::new(),
        seen,
        base_center: (10, 10),
        starts: Vec::new(),
        map_size: (200, 200),
        tech: Vec::new(),
        neutral_garrisons: Vec::new(),
        huts: Vec::new(),
    }
}

fn tank(interner: &StringInterner, id: u64, cell: (u16, u16)) -> Seen {
    Seen {
        id,
        owner: InternedId::default(),
        type_id: interner.get("MTNK").unwrap(),
        kind: Kind::Vehicle,
        cell,
        hp: 300,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    }
}

fn refinery(interner: &StringInterner, id: u64, cell: (u16, u16)) -> Own {
    Own {
        id,
        type_id: interner.get("GAREFN").unwrap(),
        kind: Kind::Building,
        cell,
        hp: 900,
        mission: None,
        in_team: false,
        category: EntityCategory::Structure,
        ammo_full: true,
        airborne: false,
        on_bridge: false,
        passengers: 0,
        cargo: Vec::new(),
        docked: false,
        deployed: false,
        deploy_transitioning: false,
        disguised_as_enemy: false,
        invulnerable: false,
    }
}

#[test]
fn units_standing_together_form_a_group_that_is_followed() {
    let (interner, profiles) = setup();
    let first = track(
        &view(
            0,
            Vec::new(),
            vec![
                tank(&interner, 1, (50, 50)),
                tank(&interner, 2, (53, 50)),
                tank(&interner, 3, (90, 90)),
            ],
        ),
        &profiles,
        &[],
    );
    assert_eq!(first.len(), 2);
    let pair = first.iter().find(|group| group.members == [1, 2]).unwrap();
    assert_eq!(pair.cell, (51, 50));
    assert_eq!(pair.value, 1400);
    assert_eq!(pair.moved(), 0);
    // The pair moves on together; the third goes out of sight.
    let second = track(
        &view(
            150,
            Vec::new(),
            vec![tank(&interner, 1, (45, 48)), tank(&interner, 2, (48, 48))],
        ),
        &profiles,
        &first,
    );
    let pair = second.iter().find(|group| group.members == [1, 2]).unwrap();
    assert_eq!(pair.trail, vec![((51, 50), 0), ((46, 48), 150)]);
    assert_eq!(pair.moved(), 5);
    assert!(pair.closing_on((10, 10)) >= 4);
    // The one out of sight stays where it was seen a while, then is let go.
    let lone = second.iter().find(|group| group.members == [3]).unwrap();
    assert_eq!((lone.cell, lone.seen), ((90, 90), 0));
    let later = track(&view(1000, Vec::new(), Vec::new()), &profiles, &second);
    assert!(later.iter().all(|group| group.members != [3]));
    // A unit seen again in another group is not counted twice.
    let again = track(
        &view(
            300,
            Vec::new(),
            vec![tank(&interner, 3, (46, 48)), tank(&interner, 1, (45, 48))],
        ),
        &profiles,
        &second,
    );
    assert_eq!(
        again
            .iter()
            .filter(|group| group.members.contains(&3))
            .count(),
        1
    );
}

#[test]
fn a_group_closing_on_a_refinery_is_met_on_its_way() {
    let (interner, profiles) = setup();
    let own = vec![refinery(&interner, 100, (30, 30))];
    let before = track(
        &view(
            0,
            own.clone(),
            vec![tank(&interner, 1, (60, 30)), tank(&interner, 2, (60, 33))],
        ),
        &profiles,
        &[],
    );
    let now = view(
        150,
        own.clone(),
        vec![tank(&interner, 1, (54, 30)), tank(&interner, 2, (54, 33))],
    );
    let groups = track(&now, &profiles, &before);
    let coming = approaching(&now, &groups, &[], None);
    assert_eq!(coming.len(), 1);
    assert_eq!(coming[0].asset.1, (30, 30));
    // Halfway, but at most MEET_OUT cells out from the refinery.
    assert_eq!(
        coming[0].meet,
        toward((30, 30), groups[coming[0].group].cell, MEET_OUT)
    );
    // A group it skips (a raid) is no approach.
    assert!(approaching(&now, &groups, &[coming[0].group], None).is_empty());
    // A group going away is none either.
    let back = view(
        300,
        own,
        vec![tank(&interner, 1, (62, 30)), tank(&interner, 2, (62, 33))],
    );
    let groups = track(&back, &profiles, &groups);
    assert!(approaching(&back, &groups, &[], None).is_empty());
}

#[test]
fn an_army_seen_far_from_the_target_counts_as_away() {
    let (interner, profiles) = setup();
    let seen = vec![
        tank(&interner, 1, (100, 100)),
        tank(&interner, 2, (102, 100)),
    ];
    let groups = track(&view(60, Vec::new(), seen), &profiles, &[]);
    let mut memory = Memory::default();
    for (id, cell, at) in [(1, (100, 100), 60), (2, (102, 100), 60), (3, (24, 24), 0)] {
        memory.objects.insert(
            id,
            Remembered {
                owner: InternedId::default(),
                type_id: interner.get("MTNK").unwrap(),
                cell,
                hp: 300,
                seen: at,
                building: false,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }
    // The pair stands far from the target, farther than the attack: away.
    let (there, away) = split_army(&memory, &profiles, &groups, 60, (25, 25), (40, 40));
    assert_eq!((there.value, away.value), (700, 1400));
    // Near the target, or seen no more, it counts in full.
    let (there, away) = split_army(&memory, &profiles, &groups, 60, (95, 95), (40, 40));
    assert_eq!((there.value, away.value), (2100, 0));
    let (there, away) = split_army(&memory, &profiles, &groups, 90, (25, 25), (40, 40));
    assert_eq!((there.value, away.value), (2100, 0));
}

#[test]
fn a_hunt_keeps_off_where_one_was_called_off_lately() {
    // A hunt met the enemy at (60, 60) at frame 1000.
    let fails = [((60, 60), 1000)];
    // Prey near that place, or a way past it, is shunned a while.
    assert!(shunned(&fails, 1200, (10, 10), (70, 65)));
    assert!(shunned(&fails, 1200, (10, 10), (110, 110)));
    // Prey elsewhere, by a way far from it, is not.
    assert!(!shunned(&fails, 1200, (10, 10), (10, 100)));
    // Once the while is over, the place is open again.
    assert!(!shunned(
        &fails,
        1000 + HUNT_SHUN_FRAMES + 1,
        (10, 10),
        (70, 65)
    ));
}

#[test]
fn grouping_matches_complete_pairwise_links_across_rows_and_stacks() {
    let (interner, profiles) = setup();
    let high = u16::MAX;
    let mut sites = vec![
        (0, 0),
        (high, high),
        (high - 6, high),
        (32, 7),
        (27, 6),
        (0, 0),
        (7, 0),
        (12, 2),
    ];
    for n in 0..220u16 {
        sites.push(((n * 27 + n % 7) % 97, (n * 19 + n % 11) % 95));
    }
    let units = sites
        .iter()
        .enumerate()
        .map(|(i, &cell)| tank(&interner, (sites.len() - i) as u64, cell))
        .collect();
    let now = track(&view(5, Vec::new(), units), &profiles, &[]);
    let mut expected = Vec::new();
    let mut used = vec![false; sites.len()];
    for start in 0..sites.len() {
        if used[start] {
            continue;
        }
        let mut members = vec![start];
        used[start] = true;
        let mut cursor = 0;
        while cursor < members.len() {
            let (x, y) = sites[members[cursor]];
            for (j, &(u, v)) in sites.iter().enumerate() {
                if !used[j]
                    && (i64::from(x) - i64::from(u)).pow(2) + (i64::from(y) - i64::from(v)).pow(2)
                        <= 36
                {
                    used[j] = true;
                    members.push(j);
                }
            }
            cursor += 1;
        }
        let mut ids: Vec<_> = members
            .into_iter()
            .map(|i| (sites.len() - i) as u64)
            .collect();
        ids.sort_unstable();
        expected.push(ids);
    }
    assert_eq!(
        now.into_iter().map(|g| g.members).collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn ten_thousand_contacts_form_their_two_separate_armies() {
    let (interner, profiles) = setup();
    let units = (0..10000u16)
        .map(|i| {
            // Half of the units share a cell with another unit. The nearest
            // edges of the two formations are seven cells apart.
            let index = (i % 5000) / 2;
            let cell = ((i / 5000) * 56 + index % 50, index / 50);
            tank(&interner, u64::from(i), cell)
        })
        .collect();
    let groups = track(&view(0, Vec::new(), units), &profiles, &[]);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].members.len(), 5000);
    assert_eq!(groups[1].members.len(), 5000);
}

#[test]
fn split_and_join_follow_the_largest_overlap_then_the_first_trail() {
    let (interner, profiles) = setup();
    let sight = |frame, orders: &[(u64, (u16, u16))]| {
        view(
            frame,
            Vec::new(),
            orders
                .iter()
                .map(|&(id, at)| tank(&interner, id, at))
                .collect(),
        )
    };
    let old = track(
        &sight(
            1,
            &[
                (9, (0, 0)),
                (8, (6, 0)),
                (3, (31, 0)),
                (4, (32, 0)),
                (5, (30, 0)),
            ],
        ),
        &profiles,
        &[],
    );
    // The pair of groups now share one stack. On the other side of a
    // sector boundary, a member of each forms a second, tied group.
    let new = track(
        &sight(
            128,
            &[
                (3, (20, 7)),
                (9, (20, 7)),
                (5, (26, 7)),
                (8, (6, 6)),
                (4, (7, 7)),
            ],
        ),
        &profiles,
        &old,
    );
    assert_eq!(new.len(), 2);
    assert_eq!(new[0].members, [3, 5, 9]);
    assert_eq!(new[0].trail[0], old[1].trail[0]);
    assert_eq!(new[1].members, [4, 8]);
    assert_eq!(new[1].trail[0], old[0].trail[0]);
}

#[test]
fn siege_column_gets_an_earlier_intercept_only_while_closing() {
    let (interner, _) = setup();
    let rules =
        RuleSet::from_ini(&IniFile::from_str(&RULES.replace("Range=5.75", "Range=12"))).unwrap();
    let profiles = Profiles::new(&interner, &rules);
    let own = vec![refinery(&interner, 100, (30, 30))];
    let now = view(150, own, vec![tank(&interner, 1, (70, 30))]);
    let mut group = EnemyGroup {
        members: vec![1],
        cell: (70, 30),
        seen: 150,
        trail: vec![((76, 30), 0)],
        ..Default::default()
    };
    assert!(approaching(&now, std::slice::from_ref(&group), &[], None).is_empty());
    assert!(siege_inbound(&now, &profiles, std::slice::from_ref(&group)));
    assert_eq!(
        approaching(&now, std::slice::from_ref(&group), &[], Some(&profiles))[0].meet,
        (46, 30)
    );
    assert!(!crate::sim::ai_tower_caps::siege_threatens(
        &group,
        151,
        (30, 30)
    ));
    group.trail[0].0 = (64, 30);
    assert!(!siege_inbound(&now, &profiles, &[group]));
}
