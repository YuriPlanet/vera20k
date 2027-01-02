//! `RulesPassProcessor` TechnoType family reads: Ares techno extensions, prism
//! forwarding, factory owners and the TechnoType base body.

use super::RulesPassProcessor;
use super::{RulesTypeFamily, ares_country_index_of_name, read_member, read_nullable_type_vector};
use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::IniSection;
use crate::rules::ini_parser::is_native_none_type_name;
use crate::rules::object_image::ObjectImageKind;
use crate::rules::object_type::WEAPON_SLOT_COUNT;
use crate::rules::prerequisite::parse_prerequisites;
use crate::rules::sound_ini::SoundRegistry;

impl RulesPassProcessor {
    pub(super) fn process_techno_family(
        &mut self,
        family: RulesTypeFamily,
        pass: &IniFile,
        fixed_art: &IniFile,
        fixed_sounds: &SoundRegistry,
    ) {
        let ares_way = crate::rules::ares_switch::ares_way();
        let npatch_fixes = self.npatch_fixes;
        let mut index = 0;
        while index < self.family_len(family) {
            // `0x005240BD` clears +C8F on every pass, before the section
            // check. Ares hooks that instruction and jumps past it
            // (`InfantryTypeClass_LoadFromINI_DamageSparks`, Ares.dll
            // `0x100499E0`), so under Ares a set flag stays set.
            if family == RulesTypeFamily::Infantry && !ares_way {
                self.family_mut(family)[index].infantry_damage_sparks = false;
            }
            if let Some(raw) = self.begin_rules_member_read(family, index, pass) {
                read_member(&mut self.families, family, index)
                    .phobos_initial_strength
                    .apply_pass(&raw);
                // Owned copies of the member's id and body as this pass left
                // them: the reads below take the processor mutably, and a
                // Building's InvisibleInGame derivation writes the body before
                // its later reads, which keep the body without it.
                let member = &self.families[&family][index];
                let native_stored_id = member.native_stored_id.clone();
                let effective = member.body.clone();
                self.family_mut(family)[index].read_object_sound(&raw, fixed_sounds);
                self.process_techno_base(family, index, &raw, fixed_sounds);
                // Ares TechnoTypeClass_LoadFromINI_EarlyReader10041DC0
                // replaces lea edi,[ebp+CB8] at715320, then resumes715326.
                // Reading its isolated pointer in either mode also lets a
                // key-only game select the runtime Ares switch.
                if let Some(image) =
                    self.resolve_existing_type_from(&raw, "WaterImage", RulesTypeFamily::Vehicle)
                {
                    self.family_mut(family)[index].techno_references.water_image = image;
                }
                // TechnoTypeClass::ReadINI parses `Prerequisite=` (`0x007141C5`)
                // and `PrerequisiteOverride=` (`0x0071424B`) after `Dock=` and
                // `DeploysInto=` (`0x00713180`, `0x00713279`), the reads above
                // that can allocate a BuildingType, each with its current list
                // as the default.
                let member = &self.families[&family][index];
                let prerequisite_capacity = if ares_way { 0x800 } else { 0x80 };
                let prerequisite = parse_prerequisites(
                    raw.read_list("Prerequisite", prerequisite_capacity),
                    &member.prerequisite,
                    |name| self.building_index(name),
                    self.ares_prerequisites.as_ref(),
                );
                let prerequisite_override = parse_prerequisites(
                    raw.read_list("PrerequisiteOverride", prerequisite_capacity),
                    &member.prerequisite_override,
                    |name| self.building_index(name),
                    self.ares_prerequisites.as_ref(),
                );
                let member = read_member(&mut self.families, family, index);
                member.prerequisite = prerequisite;
                member.prerequisite_override = prerequisite_override;
                read_member(&mut self.families, family, index)
                    .recoil
                    .apply_pass(&raw);
                let weapon_count = self.families[&family][index].weapon_slots.weapon_count;
                read_member(&mut self.families, family, index)
                    .gunner_turrets
                    .apply_pass(
                        &native_stored_id,
                        &raw,
                        family.object_category().expect("TechnoType family"),
                        weapon_count,
                    );
                // Phobos `TechnoTypeExt::LoadFromINIFile`'s insignia block
                // runs later in the same type read: `InsigniaType=` resolves
                // against the `[InsigniaTypes]` state this pass allocated, and
                // its weapon loop uses this pass's native `WeaponCount` and
                // `Gunner` values. The readers open the per-game switch, so a
                // retail type adds no name.
                if self.phobos_insignia_types.is_some() {
                    let catalog = self.phobos_insignia_types.take();
                    let member = &self.families[&family][index];
                    let weapon_count = member.weapon_slots.weapon_count;
                    let gunner = member.gunner_turrets.is_gunner();
                    read_member(&mut self.families, family, index)
                        .phobos_insignia
                        .apply_pass(&raw, catalog.as_ref(), weapon_count, gunner);
                    self.phobos_insignia_types = catalog;
                }
                // Ares TechnoTypeExt reads its insignia keys on the same pass
                // (Ares.dll 0x1003E355..0x1003E380, 0x1003E6D5). The state is
                // only used by Ares' own rank leaf, so the reads run in both
                // modes: Ares's leaf sees them when other keys turn Ares on.
                {
                    let _ares = crate::rules::ares_switch::ares_reads();
                    read_member(&mut self.families, family, index)
                        .ares_insignia
                        .apply_pass(&raw);
                }
                if family == RulesTypeFamily::Infantry {
                    let member = read_member(&mut self.families, family, index);
                    member.infantry_pips.apply_pass(&raw, npatch_fixes);
                    member.infantry_civilian = raw.read_bool("Civilian", member.infantry_civilian);
                    // `effective` holds every pass so far, so its `Cyborg` is
                    // the retained +EAC; `0x005243E5..0x005243E7` only sets.
                    member.infantry_damage_sparks |= effective.read_bool("Cyborg", false);
                    member.infantry_infiltration.apply_pass(&raw);
                }
                // ObjectType ReadINI (`0x005F92F8..0x005F933B`) reads Image
                // into its 25-byte +1F8 over a copy of the retained text, so a
                // pass without the key keeps it. It names each fixed ART
                // section below; the later ART Image redirect is local to
                // visual asset loading.
                let theater = self.image_theater;
                let art_image_swap = self.rules_art_image_swap;
                let phobos_art_image_swap = self.phobos_art_image_swap;
                let member = &mut self.family_mut(family)[index];
                if ares_way {
                    member.object_image.read_ares_alternate_theater_art(&raw);
                }
                member
                    .object_image
                    .read_ini(&raw, fixed_art, ObjectImageKind::Ordinary, theater);
                // Phobos ArtImageSwap names a TechnoType's visuals from its
                // own ART `Image=` while its flags stay on that section.
                // ReplaceImageAircraft (hooks 0x41CD54/0x41CE7E) runs only
                // when `Voxel=` is set; a non-voxel aircraft keeps its rules
                // image, unlike an Infantry or Unit, which also swaps SHP.
                let art_image_swap_family = match family {
                    RulesTypeFamily::Infantry | RulesTypeFamily::Vehicle => true,
                    RulesTypeFamily::Aircraft => member.object_image.voxel(),
                    _ => false,
                };
                if art_image_swap && phobos_art_image_swap && art_image_swap_family {
                    member.object_image.apply_phobos_art_image_swap(fixed_art);
                }
                // TechnoRead7157B5..715825 loads current Image.SHP once
                // for every RTTI except Building7, independently of Voxel.
                // Its unconditional store clears a prior parent shape even
                // on a miss, before Palette71584B and LoadVoxel71609C.
                if family != RulesTypeFamily::Building {
                    member.object_image.load_plain_shp();
                }
                let image = member.object_image.image().to_string();
                let references = &mut member.techno_references;
                // ReadINI712170 reaches715852 on every admitted Rules layer,
                // after ObjectType's Image read. Empty/missing Palette keeps
                // the previous binding even when this pass changes Image.
                // A missing Rules [Type] never reaches this block (712194).
                if let Some(name) = fixed_art
                    .section_or_empty(&image)
                    .read_name("Palette", 0x20)
                {
                    references.palette_binding = Some(name.to_ascii_lowercase());
                }
                let member = read_member(&mut self.families, family, index);
                member.voxel_shadow_index = fixed_art
                    .section_or_empty(&image)
                    .read_int("ShadowIndex", member.voxel_shadow_index);
                // TechnoRead715B10..716005 reads the WeaponStruct geometry
                // after the retained Image selects this pass's fixed ART.
                let slots = &mut member.weapon_slots;
                slots.offsets.read_pass_with_multi_weapon(
                    &fixed_art.section_or_empty(&image),
                    slots.turret_count,
                    slots.weapon_count,
                    slots.multi_weapon,
                    phobos_art_image_swap,
                );
                // Phobos `UnitTypeExt::LoadFromINIFile` reads the multi-turret
                // ART fields at the end of the UnitType pass only.
                if family == RulesTypeFamily::Vehicle {
                    slots
                        .offsets
                        .read_unit_multi_turret(&fixed_art.section_or_empty(&image));
                }
                // Phobos `InfantryTypeExt::LoadFromINIFile` reads the prone and
                // deployed firing FLH ART fields for the Infantry family only.
                if family == RulesTypeFamily::Infantry && phobos_art_image_swap {
                    slots.offsets.read_infantry_phobos_flh(
                        &fixed_art.section_or_empty(&image),
                        slots.turret_count,
                        slots.weapon_count,
                        slots.multi_weapon,
                    );
                }
                // TechnoRead716090..7160A4 reaches LoadVoxel5F8110 only
                // with the retained Voxel byte. Later Image changes cannot
                // rename a resource whose load was skipped.
                if member.object_image.voxel() {
                    member.object_image.load_voxel();
                    // TechnoType71609C: capture this read's fields, not final render metadata.
                    let input = super::voxel_model_plan::GenericLoadInput {
                        image: member.object_image.visual_image().to_owned(),
                        unit: family == RulesTypeFamily::Vehicle,
                        apc: native_stored_id == "APC",
                        turret: effective.read_bool("Turret", false),
                        turret_count: member.weapon_slots.turret_count,
                        gattling: member.is_gattling,
                        no_spawn_alt: effective.read_bool("NoSpawnAlt", false),
                    };
                    self.model_plan
                        .load_generic(&mut member.object_image.model_slots, &input);
                }
                // Installed suffix hooks716123/716132 ->10040DF0 ->1003DEC0
                // reach the common TechnoType extension before subclass reads.
                if ares_way {
                    let _ares = crate::rules::ares_switch::ares_reads();
                    //1003E01B sizes to the live Side array;1003E040..1003E070
                    // reads each Survivor.Side%u through Infantry Find only.
                    let side_count = self
                        .families
                        .get(&RulesTypeFamily::Side)
                        .map_or(0, Vec::len);
                    let pilots = (0..side_count)
                        .map(|side| {
                            self.resolve_existing_type_from(
                                &raw,
                                &format!("Survivor.Side{side}"),
                                RulesTypeFamily::Infantry,
                            )
                        })
                        .collect::<Vec<_>>();
                    self.family_mut(family)[index].crew.read_pass(&raw, &pilots);
                    // 1003E093..1003E0F1 and on: the prerequisite lists after
                    // the Survivor reads. List 0 is the type's own `Prerequisite`.
                    let member = &mut self.family_mut(family)[index];
                    let mut list0 = std::mem::take(&mut member.prerequisite);
                    let mut prerequisites =
                        std::mem::take(member.techno_combat.prerequisites_mut());
                    prerequisites.read_pass(&raw, &mut list0, |key, prior| {
                        parse_prerequisites(
                            raw.read_list(key, 0x800),
                            prior,
                            |name| self.building_index(name),
                            self.ares_prerequisites.as_ref(),
                        )
                    });
                    let member = &mut self.family_mut(family)[index];
                    member.prerequisite = list0;
                    *member.techno_combat.prerequisites_mut() = prerequisites;
                    // TypeExt ReadINI1003EADC..1003EAED, NullableBool1000E9B0.
                    let member = &mut self.family_mut(family)[index];
                    // Ares1003EC3C..1003EC7C reads 2048 then strncpy_s with
                    // capacity32/_TRUNCATE. Missing/empty retains; either
                    // native none spelling clears the override.
                    member.selection_group = raw.read_string_with(
                        "GroupAs",
                        2048,
                        std::mem::take(&mut member.selection_group),
                        |_, value| {
                            if is_native_none_type_name(value) {
                                String::new()
                            } else {
                                crate::rules::ini_value::truncate_native_bytes(value, 31).to_owned()
                            }
                        },
                    );
                    member.aircraft_crashable =
                        raw.read_ares_nullable_bool("Crashable", member.aircraft_crashable);
                    // TechnoTypeExt Initialize (1003DEC0) and the chain's
                    // LoadFromINIFile reads (1003DFB0): Find-only pointers.
                    let mut techno_combat = std::mem::take(&mut member.techno_combat);
                    techno_combat.read_pass(
                        &raw,
                        &native_stored_id,
                        family == RulesTypeFamily::Aircraft,
                        |key, kind| {
                            use crate::rules::ares_techno_type::TypeRef;
                            let family = match kind {
                                TypeRef::Animation => RulesTypeFamily::Animation,
                                TypeRef::Warhead => RulesTypeFamily::Warhead,
                                TypeRef::Weapon => RulesTypeFamily::Weapon,
                            };
                            self.resolve_existing_type_from(&raw, key, family)
                        },
                        |key| self.resolve_existing_techno_type_from(&raw, key),
                        |key| self.resolve_existing_techno_type_list_from(&raw, key),
                        |name| {
                            self.find_existing(RulesTypeFamily::Animation, name)
                                .map(|index| {
                                    self.resolved_type_key(RulesTypeFamily::Animation, index)
                                })
                        },
                    );
                    self.family_mut(family)[index].techno_combat = techno_combat;
                    // 1003DFB0 names [MouseCursors] entries this pass's
                    // 1002AEF0 already allocated.
                    read_member(&mut self.families, family, index)
                        .ares_cursors
                        .read_techno_pass(&raw, &self.ares_mouse_cursors);
                } else {
                    // The isolated Find-only canopy read also admits a game
                    // whose rules/map names this Ares key without ares.mix.
                    let mut retained =
                        std::mem::take(&mut self.family_mut(family)[index].techno_combat);
                    retained.read_parachute_anim(|key| {
                        self.resolve_existing_type_from(&raw, key, RulesTypeFamily::Animation)
                    });
                    self.family_mut(family)[index].techno_combat = retained;
                }
                if ares_way {
                    self.process_factory_owners(family, index, &raw);
                }
                // Phobos TechnoTypeExt reads DesignatorRange/InhibitorRange
                // from the same TechnoType section; keep them available when
                // Phobos plays without Ares, without letting the shared keys
                // decide either extension switch on their own.
                self.family_mut(family)[index]
                    .super_weapon_techno
                    .read_phobos_shared_pass(&raw);
                if ares_way {
                    use crate::rules::ares_driver::OperatorRequirement;
                    let _ares = crate::rules::ares_switch::ares_reads();
                    let operator = raw.read_name("Operator", 2048).map(|name| {
                        if name.eq_ignore_ascii_case("_ANY_") {
                            OperatorRequirement::Any
                        } else {
                            let types = self
                                .resolve_existing_techno_type_list_from(&raw, "Operator")
                                .expect("same nonempty Operator read");
                            if types.is_empty() {
                                OperatorRequirement::None
                            } else {
                                OperatorRequirement::Types(types)
                            }
                        }
                    });
                    self.family_mut(family)[index]
                        .driver
                        .read_pass(&raw, operator);
                    self.family_mut(family)[index].bounty.read_pass(&raw);
                }
                if ares_way {
                    // Find only: this nullable Anim reader never allocates.
                    self.family_mut(family)[index]
                        .promotion_abilities
                        .as_mut()
                        .expect("TechnoType promotion abilities")
                        .read_pass(&raw);
                    let sparkle = self.resolve_existing_type_from(
                        &raw,
                        "EMP.Sparkles",
                        RulesTypeFamily::Animation,
                    );
                    self.family_mut(family)[index]
                        .emp_type
                        .as_mut()
                        .expect("TechnoType EMP extension")
                        .read_pass(&raw, sparkle);
                    // TechnoTypeExt::LoadFromINI1003DEC0 calls the shared
                    // descriptor reader10058A50 at1003E8D4, before subclasses.
                    let animation = self.resolve_existing_type_from(
                        &raw,
                        "AttachEffect.Animation",
                        RulesTypeFamily::Animation,
                    );
                    let member = &mut self.family_mut(family)[index];
                    member
                        .self_attach_effect
                        .as_mut()
                        .expect("TechnoType attachment descriptor")
                        .read_pass(&raw, animation);
                    member.cloak_allowed =
                        raw.read_ares_bool("Cloakable.Allowed", member.cloak_allowed);
                    // TypeExt LoadFromINI1003DFB0 reads RadarJamRadius and the
                    // Find-only PoweredBy vector10010850 before the cloak keys.
                    let powered_by = self.resolve_existing_list_from(
                        &raw,
                        "PoweredBy",
                        RulesTypeFamily::Building,
                        2048,
                    );
                    self.family_mut(family)[index]
                        .cloak_power
                        .read_pass(&raw, powered_by);
                    let member = &mut self.family_mut(family)[index];
                    member.turret_rot_override =
                        raw.read_ares_nullable_int("TurretROT", member.turret_rot_override);
                    // TypeExt LoadFromINI1003DFB0: two independent
                    // Valueable<double> reads (binary64, percent scales).
                    let [iron_curtain, force_shield] = member.curtain_modifiers;
                    member.curtain_modifiers = [
                        raw.read_ares_double_bits("IronCurtain.Modifier", iron_curtain),
                        raw.read_ares_double_bits("ForceShield.Modifier", force_shield),
                    ];
                    //1003E232: the common extension applies to all Technos.
                    member.building_has_spotlight =
                        crate::rules::ares_switch::not_ares_read(|| {
                            raw.read_ares_bool("HasSpotlight", member.building_has_spotlight)
                        });
                    member.spotlight.read_pass(&raw);
                    member.super_weapon_techno.read_pass(&raw);
                    // TypeExt LoadFromINI1003DFB0: the Experience.* block,
                    // then the Promote.* block whose two type pointers use
                    // the Find-only reader1003FA40 (as Convert.* below).
                    let promote_types = ["Promote.VeteranType", "Promote.EliteType"]
                        .map(|key| self.resolve_existing_techno_type_from(&raw, key));
                    self.family_mut(family)[index]
                        .veterancy
                        .read_pass(&raw, promote_types);
                    // 1003DFB0: Cloneable, the Find-only BuildingType vector
                    // ClonedAt10010850 and pointer ClonedAs1003FA40, later
                    // FactoryPlant.Multiplier and the BuildTime.* block.
                    let cloned_at = self.resolve_existing_list_from(
                        &raw,
                        "ClonedAt",
                        RulesTypeFamily::Building,
                        2048,
                    );
                    let cloned_as = self.resolve_existing_techno_type_from(&raw, "ClonedAs");
                    self.family_mut(family)[index]
                        .production
                        .read_pass(&raw, cloned_at, cloned_as);
                }
                if ares_way
                    && let Some(target) =
                        self.resolve_existing_techno_type_from(&raw, "Convert.Water")
                {
                    self.family_mut(family)[index]
                        .techno_references
                        .convert_water = target;
                }
                if ares_way
                    && let Some(target) =
                        self.resolve_existing_techno_type_from(&raw, "Convert.Land")
                {
                    self.family_mut(family)[index]
                        .techno_references
                        .convert_land = target;
                }
                if ares_way
                    && let Some(target) =
                        self.resolve_existing_techno_type_from(&raw, "Convert.Script")
                {
                    self.family_mut(family)[index]
                        .techno_references
                        .convert_script = target;
                }
                match family {
                    RulesTypeFamily::Building => {
                        let supers = if ares_way {
                            self.resolve_existing_list_from(
                                &raw,
                                "SuperWeapons",
                                RulesTypeFamily::SuperWeapon,
                                2048,
                            )
                        } else {
                            // Phobos `BuildingTypeExt::LoadFromINIFile`
                            // (`Ext/BuildingType/Body.cpp:830-838`) reads Ares'
                            // `SuperWeapons=` list even when Ares itself is not
                            // driving the rules pass. It is a shared key: reading
                            // it alone must not turn Phobos on.
                            crate::rules::phobos_switch::phobos_shared_key_read(|| {
                                self.resolve_existing_list_from(
                                    &raw,
                                    "SuperWeapons",
                                    RulesTypeFamily::SuperWeapon,
                                    2048,
                                )
                            })
                        };
                        if let Some(supers) = supers {
                            // BuildingTypeExt1000E71B ->1000EC70: ordered
                            // lookup-only ID vector, missing/empty retains,
                            // unknown tokens are skipped, registered sentinel IDs
                            // still match before none rejection, no allocation.
                            self.family_mut(family)[index].additional_super_weapons = supers;
                        }
                        // BuildingTypeExt 1000DD40+0x201..0x271: the
                        // SpyEffect.SuperWeapon pointer is Find-only
                        // (1000CA80); blank clears, unknown retains.
                        if ares_way {
                            let super_weapon = self.resolve_existing_type_from(
                                &raw,
                                "SpyEffect.SuperWeapon",
                                RulesTypeFamily::SuperWeapon,
                            );
                            self.family_mut(family)[index]
                                .infiltration
                                .read_pass(&raw, super_weapon);
                            // 1000DD40: Rubble.Destroyed/Intact through the
                            // Find-only BuildingType reader 1000CA20 and their
                            // anims through the AnimType reader 1000C9C0.
                            let rubble_types = ["Rubble.Destroyed", "Rubble.Intact"].map(|key| {
                                self.resolve_existing_type_from(
                                    &raw,
                                    key,
                                    RulesTypeFamily::Building,
                                )
                            });
                            let rubble_anims =
                                ["Rubble.Destroyed.Anim", "Rubble.Intact.Anim"].map(|key| {
                                    self.resolve_existing_type_from(
                                        &raw,
                                        key,
                                        RulesTypeFamily::Animation,
                                    )
                                });
                            // 1000DD40 CanBeOccupiedBy: the Find-only
                            // InfantryType vector 1000ED90.
                            let allowed_occupiers = self.resolve_existing_list_from(
                                &raw,
                                "CanBeOccupiedBy",
                                RulesTypeFamily::Infantry,
                                2048,
                            );
                            // 1000DD40 Tunnel (INI_EX::ReadString, 2048):
                            // its index in this pass's [TunnelTypes] list.
                            let tunnel = raw
                                .read_name("Tunnel", 0x800)
                                .map(|name| self.ares_global_controls.building.tunnel_index(name));
                            // 1000DD40 SecretLab.PossibleBoons: the
                            // NullableVector<TechnoTypeClass*> reader 1000EA30
                            // over Find 10007EA0, unknown names skipped.
                            let possible_boons =
                                raw.read_name("SecretLab.PossibleBoons", 0x800).map(|_| {
                                    read_nullable_type_vector(
                                        &raw,
                                        "SecretLab.PossibleBoons",
                                        None,
                                        |name| self.find_existing_techno_type(name),
                                    )
                                });
                            // DockUnloadCell/DockUnloadFacing come from the
                            // type's Image= art section.
                            self.family_mut(family)[index].building_type_ext.read_pass(
                                &raw,
                                fixed_art.section_or_empty(&image),
                                crate::rules::ares_building_type::BuildingTypeExtReferences {
                                    rubble_types,
                                    rubble_anims,
                                    allowed_occupiers,
                                    tunnel,
                                    possible_boons,
                                },
                            );
                            // 1000DD40: Academy.Types/Academy.Ignore through
                            // the Find-only TechnoType vector1000EDD0, then
                            // the four bonuses and the computed +138 flag.
                            let types =
                                self.resolve_existing_techno_type_list_from(&raw, "Academy.Types");
                            let ignore =
                                self.resolve_existing_techno_type_list_from(&raw, "Academy.Ignore");
                            self.family_mut(family)[index]
                                .academy
                                .read_pass(&raw, types, ignore);
                            // 1000DD40+0x125, before the academy block.
                            self.family_mut(family)[index]
                                .production
                                .read_building_pass(&raw);
                            // 1000DD40 Cursor.Spy, after SlamSound.
                            read_member(&mut self.families, family, index)
                                .ares_cursors
                                .read_building_pass(&raw, &self.ares_mouse_cursors);
                        }
                        let member = read_member(&mut self.families, family, index);
                        // ReadINI460F50..460F9C: exact Rules key, ReadCoord529CA0,
                        // current value as default, no clamp or conversion. Read
                        // the Ares way, the common TechnoType extension read
                        // HasSpotlight above instead.
                        if !ares_way {
                            member.building_has_spotlight =
                                raw.read_bool("HasSpotlight", member.building_has_spotlight);
                        }
                        member.building_light.read_pass(&raw);
                        member.building_extra_power.read_pass(&raw);
                        member
                            .building_upgrade
                            .read_pass(&raw, fixed_art.section_or_empty(&image));
                        member.building_target_coord_offset = raw
                            .read_coord3("TargetCoordOffset", member.building_target_coord_offset);
                        // BuildingTypeClass::ReadINI @0x0045FE50 reads these in
                        // order with the current triples as Read3Int defaults
                        // (0x00529CA0 at0x0045FF13/0x0045FF3C).
                        member.building_half_damage_smoke_location1 = raw.read_coord3(
                            "HalfDamageSmokeLocation1",
                            member.building_half_damage_smoke_location1,
                        );
                        member.building_half_damage_smoke_location2 = raw.read_coord3(
                            "HalfDamageSmokeLocation2",
                            member.building_half_damage_smoke_location2,
                        );
                        member.building_foundation.read_stock_pass(
                            &image,
                            &native_stored_id,
                            |section, current| {
                                crate::rules::foundation::read_foundation(
                                    fixed_art.section_or_empty(section),
                                    current,
                                )
                            },
                        );
                        if ares_way {
                            member
                                .building_foundation
                                .read_custom_pass(fixed_art.section_or_empty(&image));
                        }
                        let free_unit_name = raw.read_string("FreeUnit", "", 0x80);
                        if !free_unit_name.is_empty() {
                            // FreeUnit is a UnitType in gamemd, but mod data may name an
                            // InfantryType (e.g. a building spawning an infantry unit).
                            // Prefer the registered Infantry entry when the name exists
                            // only there; otherwise preserve the established Vehicle
                            // resolution. Find-or-allocate keeps existing types intact.
                            let free_unit_family = if self
                                .find_existing(RulesTypeFamily::Infantry, &free_unit_name)
                                .is_some()
                                && self
                                    .find_existing(RulesTypeFamily::Vehicle, &free_unit_name)
                                    .is_none()
                            {
                                RulesTypeFamily::Infantry
                            } else {
                                RulesTypeFamily::Vehicle
                            };
                            let unit = self
                                .find_or_allocate(free_unit_family, &free_unit_name)
                                .map(|unit_index| {
                                    self.resolved_type_key(free_unit_family, unit_index)
                                });
                            self.family_mut(family)[index].techno_references.free_unit = unit;
                        }
                        // Building4605BB..460683: three ReadString128 and
                        // FindOrAllocate calls retain empty reads and clear
                        // authored none. Their families and order are native.
                        for (slot, key, target_family) in [
                            (0, "SecretInfantry", RulesTypeFamily::Infantry),
                            (1, "SecretUnit", RulesTypeFamily::Vehicle),
                            (2, "SecretBuilding", RulesTypeFamily::Building),
                        ] {
                            if let Some(value) =
                                self.resolve_scalar_from(&raw, key, target_family, 0x80)
                            {
                                read_member(&mut self.families, family, index)
                                    .secret_lab
                                    .set_override(slot, value);
                            }
                        }
                        read_member(&mut self.families, family, index)
                            .secret_lab
                            .read_flag(&raw);
                        // BuildingTypeClass::ReadINI @0x00460DEB..0x00460E10:
                        // current-default InvisibleInGame forces Invisible+0xC9A
                        // and clears RadarVisible+0xC9B after the Techno reads.
                        // Keep these writes in the retained body so absent or
                        // invalid keys in later passes use the derived defaults.
                        // Source: tools.native_inspect disasm 0x460DEB --bytes 0x2C.
                        let body = &mut self.family_mut(family)[index].body;
                        if body.read_bool("InvisibleInGame", false) {
                            let mut derived = IniSection::new(native_stored_id.clone());
                            derived.set("Invisible", "yes");
                            derived.set("RadarVisible", "no");
                            body.overlay_rules_pass(&derived);
                        }
                        // ToOverlay's ART section is +1F8 (0x004610DE).
                        if let Some(overlay) = self.resolve_fixed_art_reference(
                            fixed_art,
                            &image,
                            "ToOverlay",
                            RulesTypeFamily::Overlay,
                        ) {
                            self.family_mut(family)[index].techno_references.to_overlay = overlay;
                        }
                    }
                    RulesTypeFamily::Aircraft => {
                        // AircraftTypeRead41CCEF..41CD4E uses current Rules
                        // Image+1F8, not ART Image's visual redirect. The Anim
                        // sweep already ran; allocation here must not read ART.
                        let animation = self.resolve_fixed_art_reference(
                            fixed_art,
                            &image,
                            "Trailer",
                            RulesTypeFamily::Animation,
                        );
                        let trailer = &mut self.family_mut(family)[index].aircraft_trailer;
                        let spawn_delay = fixed_art
                            .section_or_empty(&image)
                            .read_int("SpawnDelay", trailer.spawn_delay());
                        trailer.apply_read(animation, spawn_delay);
                    }
                    RulesTypeFamily::Vehicle => {
                        let member = read_member(&mut self.families, family, index);
                        member.unit_speed_type = member
                            .unit_speed_type
                            .read_vehicle_pass(&raw, effective.read_bool("Crusher", false));
                        // Unit7477C1 uses the +1F8 section without a type-name
                        // fallback. The existing reached-body projection
                        // retains the Turret default across only the admitted
                        // Rules passes.
                        let has_turret = effective.read_bool("Turret", false);
                        read_member(&mut self.families, family, index)
                            .unit_shp
                            .read_pass(fixed_art.section_or_empty(&image), has_turret);
                        // `UnitTypeExt::LoadFromINI` (Body.cpp 53-60) reads the
                        // deploy keys in this order. `DeployingAnims` replaces
                        // the whole list only when the key is present.
                        let anims = crate::rules::phobos_switch::phobos_read(|| {
                            self.resolve_existing_list_from(
                                &raw,
                                "DeployingAnims",
                                RulesTypeFamily::Animation,
                                0x800,
                            )
                        });
                        crate::rules::phobos_switch::phobos_read(|| {
                            let member = &mut read_member(&mut self.families, family, index)
                                .techno_references;
                            member.is_simple_deployer_consider_pathfinding = raw.read_bool(
                                "IsSimpleDeployer.ConsiderPathfinding",
                                member.is_simple_deployer_consider_pathfinding,
                            );
                            member.is_simple_deployer_disallowed_land_types = raw.read_string_with(
                                "IsSimpleDeployer.DisallowedLandTypes",
                                2048,
                                member.is_simple_deployer_disallowed_land_types,
                                |current, text| {
                                    crate::rules::ini_value::parse_phobos_land_type_flags(text)
                                        .or(current)
                                },
                            );
                            let previous_deploy_dir = member.deploy_dir;
                            let deploy_dir =
                                raw.read_phobos_nullable_int("DeployDir", previous_deploy_dir);
                            // `Nullable<FacingType>` accepts 0-7 and -1 (no
                            // restriction); other values leave the previous
                            // layer's value in place.
                            if matches!(deploy_dir, Some(-1..=7)) {
                                member.deploy_dir = deploy_dir;
                            }
                            member.deploying_anim_keep_unit_visible = raw.read_bool(
                                "DeployingAnim.KeepUnitVisible",
                                member.deploying_anim_keep_unit_visible,
                            );
                            member.deploying_anim_reverse_for_undeploy = raw.read_bool(
                                "DeployingAnim.ReverseForUndeploy",
                                member.deploying_anim_reverse_for_undeploy,
                            );
                            member.deploying_anim_use_unit_drawer = raw.read_bool(
                                "DeployingAnim.UseUnitDrawer",
                                member.deploying_anim_use_unit_drawer,
                            );
                            member.deploying_anim_allow_any_direction = raw.read_bool(
                                "DeployingAnim.AllowAnyDirection",
                                member.deploying_anim_allow_any_direction,
                            );
                        });
                        if let Some(anims) = anims {
                            read_member(&mut self.families, family, index)
                                .techno_references
                                .deploying_anims = anims;
                        }
                        // `UnitTypeExt::LoadFromINI` reads the three
                        // `OreGathering.*` vectors in this order at the end
                        // of the UnitType body. An absent key retains the
                        // whole list; a present one replaces it, dropping
                        // any `Anims=` token the AnimType array lacks.
                        let gathering = crate::rules::phobos_switch::phobos_read(|| {
                            let mut gathering =
                                self.family_mut(family)[index].ore_gathering.clone();
                            if let Some(anims) = self.resolve_existing_list_from(
                                &raw,
                                "OreGathering.Anims",
                                RulesTypeFamily::Animation,
                                0x800,
                            ) {
                                gathering.anims = anims;
                            }
                            if let Some(tiberiums) =
                                raw.read_phobos_int_list("OreGathering.Tiberiums")
                            {
                                gathering.tiberiums = tiberiums;
                            }
                            if let Some(frames) =
                                raw.read_phobos_int_list("OreGathering.FramesPerDir")
                            {
                                gathering.frames_per_dir = frames;
                            }
                            gathering
                        });
                        self.family_mut(family)[index].ore_gathering = gathering;
                    }
                    RulesTypeFamily::Infantry => {
                        if let Some(weapon) = self.resolve_scalar_from(
                            &raw,
                            "OccupyWeapon",
                            RulesTypeFamily::Weapon,
                            0x80,
                        ) {
                            self.family_mut(family)[index]
                                .techno_references
                                .occupy_weapon = weapon;
                        }
                        if let Some(weapon) = self.resolve_scalar_from(
                            &raw,
                            "EliteOccupyWeapon",
                            RulesTypeFamily::Weapon,
                            0x80,
                        ) {
                            self.family_mut(family)[index]
                                .techno_references
                                .elite_occupy_weapon = weapon;
                        }
                        if let Some(anims) = self.resolve_list_from(
                            &raw,
                            "DeadBodies",
                            RulesTypeFamily::Animation,
                            0x80,
                        ) {
                            self.family_mut(family)[index].techno_references.dead_bodies = anims;
                        }
                        self.allocate_list_from(
                            &raw,
                            "DeathAnims",
                            RulesTypeFamily::Animation,
                            0x80,
                        );
                        // InfantryRead5246A1..52472D: Crawls and the four
                        // discharge frames from this pass's Image section.
                        self.family_mut(family)[index]
                            .infantry_art
                            .read_pass(fixed_art.section_or_empty(&image));
                        self.family_mut(family)[index]
                            .infantry_sequence_bank
                            .as_mut()
                            .expect("InfantryType constructor owns a sequence bank")
                            .read_pass(fixed_art, &image, fixed_sounds);
                    }
                    _ => unreachable!("only Techno families enter the Techno reader"),
                }
                if family != RulesTypeFamily::Building {
                    // Phobos `TechnoTypeExt::LoadFromINI` creates
                    // `DroppodType` for every non-Building type and reads its
                    // `DropPod.*` keys after the stock body; a BuildingType
                    // resets it (`src/Ext/TechnoType/Body.cpp`).
                    crate::rules::phobos_switch::phobos_read(|| {
                        // The anim types are looked up when the pod spawns:
                        // ART loads after the rules passes, so a name is not
                        // an existing AnimType yet here.
                        let ground_anim = raw
                            .read_list("DropPod.GroundAnim", 0x800)
                            .map(|anims| anims.into_iter().map(str::to_owned).collect());
                        let member = &mut self.family_mut(family)[index];
                        let mut drop_pod = member.phobos_drop_pod.clone();
                        drop_pod.read_pass(&raw, ground_anim);
                        member.phobos_drop_pod = drop_pod;
                    });
                }
                if family == RulesTypeFamily::Building {
                    if let Some((turret, barrel)) =
                        super::voxel_frame_catalog::building_voxel_read_names(&effective)
                    {
                        let member = read_member(&mut self.families, family, index);
                        self.model_plan.load_building(
                            &mut member.object_image.model_slots,
                            turret.as_deref(),
                            Some(&barrel),
                        );
                    }
                }
                if ares_way && family == RulesTypeFamily::Building {
                    // 1000DD40 opens with the Prism forwarding reader
                    // 10010680, after every original Building allocation.
                    self.read_ares_prism_forwarding(index, &native_stored_id, &raw);
                    // Building suffix464A49/464A56 ->1000FDB0 runs after
                    // original Building fields. Use the current reached-body
                    // projection's stock readers, including prior defaults.
                    let aircraft_repair = effective.read_bool("UnitRepair", false)
                        && effective.read_factory("Factory", 0) == 3;
                    self.family_mut(family)[index]
                        .explicit_factory
                        .as_mut()
                        .expect("BuildingType owns its Ares extension")
                        .read_pass(&raw, aircraft_repair);
                }
            }
            index += 1;
        }
    }

