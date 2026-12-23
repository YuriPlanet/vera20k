//! Kratos DamageText rule reader tests (`Ext/TechnoType/DamageTextData.h`,
//! `Ext/Common/PrintTextData.h`).

use super::kratos_damage_text::{
    KratosDamageTextGlobals, PrintTextData, ShpDrawStyle, is_loadable_shp,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

#[test]
fn defaults_match_kratos_print_and_damage_entities() {
    let data = super::kratos_damage_text::DamageTextData::default();
    assert!(!data.hidden);
    let damage = &data.damage;
    assert!(damage.detail);
    assert_eq!(damage.rate, 0);
    assert_eq!(damage.x_offset, [-15, 15]);
    assert_eq!(damage.y_offset, [-12, 12]);
    assert_eq!(damage.roll_speed, 1);
    assert_eq!(damage.duration, 75);
    assert_eq!(damage.print.color, [252, 0, 0]);
    assert_eq!(damage.print.zero_frame_index, 30);
    assert_eq!(damage.print.hit_index, 1);
    assert_eq!(damage.print.miss_index, 2);
    assert_eq!(damage.print.crit_index, 3);
    assert_eq!(damage.print.glancing_index, 4);
    assert_eq!(damage.print.block_index, 5);
    assert_eq!(damage.print.shp, "pipsnum.shp");
    assert_eq!(damage.print.hit_shp, "pipstext.shp");
    assert_eq!(damage.print.shadow_offset, [1, 1]);
    assert_eq!(damage.print.shadow_color, [82, 85, 82]);
    assert_eq!(damage.print.image_size, [5, 8]);
    assert_eq!(damage.print.shp_draw_style, ShpDrawStyle::Number);
    let repair = &data.repair;
    assert_eq!(repair.print.color, [0, 252, 0]);
    assert_eq!(repair.print.zero_frame_index, 0);
    assert_eq!(repair.print.hit_index, 0);
}

#[test]
fn warhead_reads_global_infdeath_and_local_layers_in_order() {
    let ini = IniFile::from_str(
        "[General]\nKratos=yes\n\
         [AudioVisual]\n\
         DamageText.Color=1,2,3\n\
         DamageText.ShadowColor=4,5,6\n\
         DamageText.Damage.Color=7,8,9\n\
         DamageText.Repair.Color=10,11,12\n\
         DamageText.4.Color=20,21,22\n\
         DamageText.4.Damage.Color=30,31,32\n\
         DamageText.4.YOffset=-5,5\n\
         DamageText.4.SHP=CUSTOM.SHP\n\
         [Warheads]\n0=FIRE\n1=HE\n\
         [FIRE]\nInfDeath=4\nVerses=100%\n\
         DamageText.Detail=no\n\
         DamageText.Repair.Detail=yes\n\
         DamageText.Rate=12\n\
         DamageText.Damage.Color=40,41,42\n\
         DamageText.Damage.ZeroFrameIndex=50\n\
         DamageText.UseSHP=yes\n\
         DamageText.Damage.SHP=FIRE.SHP\n\
         [HE]\nInfDeath=0\nVerses=100%\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("rules parse");
    assert!(rules.kratos());
    assert!(!rules.kratos_damage_text_disabled());
    let fire = rules.warhead("FIRE").expect("fire warhead");
    let data = fire.kratos_damage_text();
    assert!(!data.hidden);
    assert!(!data.damage.detail);
    assert!(
        data.repair.detail,
        "Repair.Detail overrides the generic Detail"
    );
    assert_eq!(data.damage.rate, 12);
    // Generic AudioVisual -> InfDeath 4 -> warhead Damage.* override.
    assert_eq!(data.damage.print.color, [40, 41, 42]);
    assert_eq!(data.damage.print.shadow_color, [4, 5, 6]);
    assert_eq!(data.damage.y_offset, [-5, 5]);
    assert_eq!(data.damage.print.zero_frame_index, 50);
    assert!(data.damage.print.use_shp);
    assert_eq!(data.damage.print.shp, "fire.shp");
    // Repair keeps the InfDeath layer, not the Damage.* override.
    assert_eq!(data.repair.print.color, [20, 21, 22]);
    assert_eq!(data.repair.print.shp, "custom.shp");
    assert_eq!(data.damage.print.hit_shp, "pipstext.shp");

    let he = rules.warhead("HE").expect("he warhead");
    let he_data = he.kratos_damage_text();
    assert_eq!(he_data.damage.print.color, [7, 8, 9]);
    assert_eq!(he_data.repair.print.color, [10, 11, 12]);
}

#[test]
fn damage_text_zero_group_hidden_is_the_global_kill_switch() {
    let ini = IniFile::from_str(
        "[AudioVisual]\n\
         DamageText.0.Hidden=yes\n\
         [Warheads]\n0=HE\n\
         [HE]\nVerses=100%\n\
         DamageText.Hidden=no\n",
    );
    let globals = KratosDamageTextGlobals::from_ini(&ini);
    // Awake reads AudioVisual with InfDeath=0; the warhead section's own
    // Hidden=no does not re-enable a disabled feature.
    assert!(globals.disabled());

    let ini = IniFile::from_str(
        "[General]\nKratos=yes\n\
         [AudioVisual]\nDamageText.0.Hidden=yes\n\
         [Warheads]\n0=HE\n\
         [HE]\nVerses=100%\nDamageText.Hidden=no\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("rules parse");
    assert!(rules.kratos_damage_text_disabled());
}

#[test]
fn custom_damage_text_changes_the_rules_digest_only_when_authored() {
    let build = |audio_visual: &str| {
        let ini = IniFile::from_str(&format!(
            "[General]\nKratos=yes\n[Warheads]\n0=HE\n[HE]\nVerses=100%\n[AudioVisual]\n{audio_visual}"
        ));
        RuleSet::from_ini(&ini).expect("rules parse")
    };
    let stock_rules = build("");
    let stock_source = stock_rules.source_ini_hash();
    let digest = |audio_visual: &str| {
        let mut rules = build(audio_visual);
        rules.source_ini_hash = stock_source;
        rules.simulation_config_hash()
    };
    let stock = stock_rules.simulation_config_hash();
    {
        let rules = build("DamageText.Hidden=no\n");
        assert_eq!(
            rules.kratos_damage_text_default(),
            &super::kratos_damage_text::DamageTextData::default()
        );
        assert_eq!(
            rules.warhead("HE").unwrap().kratos_damage_text(),
            &super::kratos_damage_text::DamageTextData::default()
        );
    }
    assert_eq!(stock, digest("DamageText.Hidden=no\n"));
    assert_ne!(stock, digest("DamageText.Color=1,2,3\n"));
    assert_ne!(stock, digest("DamageText.0.Hidden=yes\n"));
}

#[test]
fn print_text_normalises_shp_names_and_collects_only_used_files() {
    assert!(!is_loadable_shp(""));
    assert!(!is_loadable_shp("none"));
    assert!(!is_loadable_shp("<NONE>"));
    assert!(is_loadable_shp("PIPS2.SHP"));

    let ini = IniFile::from_str(
        "[AudioVisual]\n\
         DamageText.UseSHP=yes\n\
         DamageText.Damage.SHP=PIPS2.SHP\n\
         DamageText.Damage.HIT.SHP=HitText.SHP\n\
         DamageText.Repair.MISS.SHP=none\n\
         DamageText.Damage.BLOCK.Index=9\n",
    );
    let globals = KratosDamageTextGlobals::from_ini(&ini);
    let warhead = ini.section("AudioVisual").expect("section");
    let data = globals.for_warhead(None, warhead);
    assert_eq!(data.damage.print.shp, "pips2.shp");
    assert_eq!(data.damage.print.hit_shp, "hittext.shp");
    assert_eq!(data.repair.print.miss_shp, "none");
    assert_eq!(data.damage.print.block_index, 9);
    let mut names = Vec::new();
    data.referenced_shp_names(&mut names);
    assert_eq!(
        names,
        vec!["pips2.shp", "pipsnum.shp"],
        "numeric labels do not preload unused long-text SHPs"
    );

    let mut no_numbers = data.damage.print.clone();
    no_numbers.no_numbers = true;
    let mut names = Vec::new();
    no_numbers.referenced_shp_names(&mut names);
    assert!(
        names.is_empty(),
        "NoNumbers has no long-text producer yet, so no status SHP is loaded"
    );
    no_numbers.no_numbers = false;
    no_numbers.shp_draw_style = ShpDrawStyle::Text;
    let mut names = Vec::new();
    no_numbers.referenced_shp_names(&mut names);
    assert!(names.is_empty());
}

#[test]
fn awake_uses_audio_visual_infdeath_group_and_generic_last() {
    let ini = IniFile::from_str(
        "[AudioVisual]\n\
         InfDeath=4\n\
         DamageText.4.Hidden=yes\n",
    );
    assert!(KratosDamageTextGlobals::from_ini(&ini).disabled());
    let ini = IniFile::from_str(
        "[AudioVisual]\n\
         InfDeath=4\n\
         DamageText.4.Hidden=yes\n\
         DamageText.0.Hidden=no\n",
    );
    assert!(
        KratosDamageTextGlobals::from_ini(&ini).disabled(),
        "InfDeath selects group 4, not group 0"
    );
    // AudioVisual's own generic pass runs last in DamageTextData::Read.
    let ini = IniFile::from_str(
        "[AudioVisual]\n\
         InfDeath=4\n\
         DamageText.4.Hidden=yes\n\
         DamageText.Hidden=no\n",
    );
    assert!(!KratosDamageTextGlobals::from_ini(&ini).disabled());
}
