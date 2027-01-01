//! Ordered per-pass reader for Phobos `SWTypeExt` fields.
//!
//! Kept beside the other ordered Rules passes: every read runs under
//! [`phobos_read`](crate::rules::phobos_switch::phobos_read) so a mod that
//! only writes these keys still selects the Phobos runtime switch, while the
//! values stay dormant when that switch is off.

use super::RulesTypeFamily;
use super::pass_processor::RulesPassProcessor;
use crate::rules::ini_parser::IniSection;
use crate::rules::phobos_superweapon::{
    PhobosActivatedPresentation, PhobosConvertRule, PhobosSuperWeaponMetadata,
};
use crate::rules::sound_ini::EvaRegistry;
use crate::rules::superweapon_targeting::HouseMask;
use crate::rules::superweapon_type::TechnoTypeReference;
use crate::util::native_x87::NativeF64Bits;

impl RulesPassProcessor {
    /// Read every Phobos-only field of one `[SuperWeaponTypes]` section.
    pub(super) fn process_phobos_super_weapon(
        &mut self,
        index: usize,
        raw: &IniSection,
        fixed_eva: &EvaRegistry,
    ) {
        let mut metadata = self.family_mut(RulesTypeFamily::SuperWeapon)[index]
            .super_weapon_phobos
            .clone();
        crate::rules::phobos_switch::phobos_read(|| {
            self.read_phobos_sw_gates(raw, &mut metadata);
            self.read_phobos_sw_influence(raw, &mut metadata);
            self.read_phobos_sw_limbo(raw, &mut metadata);
            self.read_phobos_sw_next(raw, &mut metadata);
            self.read_phobos_sw_link(raw, &mut metadata, fixed_eva);
            self.read_phobos_sw_detonate(raw, &mut metadata);
            self.read_phobos_sw_convert(raw, &mut metadata);
            metadata.tab_index = PhobosSuperWeaponMetadata::normalize_tab_index(
                raw.read_phobos_int("TabIndex", metadata.tab_index),
            );
            metadata.empulse_weapon_index =
                raw.read_phobos_int("EMPulse.WeaponIndex", metadata.empulse_weapon_index);
            metadata.empulse_suspend_others =
                raw.read_phobos_bool("EMPulse.SuspendOthers", metadata.empulse_suspend_others);
        });
        self.family_mut(RulesTypeFamily::SuperWeapon)[index].super_weapon_phobos = metadata;
    }

    fn read_phobos_sw_gates(&self, raw: &IniSection, metadata: &mut PhobosSuperWeaponMetadata) {
        let availability = &mut metadata.availability;
        let allow_player = availability.allow_player();
        let allow_ai = availability.allow_ai();
        let (allow_player, allow_ai) = crate::rules::phobos_switch::phobos_shared_key_read(|| {
            (
                raw.read_ares_bool("SW.AllowPlayer", allow_player),
                raw.read_ares_bool("SW.AllowAI", allow_ai),
            )
        });
        availability.set_allow_player(allow_player);
        availability.set_allow_ai(allow_ai);
        if let Some(aux) = self.resolve_existing_techno_type_list_from(raw, "SW.AuxTechnos") {
            availability.set_aux_technos(aux.into_iter().map(|reference| reference.id).collect());
        }
        if let Some(neg) = self.resolve_existing_techno_type_list_from(raw, "SW.NegTechnos") {
            availability.set_neg_technos(neg.into_iter().map(|reference| reference.id).collect());
        }
        availability.set_tech_level(raw.read_int("SW.TechLevel", availability.tech_level()));
        let initial_ready = metadata.initial_ready;
        let shots = metadata.shots;
        let (initial_ready, shots) = crate::rules::phobos_switch::phobos_shared_key_read(|| {
            (
                raw.read_ares_bool("SW.InitialReady", initial_ready),
                raw.read_ares_int("SW.Shots", shots),
            )
        });
        metadata.initial_ready = initial_ready;
        metadata.shots = shots;
    }

    fn read_phobos_sw_influence(&self, raw: &IniSection, metadata: &mut PhobosSuperWeaponMetadata) {
        let influence = &mut metadata.influence;
        let any_inhibitor = influence.any_inhibitor;
        let any_designator = influence.any_designator;
        let (inhibitors, any_inhibitor, designators, any_designator) =
            crate::rules::phobos_switch::phobos_shared_key_read(|| {
                (
                    self.resolve_existing_techno_type_list_from(raw, "SW.Inhibitors"),
                    raw.read_ares_bool("SW.AnyInhibitor", any_inhibitor),
                    self.resolve_existing_techno_type_list_from(raw, "SW.Designators"),
                    raw.read_ares_bool("SW.AnyDesignator", any_designator),
                )
            });
        if let Some(inhibitors) = inhibitors {
            influence.inhibitors = inhibitors;
        }
        influence.any_inhibitor = any_inhibitor;
        if let Some(designators) = designators {
            influence.designators = designators;
        }
        influence.any_designator = any_designator;
    }