    /// `BuildingTypeExt::cPrismForwarding::LoadFromINIFile @ 10010680` for
    /// the Building at `index` (`rules::ares_prism_forwarding`), then, for an
    /// enabled tower, its two support weapon reads (`100103F0`, normal then
    /// elite): ReadString(2048) and `WeaponTypeClass::FindOrAllocate`
    /// (`10010570`), which answers null for a blank or `none` name and then
    /// changes nothing. The weapon goes to the slot an earlier pass chose, or
    /// the first empty one of 2..17, and gets `[CombatDamage] C4Warhead` when
    /// it has no Warhead yet and `NeverUse=yes` (the weapon's own later reads
    /// still override both).
    fn read_ares_prism_forwarding(&mut self, index: usize, type_id: &str, raw: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let targets = self.resolve_existing_list_from(
            raw,
            "PrismForwarding.Targets",
            RulesTypeFamily::Building,
            2048,
        );
        let prism_type = self.rules_prism_type.clone();
        let enabled = self.family_mut(RulesTypeFamily::Building)[index]
            .building_type_ext
            .prism_forwarding_mut()
            .read_pass(raw, type_id, prism_type.as_deref(), targets);
        if !enabled {
            return;
        }
        for (key, elite) in [
            ("PrismForwarding.SupportWeapon", false),
            ("PrismForwarding.EliteSupportWeapon", true),
        ] {
            let Some(Some(weapon)) =
                self.resolve_scalar_from(raw, key, RulesTypeFamily::Weapon, 2048)
            else {
                continue;
            };
            let member = &mut self.family_mut(RulesTypeFamily::Building)[index];
            let mut slot = member
                .building_type_ext
                .prism_forwarding()
                .support_weapon_index(elite);
            if slot < 0 {
                let Some(unused) = member.weapon_slots.unused_prism_slot(elite) else {
                    // Ares stops the game here; VERA reports it and leaves
                    // the tower without that support weapon.
                    log::error!(
                        "BuildingType [{type_id}] is a Prism Tower however there are no free \
                         weapon slots to assign the {}support weapon to",
                        if elite { "elite " } else { "" }
                    );
                    continue;
                };
                slot = unused as i32;
                member
                    .building_type_ext
                    .prism_forwarding_mut()
                    .set_support_weapon_index(elite, slot);
            }
            member
                .weapon_slots
                .install_prism_support_weapon(slot as usize, elite, weapon.clone());
            let Some(weapon_index) = self.find_existing(RulesTypeFamily::Weapon, &weapon) else {
                continue;
            };
            let c4 = self
                .rules_type_references
                .pointer("C4Warhead")
                .and_then(|id| self.find_existing(RulesTypeFamily::Warhead, id));
            let member = &mut self.family_mut(RulesTypeFamily::Weapon)[weapon_index];
            if member.weapon.warhead.is_none() {
                member.weapon.warhead = c4;
            }
            let mut never_use = IniSection::new(member.native_stored_id.clone());
            never_use.set("NeverUse", "yes");
            member.body.overlay_rules_pass(&never_use);
        }
    }

