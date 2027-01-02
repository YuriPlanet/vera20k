//! Phobos transport/passenger rules: type keys, global defaults and the
//! match digest block.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn parse_text(
    general_extra: &str,
    transport_range: &str,
    reload_in_transport: &str,
    ammo_shared: &str,
    ammo_group: &str,
    sync_owner: &str,
) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n{general_extra}\n\
         [InfantryTypes]\n0=GI\n1=PLAIN\n\
         [VehicleTypes]\n0=APC\n\
         [GI]\nStrength=100\nPrimary=Gun\n\
         ReloadInTransport={reload_in_transport}\nOpenTransport.RangeBonus=4\n\
         OpenTransport.DamageMultiplier=1.5\nAmmo.Shared={ammo_shared}\n\
         Ammo.Shared.Group={ammo_group}\n\
         [PLAIN]\nStrength=100\n\
         [APC]\nStrength=500\nOpenTopped=yes\n\
         OpenTopped.RangeBonus={transport_range}\nOpenTopped.DamageMultiplier=2.0\n\
         OpenTopped.WarpDistance=7\nOpenTopped.IgnoreRangefinding=yes\n\
         OpenTopped.AllowFiringIfDeactivated=no\n\
         OpenTopped.AllowFiringIfAttackedByLocomotor=no\n\
         OpenTopped.ShareTransportTarget=no\nOpenTopped.DecloakToFire=yes\n\
         Ammo.Shared=yes\nAmmo.Shared.Group={ammo_group}\n\
         Passengers.SyncOwner={sync_owner}\nPassengers.SyncOwner.RevertOnExit=no\n"
    )))
    .expect("transport passenger rules parse")
}

fn parse(general_extra: &str) -> RuleSet {
    parse_text(general_extra, "3", "yes", "yes", "7", "yes")
}

#[test]
fn transport_and_open_topped_type_keys_parse_with_global_defaults() {
    let rules = parse(
        "OpenTopped.IgnoreRangefinding=no\n\
         OpenTopped.AllowFiringIfDeactivated=yes\n\
         OpenTopped.AllowFiringIfAttackedByLocomotor=yes\n\
         OpenTopped.ShareTransportTarget=yes\nOpenTopped.DecloakToFire=yes\n\
         Passengers.SyncOwner=no\nPassengers.SyncOwner.RevertOnExit=yes\n\
         [CombatDamage]\nOpenToppedRangeBonus=5\nOpenToppedDamageMultiplier=1.25\n\
         OpenTransport.RangeBonus=2\nOpenTransport.DamageMultiplier=1.75",
    );
    assert!(rules.phobos(), "Phobos keys switch the extension on");
    assert_eq!(rules.phobos_globals.open_topped_ignore_rangefinding, false);
    assert_eq!(
        rules.phobos_globals.open_topped_allow_firing_if_deactivated,
        true
    );
    assert_eq!(
        rules
            .phobos_globals
            .open_topped_allow_firing_if_attacked_by_locomotor,
        true
    );
    assert_eq!(
        rules.phobos_globals.open_topped_share_transport_target,
        true
    );
    assert_eq!(
        rules.phobos_globals.open_topped_decloak_to_fire, true,
        "an explicit global key overrides the constructor default"
    );
    assert_eq!(rules.phobos_globals.passengers_sync_owner, false);
    assert_eq!(
        rules.phobos_globals.passengers_sync_owner_revert_on_exit,
        true
    );
    assert_eq!(rules.garrison_rules.open_topped_range_bonus, 5);
    assert_eq!(rules.garrison_rules.open_topped_damage_multiplier, 1.25);
    assert_eq!(rules.garrison_rules.open_transport_range_bonus, 2);
    assert_eq!(rules.garrison_rules.open_transport_damage_multiplier, 1.75);

    let gi = rules.object("GI").unwrap();
    assert_eq!(gi.reload_in_transport(), Some(true));
    assert_eq!(gi.open_transport_range_bonus(), Some(4));
    assert_eq!(gi.open_transport_damage_multiplier(), Some(1.5));
    assert!(gi.ammo_shared());
    assert_eq!(gi.ammo_shared_group(), 7);

    let apc = rules.object("APC").unwrap();
    assert_eq!(apc.open_topped_range_bonus(), Some(3));
    assert_eq!(apc.open_topped_damage_multiplier(), Some(2.0));
    assert_eq!(apc.open_topped_warp_distance(), Some(7));
    assert_eq!(apc.open_topped_ignore_rangefinding(), Some(true));
    assert_eq!(apc.open_topped_allow_firing_if_deactivated(), Some(false));
    assert_eq!(
        apc.open_topped_allow_firing_if_attacked_by_locomotor(),
        Some(false)
    );
    assert_eq!(apc.open_topped_share_transport_target(), Some(false));
    assert_eq!(apc.open_topped_decloak_to_fire(), Some(true));
    assert!(apc.ammo_shared());
    assert_eq!(apc.ammo_shared_group(), 7);
    assert_eq!(apc.passengers_sync_owner(), Some(true));
    assert_eq!(apc.passengers_sync_owner_revert_on_exit(), Some(false));
}

