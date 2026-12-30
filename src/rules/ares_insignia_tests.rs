use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;

fn rules(text: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(text))
        .process()
        .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

/// Ares 3.0 TechnoTypeExt (Ares.dll 0x1003E355..0x1003E380, 0x1003E6D5):
/// `Insignia=` sets every rank and `Insignia.<Rank>=` overrides one, each
/// value becoming `<value>.shp` whatever it ends with (0x10040640);
/// `Insignia.ShowEnemy` is unset until authored. RulesExt `[General]
/// EnemyInsignia` defaults to yes (constructor 0x1002A3DF).
#[test]
fn ares_insignia_reads_promotable_shp_names_and_enemy_visibility() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[VehicleTypes]\n0=HERO\n1=MCV\n[InfantryTypes]\n0=SPY\n\
         [HERO]\nInsignia=hero\nInsignia.Elite=herostar\n\
         [MCV]\nInsignia.Veteran=dummy.shp\n\
         [SPY]\nInsignia.Rookie=spyins\nInsignia.ShowEnemy=yes\nInsigniaFrame.Rookie=2\n",
    );
    let insignia = |name| rules.object(name).unwrap().ares_insignia.clone();
    let hero = insignia("HERO");
    assert_eq!(
        hero.images.map(|history| history.last().cloned()),
        [
            Some("hero.shp".to_owned()),
            Some("hero.shp".to_owned()),
            Some("herostar.shp".to_owned()),
        ]
    );
    assert_eq!((hero.frames, hero.show_enemy), ([-1; 3], None));
    assert_eq!(insignia("MCV").images[1], ["dummy.shp.shp"]);
    let spy = insignia("SPY");
    assert_eq!((spy.frames, spy.show_enemy), ([2, -1, -1], Some(true)));
    assert!(rules.ares_enemy_insignia());
    let mo = self::rules("[General]\nEnemyInsignia=no\n");
    assert!(!mo.ares_enemy_insignia());
}

/// Ares's rank leaf only reads this state, so its type keys are read in a
/// stock-way game too. The direct keys stay shared with Phobos and turn
/// neither extension on by themselves; when another Ares key (here
/// `EnemyInsignia=no`) turns Ares on without `ares.mix`, the retained custom
/// rank SHPs are already there for its leaf.
#[test]
fn ares_insignia_keys_are_read_in_both_rules_modes() {
    let text = "[VehicleTypes]\n0=HERO\n[InfantryTypes]\n0=SPY\n\
                [HERO]\nInsignia.Rookie=herostcr\nInsignia.Veteran=herostbr\nInsignia.Elite=herostar\n\
                [SPY]\nInsignia.Elite=spyins\nInsignia.ShowEnemy=yes\n";
    let shared = rules(text);
    assert!(!shared.reads_ares_way());
    assert!(
        !shared.ares(),
        "shared direct insignia keys turn Ares off by themselves"
    );
    let hero = shared
        .object("HERO")
        .expect("hero type")
        .ares_insignia
        .clone();
    assert_eq!(
        hero.images.map(|history| history.last().cloned()),
        [
            Some("herostcr.shp".to_owned()),
            Some("herostbr.shp".to_owned()),
            Some("herostar.shp".to_owned()),
        ]
    );
    let spy = shared
        .object("SPY")
        .expect("spy type")
        .ares_insignia
        .clone();
    assert_eq!(spy.images[2], ["spyins.shp"]);
    assert_eq!(spy.show_enemy, Some(true));

    let key_only = self::rules(&format!("[General]\nEnemyInsignia=no\n{text}"));
    assert!(!key_only.reads_ares_way());
    assert!(
        key_only.ares(),
        "EnemyInsignia=no turns Ares on without ares.mix"
    );
    assert!(
        !key_only.ares_enemy_insignia(),
        "the key that turned Ares on also hides enemy insignia"
    );
    assert!(shared.ares_enemy_insignia(), "an absent key shows them");
    assert_eq!(
        key_only
            .object("HERO")
            .expect("hero type")
            .ares_insignia
            .images[2],
        ["herostar.shp"]
    );
}