    fn read_phobos_sw_limbo(&self, raw: &IniSection, metadata: &mut PhobosSuperWeaponMetadata) {
        let delivery = &mut metadata.limbo_delivery;
        if let Some(types) = self.resolve_existing_techno_type_list_from(raw, "LimboDelivery.Types")
        {
            delivery.types = types
                .into_iter()
                .filter(|reference| {
                    reference.category == crate::rules::object_type::ObjectCategory::Building
                })
                .collect();
        }
        if let Some(ids) = raw.read_phobos_int_list("LimboDelivery.IDs") {
            delivery.ids = ids;
        }
        if let Some(chances) = raw.read_phobos_double_list("LimboDelivery.RollChances") {
            delivery.rolls.chances = chances
                .into_iter()
                .map(|chance| NativeF64Bits::from_bits(chance.to_bits()))
                .collect();
        }

        let kill = &mut metadata.limbo_kill;
        if let Some(mask) = HouseMask::read_phobos(raw, "LimboKill.Affected") {
            kill.affects_house = mask;
        }
        if let Some(mask) = HouseMask::read_phobos(raw, "LimboKill.AffectsHouse") {
            kill.affects_house = mask;
        }
        if let Some(ids) = raw.read_phobos_int_list("LimboKill.IDs") {
            kill.ids = ids;
        }
        if let Some(counts) = raw.read_phobos_int_list("LimboKill.Counts") {
            kill.counts = counts;
        }

        read_phobos_weight_lists(
            raw,
            "LimboDelivery.RandomWeights",
            &mut delivery.rolls.weights,
        );
    }

    fn read_phobos_sw_next(&self, raw: &IniSection, metadata: &mut PhobosSuperWeaponMetadata) {
        let next = &mut metadata.next;
        if let Some(list) = self.resolve_existing_super_weapon_list_from(raw, "SW.Next") {
            next.next = list;
        }
        next.real_launch = raw.read_phobos_bool("SW.Next.RealLaunch", next.real_launch);
        next.ignore_inhibitors =
            raw.read_phobos_bool("SW.Next.IgnoreInhibitors", next.ignore_inhibitors);
        next.ignore_designators =
            raw.read_phobos_bool("SW.Next.IgnoreDesignators", next.ignore_designators);
        if let Some(chances) = raw.read_phobos_double_list("SW.Next.RollChances") {
            next.rolls.chances = chances
                .into_iter()
                .map(|chance| NativeF64Bits::from_bits(chance.to_bits()))
                .collect();
        }
        read_phobos_weight_lists(raw, "SW.Next.RandomWeights", &mut next.rolls.weights);
    }

    fn read_phobos_sw_link(
        &self,
        raw: &IniSection,
        metadata: &mut PhobosSuperWeaponMetadata,
        fixed_eva: &EvaRegistry,
    ) {
        let link = &mut metadata.link;
        if let Some(list) = self.resolve_existing_super_weapon_list_from(raw, "SW.Link") {
            link.link = list;
        }
        link.grant = raw.read_phobos_bool("SW.Link.Grant", link.grant);
        link.ready = raw.read_phobos_bool("SW.Link.Ready", link.ready);
        link.reset = raw.read_phobos_bool("SW.Link.Reset", link.reset);
        if let Some(chances) = raw.read_phobos_double_list("SW.Link.RollChances") {
            link.rolls.chances = chances
                .into_iter()
                .map(|chance| NativeF64Bits::from_bits(chance.to_bits()))
                .collect();
        }

        let activated: &mut PhobosActivatedPresentation = &mut metadata.activated;
        activated.message_linked_sw_acquired = raw.read_ares_csf_label(
            "Message.LinkedSWAcquired",
            &activated.message_linked_sw_acquired,
        );
        activated.eva_linked_sw_acquired = read_eva_reference(
            raw,
            "EVA.LinkedSWAcquired",
            fixed_eva,
            activated.eva_linked_sw_acquired.as_deref(),
        );
        activated.message_owner =
            raw.read_ares_csf_label("Message.Activated.Owner", &activated.message_owner);
        activated.message_allies =
            raw.read_ares_csf_label("Message.Activated.Allies", &activated.message_allies);
        activated.message_enemies =
            raw.read_ares_csf_label("Message.Activated.Enemies", &activated.message_enemies);
        activated.eva_owner = read_eva_reference(
            raw,
            "EVA.Activated.Owner",
            fixed_eva,
            activated.eva_owner.as_deref(),
        );
        activated.eva_allies = read_eva_reference(
            raw,
            "EVA.Activated.Allies",
            fixed_eva,
            activated.eva_allies.as_deref(),
        );
        activated.eva_enemies = read_eva_reference(
            raw,
            "EVA.Activated.Enemies",
            fixed_eva,
            activated.eva_enemies.as_deref(),
        );
        read_phobos_weight_lists(raw, "SW.Link.RandomWeights", &mut link.rolls.weights);
    }