#[test]
fn transport_and_open_topped_defaults_follow_the_constructor_values() {
    let rules = parse("");
    assert_eq!(rules.phobos_globals.open_topped_ignore_rangefinding, false);
    assert_eq!(
        rules.phobos_globals.open_topped_allow_firing_if_deactivated,
        true
    );
    assert_eq!(
        rules
            .phobos_globals
            .open_topped_allow_firing_if_attacked_by_locomotor,
        true
    );
    assert_eq!(
        rules.phobos_globals.open_topped_share_transport_target,
        true
    );
    assert_eq!(
        rules.phobos_globals.open_topped_decloak_to_fire, false,
        "RulesExt constructor initializes DecloakToFire to false"
    );
    assert_eq!(rules.phobos_globals.passengers_sync_owner, false);
    assert_eq!(
        rules.phobos_globals.passengers_sync_owner_revert_on_exit,
        true
    );
    assert_eq!(rules.garrison_rules.open_transport_range_bonus, 0);
    assert_eq!(rules.garrison_rules.open_transport_damage_multiplier, 1.0);

    let plain = rules.object("PLAIN").unwrap();
    assert_eq!(plain.reload_in_transport(), None);
    assert_eq!(plain.open_transport_range_bonus(), None);
    assert_eq!(plain.open_transport_damage_multiplier(), None);
    assert!(!plain.ammo_shared());
    assert_eq!(
        plain.ammo_shared_group(),
        -1,
        "default group is the wildcard"
    );
    assert_eq!(plain.passengers_sync_owner(), None);
    assert_eq!(plain.passengers_sync_owner_revert_on_exit(), None);
    assert_eq!(plain.open_topped_range_bonus(), None);
    assert_eq!(plain.open_topped_warp_distance(), None);
    assert_eq!(plain.open_topped_ignore_rangefinding(), None);
    assert_eq!(plain.open_topped_allow_firing_if_deactivated(), None);
    assert_eq!(
        plain.open_topped_allow_firing_if_attacked_by_locomotor(),
        None
    );
    assert_eq!(plain.open_topped_share_transport_target(), None);
    assert_eq!(plain.open_topped_decloak_to_fire(), None);
}

#[test]
fn open_topped_fire_while_moving_keys_and_defaults_parse() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         OpenTopped.FireWhileMoving=no\n\
         OpenTopped.FireWhileMoving.BasedOnDestination=yes\n\
         OpenTransport.FireWhileMoving=no\n\
         [InfantryTypes]\n0=GI\n[VehicleTypes]\n0=APC\n\
         [GI]\nStrength=100\nOpenTransport.FireWhileMoving=yes\n\
         [APC]\nStrength=500\nOpenTopped=yes\n\
         OpenTopped.FireWhileMoving=yes\n\
         OpenTopped.FireWhileMoving.BasedOnDestination=no\n",
    ))
    .unwrap();
    assert!(!rules.phobos_globals.open_topped_fire_while_moving);
    assert!(
        rules
            .phobos_globals
            .open_topped_fire_while_moving_based_on_destination
    );
    assert!(!rules.phobos_globals.open_transport_fire_while_moving);
    let apc = rules.object("APC").unwrap();
    assert_eq!(apc.open_topped_fire_while_moving(), Some(true));
    assert_eq!(
        apc.open_topped_fire_while_moving_based_on_destination(),
        Some(false)
    );
    assert_eq!(
        rules
            .object("GI")
            .unwrap()
            .open_transport_fire_while_moving(),
        Some(true)
    );
    let defaults = RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).unwrap();
    assert!(defaults.phobos_globals.open_topped_fire_while_moving);
    assert!(
        !defaults
            .phobos_globals
            .open_topped_fire_while_moving_based_on_destination
    );
    assert!(defaults.phobos_globals.open_transport_fire_while_moving);
}

#[test]
fn transport_passenger_keys_enter_the_match_digest_only_with_phobos() {
    let canonical = parse_text("", "3", "yes", "yes", "7", "yes");
    let mut base = canonical.clone();
    base.set_phobos_for_test(false);
    let stock_hash = base.simulation_config_hash();
    let mut with_keys = canonical.clone();
    with_keys.source_ini_hash = 0;
    let phobos_hash = with_keys.simulation_config_hash();
    assert_ne!(
        stock_hash, phobos_hash,
        "transport keys change the match only while Phobos is on"
    );

    let changed = |mutate: &dyn Fn(&mut RuleSet)| {
        let mut rules = with_keys.clone();
        mutate(&mut rules);
        rules.simulation_config_hash() != phobos_hash
    };
    assert!(changed(&|rules| {
        rules.phobos_globals.open_topped_share_transport_target =
            !rules.phobos_globals.open_topped_share_transport_target;
    }));
    assert!(changed(&|rules| {
        rules.garrison_rules.open_transport_range_bonus += 1;
    }));
    assert!(changed(&|rules| {
        rules.garrison_rules.open_transport_damage_multiplier += 1.0;
    }));
    assert!(changed(&|rules| {
        rules.phobos_globals.passengers_sync_owner = true;
    }));

    let variant_changed = |variant: RuleSet| {
        let mut rules = variant;
        rules.source_ini_hash = 0;
        rules.simulation_config_hash() != phobos_hash
    };
    assert!(variant_changed(parse_text(
        "", "9", "yes", "yes", "7", "yes"
    )));
    assert!(variant_changed(parse_text(
        "", "3", "no", "yes", "7", "yes"
    )));
    assert!(variant_changed(parse_text(
        "", "3", "yes", "no", "7", "yes"
    )));
    assert!(variant_changed(parse_text(
        "", "3", "yes", "yes", "8", "yes"
    )));
    assert!(variant_changed(parse_text(
        "", "3", "yes", "yes", "7", "no"
    )));
}