    fn process_factory_owners(&mut self, family: RulesTypeFamily, index: usize, raw: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let mut state = self.family_mut(family)[index]
            .factory_owners
            .take()
            .expect("TechnoType owns its Ares extension");
        state.read_pass(
            raw,
            |token| {
                ares_country_index_of_name(
                    token,
                    self.families
                        .get(&RulesTypeFamily::Country)
                        .into_iter()
                        .flatten()
                        .map(|member| member.native_stored_id.as_str()),
                )
            },
            || {
                self.resolve_existing_list_indices_from(
                    raw,
                    "BuiltAt",
                    RulesTypeFamily::Building,
                    2048,
                )
                .map(|indices| {
                    indices
                        .into_iter()
                        .map(|index| {
                            i32::try_from(index)
                                .expect("BuildingTypes exceeds native i32 index space")
                        })
                        .collect()
                })
            },
        );
        self.family_mut(family)[index].factory_owners = Some(state);
    }

    fn process_techno_base(
        &mut self,
        family: RulesTypeFamily,
        index: usize,
        raw: &IniSection,
        fixed_sounds: &SoundRegistry,
    ) {
        let ares_way = crate::rules::ares_switch::ares_way();
        // Phobos `BuildingTypeExt::ExtData::LoadFromINIFile` reads
        // `Grinding.Weapon=` through `Valueable<WeaponTypeClass*>`; its
        // factory allocates the Weapon family even when no slot points at it.
        if family == RulesTypeFamily::Building {
            let _ =
                self.resolve_scalar_from(raw, "Grinding.Weapon", RulesTypeFamily::Weapon, 0x100);
        }
        if let Some(weapon) =
            self.resolve_scalar_from(raw, "DeathWeapon", RulesTypeFamily::Weapon, 0x80)
        {
            self.family_mut(family)[index]
                .techno_references
                .death_weapon = weapon;
        }
        // Ares 3.0 TechnoTypeClass_LoadFromINI_ListLength (1005BF90, hook
        // 0x7125DF) reads these six lists here through ParseList (shared 0x800
        // buffer, Find-only), DebrisMaximums being ObjectType's int list, and
        // skips the original reads to 0x712830; SkipLists1/2 (1005C020 hook
        // 0x713171, 1005C040 hook 0x713C10) skip the later Dock and
        // Damage/DestroyParticleSystems reads.
        if ares_way {
            for (key, list_family) in [
                ("DamageParticleSystems", RulesTypeFamily::ParticleSystem),
                ("DestroyParticleSystems", RulesTypeFamily::ParticleSystem),
                ("Dock", RulesTypeFamily::Building),
                ("DebrisTypes", RulesTypeFamily::VoxelAnimation),
                ("DebrisAnims", RulesTypeFamily::Animation),
            ] {
                let Some(list) = self.resolve_existing_list_from(raw, key, list_family, 0x800)
                else {
                    continue;
                };
                let references = &mut self.family_mut(family)[index].techno_references;
                *match key {
                    "DamageParticleSystems" => &mut references.damage_particle_systems,
                    "DestroyParticleSystems" => &mut references.destroy_particle_systems,
                    "Dock" => &mut references.dock,
                    "DebrisTypes" => &mut references.debris_types,
                    _ => &mut references.debris_anims,
                } = list;
            }
        } else {
            if let Some(types) =
                self.resolve_list_from(raw, "DebrisTypes", RulesTypeFamily::VoxelAnimation, 0x80)
            {
                self.family_mut(family)[index]
                    .techno_references
                    .debris_types = types;
            }
            if let Some(anims) =
                self.resolve_list_from(raw, "DebrisAnims", RulesTypeFamily::Animation, 0x80)
            {
                self.family_mut(family)[index]
                    .techno_references
                    .debris_anims = anims;
            }
        }

        // TechnoType ReadINI 0x0071284A..0x00712AAD. IsChargeTurret, read at
        // 0x0071287E between WeaponCount and ClearAllWeapons, is GunnerTurrets'.
        let phobos_read_enabled = self.phobos_art_image_swap;
        let mut slots = std::mem::take(&mut self.family_mut(family)[index].weapon_slots);
        slots.turret_count = raw.read_int("TurretCount", slots.turret_count);
        // Clamped to VERA's bound (`WEAPON_COUNT_LIMIT`): the slot loop below
        // and the Ares way's vectors grow with it.
        slots.weapon_count = raw
            .read_int("WeaponCount", slots.weapon_count)
            .min(crate::rules::object_type::WEAPON_COUNT_LIMIT);
        slots.clear_all_weapons = raw.read_bool("ClearAllWeapons", slots.clear_all_weapons);
        let read_multi_weapon = if phobos_read_enabled {
            // Phobos hook 0x7128B2: MultiWeapon makes ReadMultiWeapon true
            // without a native turret; a change clears Weapon[0/1] before this
            // pass reads either the WeaponX or Primary/Secondary path.
            slots.multi_weapon = crate::rules::phobos_switch::phobos_read(|| {
                raw.read_phobos_bool("MultiWeapon", slots.multi_weapon)
            });
            let read_multi_weapon = slots.turret_count > 0 || slots.multi_weapon;
            if slots.read_multi_weapon != read_multi_weapon {
                slots.primary_index = None;
                slots.base[0] = None;
                slots.base[1] = None;
                slots.elite[0] = None;
                slots.elite[1] = None;
                slots.read_multi_weapon = read_multi_weapon;
            }
            if slots.multi_weapon {
                let previous_select_count = slots.multi_weapon_select_count;
                let current_select_count = previous_select_count.unwrap_or(2);
                slots.multi_weapon_select_count = crate::rules::phobos_switch::phobos_read(|| {
                    let parsed =
                        raw.read_phobos_int("MultiWeapon.SelectCount", current_select_count);
                    (parsed != current_select_count || previous_select_count.is_some())
                        .then_some(parsed)
                });
                if slots.weapon_count > 0
                    && let Some(indices) = crate::rules::phobos_switch::phobos_read(|| {
                        raw.read_phobos_int_list("MultiWeapon.IsSecondary")
                    })
                    && !indices.is_empty()
                {
                    // Phobos hook 0x7128B2 resizes the secondary flag vector to
                    // WeaponCount and sets the listed valid indices to true,
                    // preserving earlier flags rather than replacing the list.
                    let limit = slots.weapon_count;
                    slots
                        .multi_weapon_is_secondary
                        .retain(|&index| (0..limit).contains(&index));
                    for index in indices {
                        if (0..limit).contains(&index)
                            && !slots.multi_weapon_is_secondary.contains(&index)
                        {
                            slots.multi_weapon_is_secondary.push(index);
                        }
                    }
                }
            } else {
                slots.multi_weapon_is_secondary.clear();
            }
            read_multi_weapon
        } else {
            slots.multi_weapon = false;
            slots.multi_weapon_select_count = None;
            slots.multi_weapon_is_secondary.clear();
            slots.read_multi_weapon = false;
            false
        };
        if self.phobos_art_image_swap {
            let (current_auto, current_self) = self
                .families
                .get(&family)
                .and_then(|members| members.get(index))
                .map(|member| {
                    (
                        member.techno_references.auto_target_own_position,
                        member.techno_references.auto_target_own_position_self,
                    )
                })
                .unwrap_or((false, false));
            let auto = crate::rules::phobos_switch::phobos_read(|| {
                raw.read_phobos_bool("AutoFire", current_auto)
            });
            let auto = crate::rules::phobos_switch::phobos_read(|| {
                raw.read_phobos_bool("AutoTargetOwnPosition", auto)
            });
            let auto_self = crate::rules::phobos_switch::phobos_read(|| {
                raw.read_phobos_bool("AutoFire.TargetSelf", current_self)
            });
            let auto_self = crate::rules::phobos_switch::phobos_read(|| {
                raw.read_phobos_bool("AutoTargetOwnPosition.Self", auto_self)
            });
            let revenge_weapon = crate::rules::phobos_switch::phobos_read(|| {
                self.resolve_scalar_valueable_from(
                    raw,
                    "RevengeWeapon",
                    RulesTypeFamily::Weapon,
                    0x80,
                )
            });
            let reference = &mut self.family_mut(family)[index].techno_references;
            reference.auto_target_own_position = auto;
            reference.auto_target_own_position_self = auto_self;
            if let Some(weapon) = revenge_weapon {
                reference.revenge_weapon = weapon;
            }
            let mut affects = reference
                .revenge_weapon_affects_house
                .unwrap_or(crate::rules::phobos_shields::AffectedHouse::ALL);
            affects = crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_shields::read_affected_house(
                    raw,
                    "RevengeWeapon.AffectsHouses",
                    affects,
                )
            });
            affects = crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_shields::read_affected_house(
                    raw,
                    "RevengeWeapon.AffectsHouse",
                    affects,
                )
            });
            reference.revenge_weapon_affects_house =
                (affects != crate::rules::phobos_shields::AffectedHouse::ALL).then_some(affects);
        } else {
            let reference = &mut self.family_mut(family)[index].techno_references;
            reference.auto_target_own_position = false;
            reference.auto_target_own_position_self = false;
            reference.revenge_weapon = None;
            reference.revenge_weapon_affects_house = None;
        }
        let uses_numbered = slots.uses_numbered_weapons();
        let mut read_slot = |processor: &mut Self, key: &str, capacity, primary: bool| {
            let weapon =
                processor.resolve_scalar_index_from(raw, key, RulesTypeFamily::Weapon, capacity)?;
            if primary {
                slots.primary_index = weapon;
            }
            Some(weapon.map(|i| processor.resolved_type_key(RulesTypeFamily::Weapon, i)))
        };
        if uses_numbered {
            let allow_extra_slots = ares_way || slots.multi_weapon;
            if ares_way {
                self.family_mut(family)[index]
                    .gunner_turrets
                    .prepare_numbered_read(slots.weapon_count);
            }
            if allow_extra_slots {
                //10040020 resizes before reading: shrinking destroys the
                // extra tail; regrowing supplies null WeaponStruct pointers.
                let extra = usize::try_from(slots.weapon_count)
                    .unwrap_or(0)
                    .saturating_sub(WEAPON_SLOT_COUNT);
                slots.extra_base.resize(extra, None);
                slots.extra_elite.resize(extra, None);
            }
            let capacity = if allow_extra_slots { 2048 } else { 0x80 };
            for slot in 1..=slots.weapon_count {
                // Ares1003C6B0 ->10010570 retains Find-or-Allocate semantics
                // (constructor trampoline100103C0 -> WeaponType771C70).
                let base = read_slot(self, &format!("Weapon{slot}"), capacity, slot == 1);
                let elite = self.resolve_scalar_from(
                    raw,
                    &format!("EliteWeapon{slot}"),
                    RulesTypeFamily::Weapon,
                    capacity,
                );
                let index = (slot - 1) as usize;
                if index < WEAPON_SLOT_COUNT {
                    if let Some(weapon) = base {
                        slots.base[index] = weapon;
                    }
                    if let Some(weapon) = elite {
                        slots.elite[index] = weapon;
                    }
                } else if allow_extra_slots {
                    if let Some(weapon) = base {
                        slots.extra_base[index - WEAPON_SLOT_COUNT] = weapon;
                    }
                    if let Some(weapon) = elite {
                        slots.extra_elite[index - WEAPON_SLOT_COUNT] = weapon;
                    }
                }
                // Original gamemd writes out of bounds beyond eighteen. The
                // stock way keeps its existing safety boundary.
            }
        } else if !slots.clear_all_weapons {
            // 0x007129AB..0x00712A89: Primary/Secondary are base slots 0/1,
            // ElitePrimary/EliteSecondary elite slots 0/1.
            for (key, elite, slot) in [
                ("Primary", false, 0),
                ("Secondary", false, 1),
                ("ElitePrimary", true, 0),
                ("EliteSecondary", true, 1),
            ] {
                if let Some(weapon) = read_slot(self, key, 0x80, !elite && slot == 0) {
                    let array = if elite {
                        &mut slots.elite
                    } else {
                        &mut slots.base
                    };
                    array[slot] = weapon;
                }
            }
        }
        // The airfield fits only one weapon. Register the alternatives
        // without equipping them as additional combat slots.
        if family == RulesTypeFamily::Aircraft {
            for key in ["Flight.AA", "Flight.Bomb"] {
                self.resolve_scalar_from(raw, key, RulesTypeFamily::Weapon, 0x80);
            }
        }
        if slots.clear_all_weapons {
            // 0x00712A8F..0x00712AAD clears slots 0 and 1 after either branch.
            slots.primary_index = None;
            for array in [&mut slots.base, &mut slots.elite] {
                array[0] = None;
                array[1] = None;
            }
        }
        // Each actor section samples base slot zero after resolving its
        // weapons. This layer's damage reads still lie ahead. A weapon-only
        // layer never reaches this point and leaves the previous flag alone.
        if slots.primary_index.is_none()
            && let Some(id) = slots.base[0].as_deref()
        {
            // A new actor pass over a restored registry can retain a saved slot.
            slots.primary_index = self.find_existing(RulesTypeFamily::Weapon, id);
        }
        slots.select_at_front = Some(
            slots
                .primary_index
                .is_some_and(|i| self.families[&RulesTypeFamily::Weapon][i].weapon.damage > 0),
        );
        // Phobos `ParseVoiceWeaponAttacks` (`Body.cpp`): voice vectors persist
        // across passes, are cleared while `ReadMultiWeapon` is false, are
        // trimmed to WeaponCount, and only a new slot inherits the current
        // pass's normal voice; an existing slot keeps its earlier elite voice.
        if phobos_read_enabled {
            let voice_count = usize::try_from(slots.weapon_count.max(0)).unwrap_or(0);
            crate::rules::phobos_switch::phobos_read(|| {
                let _ = raw.read_name("VoiceIFVRepair", 0x800);
                if !read_multi_weapon {
                    slots.phobos_voice_weapon_attacks.clear();
                    slots.phobos_voice_elite_weapon_attacks.clear();
                    return;
                }
                slots.phobos_voice_weapon_attacks.truncate(voice_count);
                slots
                    .phobos_voice_elite_weapon_attacks
                    .truncate(voice_count);
                // Rules-only fixtures may defer SOUNDMD binding; retain their
                // names for `bind_type_sound_references`, which resolves them
                // against the real catalog when production loads the rules.
                let sound_catalog = (!fixed_sounds.is_empty()).then_some(fixed_sounds);
                for slot in 0..voice_count {
                    let normal_key = format!("VoiceWeapon{}Attack", slot + 1);
                    let elite_key = format!("VoiceEliteWeapon{}Attack", slot + 1);
                    let normal = crate::rules::sound_ini::SoundRegistry::read_nullable_reference(
                        sound_catalog,
                        raw,
                        &normal_key,
                    );
                    let elite = crate::rules::sound_ini::SoundRegistry::read_nullable_reference(
                        sound_catalog,
                        raw,
                        &elite_key,
                    );
                    if slots.phobos_voice_weapon_attacks.len() > slot {
                        if let Some(value) = normal {
                            slots.phobos_voice_weapon_attacks[slot] = value;
                        }
                        if let Some(value) = elite {
                            slots.phobos_voice_elite_weapon_attacks[slot] = value;
                        }
                    } else {
                        let normal_value = normal.unwrap_or(None);
                        slots.phobos_voice_weapon_attacks.push(normal_value.clone());
                        slots
                            .phobos_voice_elite_weapon_attacks
                            .push(elite.unwrap_or(normal_value));
                    }
                }
            });
        } else {
            slots.phobos_voice_weapon_attacks.clear();
            slots.phobos_voice_elite_weapon_attacks.clear();
        }
        if phobos_read_enabled {
            crate::rules::phobos_switch::phobos_read(|| {
                slots.phobos_weapon_selection.read_ini(raw);
            });
        } else {
            slots.phobos_weapon_selection = Default::default();
        }
        self.family_mut(family)[index].weapon_slots = slots;
        // Phobos `TechnoTypeExt::LoadFromINIFile` reads `WeaponGroupAs1..N`
        // after the type body's `WeaponCount`; only a `Gunner` type reads
        // them, so a stock type records no key.
        let weapon_count = self.family_mut(family)[index].weapon_slots.weapon_count;
        crate::rules::phobos_switch::phobos_read(|| {
            self.family_mut(family)[index]
                .gunner_turrets
                .read_weapon_group_as(raw, weapon_count)
        });
        // Phobos `TechnoTypeExt::LoadFromINIFile` WarpIn/WarpOut weapons and
        // their `UseDistanceAsDamage` switch (DevBuild#28 removed FireAsSelf).
        // `WarpInWeapon`/`WarpOutWeapon` are `Valueable` (`.Read<true>`), while
        // `WarpInMinRangeWeapon` is `Nullable`.
        let use_distance = self.family_mut(family)[index]
            .techno_references
            .warp_in_weapon_use_distance_as_damage;
        let (warp_in, warp_min, warp_out, use_distance) = if phobos_read_enabled {
            crate::rules::phobos_switch::phobos_read(|| {
                let warp_in = self.resolve_scalar_valueable_from(
                    raw,
                    "WarpInWeapon",
                    RulesTypeFamily::Weapon,
                    0x80,
                );
                let warp_min = self.resolve_scalar_clearing_from(
                    raw,
                    "WarpInMinRangeWeapon",
                    RulesTypeFamily::Weapon,
                    0x80,
                );
                let warp_out = self.resolve_scalar_valueable_from(
                    raw,
                    "WarpOutWeapon",
                    RulesTypeFamily::Weapon,
                    0x80,
                );
                let use_distance =
                    raw.read_phobos_bool("WarpInWeapon.UseDistanceAsDamage", use_distance);
                (warp_in, warp_min, warp_out, use_distance)
            })
        } else {
            (None, None, None, use_distance)
        };
        let references = &mut self.family_mut(family)[index].techno_references;
        if phobos_read_enabled {
            if let Some(weapon) = warp_in {
                references.warp_in_weapon = weapon;
            }
            if let Some(weapon) = warp_min {
                references.warp_in_min_range_weapon = weapon;
            }
            if let Some(weapon) = warp_out {
                references.warp_out_weapon = weapon;
            }
            references.warp_in_weapon_use_distance_as_damage = use_distance;
        } else {
            references.warp_in_weapon = None;
            references.warp_in_min_range_weapon = None;
            references.warp_out_weapon = None;
            references.warp_in_weapon_use_distance_as_damage = false;
        }

        // Ares reads Dock at 0x7125DF instead (above).
        if !ares_way
            && let Some(buildings) =
                self.resolve_list_from(raw, "Dock", RulesTypeFamily::Building, 0x80)
        {
            self.family_mut(family)[index].techno_references.dock = buildings;
        }
        if let Some(building) =
            self.resolve_scalar_from(raw, "DeploysInto", RulesTypeFamily::Building, 0x80)
        {
            self.family_mut(family)[index]
                .techno_references
                .deploys_into = building;
        }
        if let Some(unit) =
            self.resolve_scalar_from(raw, "UndeploysInto", RulesTypeFamily::Vehicle, 0x80)
        {
            self.family_mut(family)[index]
                .techno_references
                .undeploys_into = unit;
        }
        if let Some(unit) =
            self.resolve_scalar_from(raw, "PowersUnit", RulesTypeFamily::Vehicle, 0x80)
        {
            self.family_mut(family)[index].techno_references.powers_unit = unit;
        }
        if let Some(anims) =
            self.resolve_list_from(raw, "Explosion", RulesTypeFamily::Animation, 0x80)
        {
            self.family_mut(family)[index].techno_references.explosion = anims;
        }
        if let Some(anims) =
            self.resolve_list_from(raw, "DestroyAnim", RulesTypeFamily::Animation, 0x80)
        {
            self.family_mut(family)[index]
                .techno_references
                .destroy_anim = anims;
        }
        let reference = &mut self.family_mut(family)[index].techno_references;
        reference.destroy_anim_random =
            raw.read_phobos_nullable_bool("DestroyAnim.Random", reference.destroy_anim_random);
        if let Some(system) = self.resolve_scalar_from(
            raw,
            "NaturalParticleSystem",
            RulesTypeFamily::ParticleSystem,
            0x80,
        ) {
            self.family_mut(family)[index]
                .techno_references
                .natural_particle_system = system;
        }
        if let Some(system) = self.resolve_scalar_from(
            raw,
            "RefinerySmokeParticleSystem",
            RulesTypeFamily::ParticleSystem,
            0x80,
        ) {
            self.family_mut(family)[index]
                .techno_references
                .refinery_smoke_particle_system = system;
        }
        // Ares reads both at 0x7125DF instead (above).
        if !ares_way {
            if let Some(systems) = self.resolve_list_from(
                raw,
                "DamageParticleSystems",
                RulesTypeFamily::ParticleSystem,
                0x80,
            ) {
                self.family_mut(family)[index]
                    .techno_references
                    .damage_particle_systems = systems;
            }
            if let Some(systems) = self.resolve_list_from(
                raw,
                "DestroyParticleSystems",
                RulesTypeFamily::ParticleSystem,
                0x80,
            ) {
                self.family_mut(family)[index]
                    .techno_references
                    .destroy_particle_systems = systems;
            }
        }
        // TechnoTypeClass::ReadINI712170, original714016..71410F:
        // read the current-default flag before the count/rates and stage gate.
        let member = &mut self.family_mut(family)[index];
        member.is_gattling = raw.read_bool("IsGattling", member.is_gattling);
        member.gattling_stages.apply_pass(raw, member.is_gattling);

        // ReadINI714570..71458A passes the current+634 to ReadInt5276D0.
        // An absent exact-case key (also physically blank values omitted by
        // the INI loader) retains it. Present integers stay signed/unclamped.
        // This precedes the AirstrikeTeam constructor reads.
        let member = &mut self.family_mut(family)[index];
        member.lepton_mind_control_offset =
            raw.read_int("LeptonMindControlOffset", member.lepton_mind_control_offset);
        member.tech_level = raw.read_int("TechLevel", member.tech_level);

        // Preserve both the six-field fallback order and Aircraft constructor
        // chronology at TechnoType71458A..714654. Later text merging cannot
        // recover an elite value reset by an omitted key in a reached section.
        let mut airstrike = std::mem::take(&mut self.family_mut(family)[index].airstrike);
        airstrike.apply_pass(raw, |name| {
            self.find_or_allocate(RulesTypeFamily::Aircraft, name)
                .map(|aircraft| {
                    self.families[&RulesTypeFamily::Aircraft][aircraft]
                        .native_stored_id
                        .clone()
                })
        });
        self.family_mut(family)[index].airstrike = airstrike;
        if let Some(unit) =
            self.resolve_scalar_from(raw, "UnloadingClass", RulesTypeFamily::Vehicle, 0x80)
        {
            self.family_mut(family)[index]
                .techno_references
                .unloading_class = unit;
        }
        if let Some(anim) =
            self.resolve_scalar_from(raw, "DeployingAnim", RulesTypeFamily::Animation, 0x80)
        {
            self.family_mut(family)[index]
                .techno_references
                .deploying_anim = anim;
        }
        if let Some(infantry) =
            self.resolve_scalar_from(raw, "Enslaves", RulesTypeFamily::Infantry, 0x80)
        {
            self.family_mut(family)[index].techno_references.enslaves = infantry;
        }
        if let Some(aircraft) =
            self.resolve_scalar_from(raw, "Spawns", RulesTypeFamily::Aircraft, 0x80)
        {
            self.family_mut(family)[index].techno_references.spawns = aircraft;
        }
        if phobos_read_enabled {
            let (spawns_queue, spawner_recycle_anim, image_condition_yellow, image_condition_red) =
                crate::rules::phobos_switch::phobos_read(|| {
                    let spawns_queue = self.resolve_existing_list_from(
                        raw,
                        "Spawns.Queue",
                        RulesTypeFamily::Aircraft,
                        2048,
                    );
                    let spawner_recycle_anim = self.resolve_existing_list_from(
                        raw,
                        "Spawner.RecycleAnim",
                        RulesTypeFamily::Animation,
                        2048,
                    );
                    let read_techno = |key: &str| {
                        let name = raw.read_name(key, 2048)?;
                        if name.eq_ignore_ascii_case("<default>")
                            || crate::rules::ini_parser::is_native_none_type_name(name)
                        {
                            return Some(None);
                        }
                        self.find_existing_techno_type(name).map(Some)
                    };
                    let image_condition_yellow = read_techno("Image.ConditionYellow");
                    let image_condition_red = read_techno("Image.ConditionRed");
                    (
                        spawns_queue,
                        spawner_recycle_anim,
                        image_condition_yellow,
                        image_condition_red,
                    )
                });
            let references = &mut self.family_mut(family)[index].techno_references;
            if let Some(queue) = spawns_queue {
                references.spawns_queue = queue;
            }
            if let Some(anims) = spawner_recycle_anim {
                references.spawner_recycle_anim = anims;
            }
            if let Some(reference) = image_condition_yellow {
                references.image_condition_yellow = reference;
            }
            if let Some(reference) = image_condition_red {
                references.image_condition_red = reference;
            }
        } else {
            let references = &mut self.family_mut(family)[index].techno_references;
            references.spawns_queue.clear();
            references.spawner_recycle_anim.clear();
            references.image_condition_yellow = None;
            references.image_condition_red = None;
        }
        // Original ReadINI7147B4..7147C8 stores ReadInt5276D0 directly.
        // Missing sections never enter this reader; omitted keys retain the
        // prior value, including across process-resident registry handoffs.
        let member = &mut self.family_mut(family)[index];
        member.radial_fire_segments =
            raw.read_int("RadialFireSegments", member.radial_fire_segments);
        // ReadINI71551E..715720. begin_rules_member_read has admitted this
        // actual section, so zero/unordered values now take this pass's General.
        let defaults = self.rules_threat_coefficient_defaults;
        self.family_mut(family)[index]
            .threat_coefficients
            .read_type(raw, defaults);
    }

    /// A reference read from the fixed ART section the type's Image names; a
    /// missing section reads nothing.
    fn resolve_fixed_art_reference(
        &mut self,
        fixed_art: &IniFile,
        image: &str,
        key: &str,
        family: RulesTypeFamily,
    ) -> Option<Option<String>> {
        if image.is_empty() {
            return None;
        }
        self.resolve_scalar_from(
            crate::rules::art_data::sim_art_section(fixed_art, image)?,
            key,
            family,
            0x80,
        )
    }
}