    fn read_phobos_sw_detonate(&self, raw: &IniSection, metadata: &mut PhobosSuperWeaponMetadata) {
        let detonate = &mut metadata.detonate;
        // Superweapon bodies are read before the Weapon family is allocated,
        // so retain the authored names here; `RuleSet::weapon`/`warhead`
        // resolve them at use, exactly as an unknown name staying null does.
        if let Some(name) = raw.read_name("Detonate.Warhead", 2048) {
            detonate.warhead = Some(
                (!crate::rules::ini_parser::is_native_none_type_name(name))
                    .then(|| name.to_owned()),
            );
        }
        if let Some(name) = raw.read_name("Detonate.Weapon", 2048) {
            detonate.weapon = (!crate::rules::ini_parser::is_native_none_type_name(name))
                .then(|| name.to_owned());
        }
        detonate.damage = raw.read_phobos_nullable_int("Detonate.Damage", detonate.damage);
        detonate.warhead_full =
            raw.read_phobos_bool("Detonate.Warhead.Full", detonate.warhead_full);
        detonate.at_firer = raw.read_phobos_bool("Detonate.AtFirer", detonate.at_firer);
    }

    fn read_phobos_sw_convert(&self, raw: &IniSection, metadata: &mut PhobosSuperWeaponMetadata) {
        if raw.read_phobos_bool("Convert.ResetValues", false) {
            metadata.convert.clear();
        }
        let mut index = 0usize;
        loop {
            let prefix = format!("Convert{index}");
            let to = self.resolve_existing_techno_type_from(raw, &format!("{prefix}.To"));
            if index < metadata.convert.len() {
                if let Some(to) = to {
                    let group = self.read_phobos_convert_group(raw, &prefix, to);
                    metadata.convert[index] = group;
                }
                index += 1;
                continue;
            }
            let Some(to) = to else {
                break;
            };
            let group = self.read_phobos_convert_group(raw, &prefix, to);
            metadata.convert.push(group);
            index += 1;
        }
        if let Some(to) = self.resolve_existing_techno_type_from(raw, "Convert.To") {
            let group = self.read_phobos_convert_group(raw, "Convert", to);
            if metadata.convert.is_empty() {
                metadata.convert.push(group);
            } else {
                metadata.convert[0] = group;
            }
        }
    }

    fn read_phobos_convert_group(
        &self,
        raw: &IniSection,
        prefix: &str,
        to: Option<TechnoTypeReference>,
    ) -> PhobosConvertRule {
        let from = self
            .resolve_existing_techno_type_list_from(raw, &format!("{prefix}.From"))
            .unwrap_or_default();
        let mut affects_house = HouseMask::OWNER;
        if let Some(mask) = HouseMask::read_phobos(raw, &format!("{prefix}.AffectedHouses")) {
            affects_house = mask;
        }
        if let Some(mask) = HouseMask::read_phobos(raw, &format!("{prefix}.AffectsHouse")) {
            affects_house = mask;
        }
        PhobosConvertRule {
            from,
            to,
            affects_house,
        }
    }
}

fn read_eva_reference(
    raw: &IniSection,
    key: &str,
    fixed_eva: &EvaRegistry,
    current: Option<&str>,
) -> Option<String> {
    fixed_eva.read_rules_reference(Some(raw), key, current.unwrap_or(""))
}

/// Read `LimboDelivery.RandomWeightsN` / `SW.Next.RandomWeightsN` /
/// `SW.Link.RandomWeightsN` until the first missing or empty indexed list,
/// then let the unnumbered key replace index 0.
fn read_phobos_weight_lists(raw: &IniSection, base: &str, target: &mut Vec<Vec<i32>>) {
    for index in 0.. {
        let key = format!("{base}{index}");
        let Some(weights) = raw.read_phobos_int_list(&key) else {
            break;
        };
        if weights.is_empty() {
            break;
        }
        if index < target.len() {
            target[index] = weights;
        } else {
            target.push(weights);
        }
    }
    let Some(weights) = raw.read_phobos_int_list(base) else {
        return;
    };
    if weights.is_empty() {
        return;
    }
    if target.is_empty() {
        target.push(weights);
    } else {
        target[0] = weights;
    }
}
