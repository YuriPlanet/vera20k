//! TechnoType-owned firing offsets and retained barrel geometry.
//! ART supplies values at each admitted type read; changing Image does not
//! reconstruct slots that a later ReadINI did not write.
//!
//! Native TechnoSave716DC0/Load7162F0 retain the complete WeaponStruct arrays.
//! Barrel length/thickness have no read in the checked firing/drawing paths;
//! their saved values must still survive each partial ART pass and rebind.
//! RESIDUAL: the separate WeaponStruct+18 TurretLocked firing gate remains
//! documented beside movement/turret.rs; geometry does not implement it.

use std::collections::BTreeMap;

use super::{flh::Flh, ini_parser::IniSection, object_type::WEAPON_SLOT_COUNT};

/// TechnoCtor7116E6..71173A zeros both arrays, including these signed fields.
/// The pointer is retained by WeaponSlots; this record owns the ART geometry.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
struct WeaponSlotGeometry {
    flh: [i32; 3],
    barrel_length: i32,
    barrel_thickness: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct WeaponOffsets {
    // TechnoType710AF0, clears7116E6..71173A: both WeaponStruct arrays.
    base: [WeaponSlotGeometry; WEAPON_SLOT_COUNT],
    elite: [WeaponSlotGeometry; WEAPON_SLOT_COUNT],
    alternate: [[i32; 3]; 5],
    /// Phobos ART `AlternateFLH5=` as each read that names it leaves it,
    /// absence distinct from a zero coordinate. The config digest covers
    /// it, and a world converted from a writer before
    /// `phobos_alternate_flhs` answers its sixth port from it.
    #[serde(default)]
    alternate5: Option<[i32; 3]>,
    /// Phobos `TechnoTypeExt::AlternateFLHs`: each ART read appends its
    /// ports, `AlternateFLH0` and up, after the earlier reads' ones. A
    /// Phobos game answers every port from it.
    #[serde(default)]
    phobos_alternate_flhs: Vec<[i32; 3]>,
    /// Phobos UnitType ART `ExtraTurretCount=`; extra turrets past the first.
    #[serde(default)]
    extra_turret_count: i32,
    /// Phobos UnitType ART `ExtraTurretOffset0..N-1=`; only non-zero authored
    /// slots are stored, sorted by index, so a huge `ExtraTurretCount` stays
    /// sparse. An absent slot is the zero-filled entry Phobos keeps.
    #[serde(default)]
    extra_turret_offsets: Vec<(usize, [i32; 3])>,
    /// Phobos UnitType ART `BurstPerTurret=`; zero leaves the first turret.
    #[serde(default)]
    burst_per_turret: i32,
    /// Phobos ART `AlternateFLH.OnTurret=`; `None` asks the `[General]`
    /// fallback. Retained across ART passes like the other nullable keys.
    #[serde(default)]
    alternate_flh_on_turret: Option<bool>,
    /// Phobos ART `AlternateFLH.ApplyVehicle=`; `None` asks the `[General]`
    /// fallback.
    #[serde(default)]
    alternate_flh_apply_vehicle: Option<bool>,
    // Ares extension slots past the original eighteen; only a read the Ares
    // way fills them.
    extra_base: Vec<WeaponSlotGeometry>,
    extra_elite: Vec<WeaponSlotGeometry>,
    /// Kratos infantry firing offsets. Player saves trace both field names and types.
    #[serde(default)]
    crawling: [[i32; 3]; 4],
    #[serde(default)]
    elite_crawling: [[i32; 3]; 4],
    /// Phobos `ParseBurstFLHs`: authored per-burst FLH overrides
    /// (`(weapon_index, burst_index, [forward, lateral, height])`), sorted by
    /// `(weapon_index, burst_index)`.
    #[serde(default)]
    burst_flhs: Vec<(usize, usize, [i32; 3])>,
    /// Phobos `ParseBurstFLHs`: authored elite per-burst FLH overrides,
    /// sorted by `(weapon_index, burst_index)`.
    #[serde(default)]
    elite_burst_flhs: Vec<(usize, usize, [i32; 3])>,
    /// Phobos `InfantryTypeExt` prone/deployed simple and per-burst FLH
    /// overrides (`Ext/InfantryType/Body.cpp`). Collapsed to `None` when
    /// empty so stock and non-infantry types carry only a single `None` tag.
    #[serde(default)]
    infantry_phobos_flh: Option<Box<InfantryPhobosFlh>>,
    /// Phobos UnitType ART `FireUp=`: frames of firing animation a turretless
    /// SHP vehicle plays before firing. Default -1 (disabled).
    #[serde(default)]
    fire_up: Option<i32>,
    /// Phobos UnitType ART `FireUp.ResetInRetarget=`, default true.
    #[serde(default)]
    fire_up_reset_in_retarget: Option<bool>,
    /// Phobos UnitType ART `BarrelOverTurret=` (nullable, default false-ish).
    #[serde(default)]
    barrel_over_turret: Option<bool>,
    /// Phobos UnitType ART `BarrelOffset=`: primary barrel lateral offset.
    #[serde(default)]
    barrel_offset: i32,
    /// Phobos UnitType ART `ExtraBarrelCount=`.
    #[serde(default)]
    extra_barrel_count: i32,
    /// Phobos extra barrel lateral offsets `ExtraBarrelOffsetN=`, sparse.
    #[serde(default)]
    extra_barrel_offsets: Vec<(usize, i32)>,
}

/// Phobos `InfantryTypeExt` prone/deployed simple and per-burst firing FLH
/// overrides (`Ext/InfantryType/Body.cpp`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct InfantryPhobosFlh {
    /// `PronePrimaryFireFLH` (0) and `ProneSecondaryFireFLH` (1).
    #[serde(default)]
    prone: [Option<[i32; 3]>; 2],
    /// `DeployedPrimaryFireFLH` (0) and `DeployedSecondaryFireFLH` (1).
    #[serde(default)]
    deployed: [Option<[i32; 3]>; 2],
    /// `(PronePrimaryFireFLH|ProneSecondaryFireFLH|ProneWeapon{W}FLH).Burst{N}`.
    #[serde(default)]
    prone_burst_flhs: Vec<(usize, usize, [i32; 3])>,
    /// `(ElitePronePrimaryFireFLH|EliteProneSecondaryFireFLH|EliteProneWeapon{W}FLH).Burst{N}`.
    #[serde(default)]
    elite_prone_burst_flhs: Vec<(usize, usize, [i32; 3])>,
    /// `(DeployedPrimaryFireFLH|DeployedSecondaryFireFLH|DeployedWeapon{W}FLH).Burst{N}`.
    #[serde(default)]
    deployed_burst_flhs: Vec<(usize, usize, [i32; 3])>,
    /// `(EliteDeployedPrimaryFireFLH|EliteDeployedSecondaryFireFLH|EliteDeployedWeapon{W}FLH).Burst{N}`.
    #[serde(default)]
    elite_deployed_burst_flhs: Vec<(usize, usize, [i32; 3])>,
}

impl InfantryPhobosFlh {
    fn is_empty(&self) -> bool {
        self.prone == [None; 2]
            && self.deployed == [None; 2]
            && self.prone_burst_flhs.is_empty()
            && self.elite_prone_burst_flhs.is_empty()
            && self.deployed_burst_flhs.is_empty()
            && self.elite_deployed_burst_flhs.is_empty()
    }
}

impl WeaponOffsets {
    /// TechnoType::ReadINI715B10..716005, using its retained Image+1F8.
    /// A numbered slot beyond this pass's WeaponCount is left untouched;
    /// every reached elite geometry read defaults to the updated base.
    pub fn read_pass(&mut self, art: &IniSection, turret_count: i32, weapon_count: i32) {
        self.read_pass_with_multi_weapon(art, turret_count, weapon_count, false, true);
    }

    fn numbered_weapon_count(weapon_count: i32, multi_weapon: bool) -> usize {
        let count = usize::try_from(weapon_count).unwrap_or(0);
        if crate::rules::ares_switch::ares_way() || multi_weapon {
            count
        } else {
            count.min(WEAPON_SLOT_COUNT)
        }
    }

    /// Phobos `ParseBurstFLHs` layout: `MultiWeapon` or both a positive
    /// `TurretCount` and `WeaponCount`. Unlike the native geometry read, a
    /// non-positive `WeaponCount` keeps this parser on the legacy keys.
    fn phobos_burst_flh_layout(
        turret_count: i32,
        weapon_count: i32,
        multi_weapon: bool,
    ) -> (bool, usize) {
        let uses_numbered = multi_weapon || (turret_count > 0 && weapon_count > 0);
        let numbered_count = if uses_numbered {
            Self::numbered_weapon_count(weapon_count, multi_weapon)
        } else {
            0
        };
        (uses_numbered, numbered_count)
    }

    /// Like [`Self::read_pass`], with Phobos `MultiWeapon=` selecting the
    /// numbered `Weapon%dFLH` and `(Elite)Weapon%dFLH.BurstN` key layout even
    /// when `turret_count <= 0`.
    pub fn read_pass_with_multi_weapon(
        &mut self,
        art: &IniSection,
        turret_count: i32,
        weapon_count: i32,
        multi_weapon: bool,
        allow_phobos: bool,
    ) {
        // TechnoTypeClass_LoadFromINI715B10 checks TurretCount > 0 before the
        // WeaponCount branch; when WeaponCount <= 0 it enters that arm and
        // skips the legacy Primary/Secondary reads instead of taking them.
        // Phobos' 715B10 hook widens the same gate to HasMultipleTurrets() ||
        // MultiWeapon. The Phobos ParseBurstFLHs key layout keeps its own
        // condition in `phobos_burst_flh_layout`.
        let uses_numbered = turret_count > 0 || multi_weapon;
        let numbered_count = if uses_numbered {
            Self::numbered_weapon_count(weapon_count, multi_weapon)
        } else {
            0
        };
        if uses_numbered {
            let allow_extra = crate::rules::ares_switch::ares_way() || multi_weapon;
            if allow_extra {
                // Ares10040020/resize10040AF0: extension tails are destroyed
                // on shrink; regrown WeaponStruct geometry starts at zero.
                // LoadWeapons reads this art block itself, so
                // TechnoTypeClass_LoadFromINI_Weapons2 (10042590, hook
                // 0x715B1F) skips the stock one.
                let extra = numbered_count.saturating_sub(WEAPON_SLOT_COUNT);
                self.extra_base.resize(extra, WeaponSlotGeometry::default());
                self.extra_elite
                    .resize(extra, WeaponSlotGeometry::default());
            }
        }
        if uses_numbered {
            for slot in 0..numbered_count {
                if slot < WEAPON_SLOT_COUNT {
                    Self::read_numbered(art, slot, &mut self.base[slot], &mut self.elite[slot]);
                } else {
                    Self::read_numbered(
                        art,
                        slot,
                        &mut self.extra_base[slot - WEAPON_SLOT_COUNT],
                        &mut self.extra_elite[slot - WEAPON_SLOT_COUNT],
                    );
                }
            }
        } else {
            //715D94..715E94 reads both base records before715E94..715F98
            // reads the elites. ClearAllWeapons changes only the pointers.
            for (slot, flh, length, thickness) in [
                (0, "PrimaryFireFLH", "PBarrelLength", "PBarrelThickness"),
                (1, "SecondaryFireFLH", "SBarrelLength", "SBarrelThickness"),
            ] {
                let record = &mut self.base[slot];
                record.flh = art.read_coord3(flh, record.flh);
                record.barrel_length = art.read_int(length, record.barrel_length);
                record.barrel_thickness = art.read_int(thickness, record.barrel_thickness);
            }
            for (slot, flh, length, thickness) in [
                (
                    0,
                    "ElitePrimaryFireFLH",
                    "ElitePBarrelLength",
                    "ElitePBarrelThickness",
                ),
                (
                    1,
                    "EliteSecondaryFireFLH",
                    "EliteSBarrelLength",
                    "EliteSBarrelThickness",
                ),
            ] {
                let record = &mut self.elite[slot];
                let base = self.base[slot];
                record.flh = art.read_coord3(flh, base.flh);
                record.barrel_length = art.read_int(length, base.barrel_length);
                record.barrel_thickness = art.read_int(thickness, base.barrel_thickness);
            }
        }
        //715F9E..716005 always reads all five ports after either arm, with
        // the current base Weapon[0] coordinate as each default.
        for (port, offset) in self.alternate.iter_mut().enumerate() {
            *offset = art.read_coord3(&format!("AlternateFLH{port}"), self.base[0].flh);
        }
        self.alternate5 = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_nullable_coord3("AlternateFLH5", self.alternate5)
        });
        // Phobos `TechnoTypeExt::LoadFromINIFile` (`Ext/TechnoType/Body.cpp`)
        // reads `AlternateFLH0` and up, each into a fresh `Nullable` with its
        // own parser: one of the first five left unset takes the Weapon[0]
        // coordinate, and the first one after them left unset (absent, empty,
        // cleared or not three numbers) ends the loop. Its
        // `AlternateFLHs.size() < i` test never holds, so each read appends
        // its ports after the earlier reads' ones.
        for port in 0usize.. {
            let key = format!("AlternateFLH{port}");
            let read = || art.read_phobos_nullable_coord3(&key, None);
            // The first five are the stock keys; Phobos' own start at the sixth.
            let offset = if port < 5 {
                read()
            } else {
                crate::rules::phobos_switch::phobos_read(read)
            };
            match offset {
                Some(offset) => self.phobos_alternate_flhs.push(offset),
                None if port < 5 => self.phobos_alternate_flhs.push(self.base[0].flh),
                None => break,
            }
        }
        // Phobos `TechnoTypeExt::LoadFromINIFile`, `Ext/TechnoType/Body.cpp:
        // 1343-1344`: two ART `Nullable<bool>` reads. `phobos_read` records a
        // present key as the extension's, so the key alone turns Phobos on.
        self.alternate_flh_on_turret = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_nullable_bool("AlternateFLH.OnTurret", self.alternate_flh_on_turret)
        });
        self.alternate_flh_apply_vehicle = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_nullable_bool(
                "AlternateFLH.ApplyVehicle",
                self.alternate_flh_apply_vehicle,
            )
        });
        if allow_phobos {
            self.read_burst_flhs(art, uses_numbered, numbered_count);
        }
    }

    /// Phobos `UnitTypeExt::LoadFromINIFile`, `Ext/UnitType/Body.cpp`:
    /// `ExtraTurretCount=` gates the numbered `ExtraTurretOffsetN=` reads and
    /// `BurstPerTurret=`. This is UnitType ART, so the pass calls it only for
    /// the Vehicle family; the keys stay off other families as in Phobos.
    pub(crate) fn read_unit_multi_turret(&mut self, art: &IniSection) {
        self.fire_up = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_nullable_int("FireUp", self.fire_up)
        });
        self.fire_up_reset_in_retarget = Some(crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_bool(
                "FireUp.ResetInRetarget",
                self.fire_up_reset_in_retarget.unwrap_or(true),
            )
        }));
        self.barrel_over_turret = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_nullable_bool("BarrelOverTurret", self.barrel_over_turret)
        });
        self.barrel_offset = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_int("BarrelOffset", self.barrel_offset)
        });
        self.extra_barrel_count = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_int("ExtraBarrelCount", self.extra_barrel_count)
        });
        self.extra_barrel_count = self.extra_barrel_count.max(0);
        self.extra_barrel_offsets.clear();
        if self.extra_barrel_count > 0 {
            let count = self.extra_barrel_count as usize;
            for key in art.keys() {
                let Some(suffix) = key
                    .get(.."ExtraBarrelOffset".len())
                    .filter(|prefix| prefix.eq_ignore_ascii_case("ExtraBarrelOffset"))
                    .and_then(|_| key.get("ExtraBarrelOffset".len()..))
                else {
                    continue;
                };
                let Ok(index) = suffix.parse::<usize>() else {
                    continue;
                };
                if index.to_string() != suffix || index >= count {
                    continue;
                }
                let offset =
                    crate::rules::phobos_switch::phobos_read(|| art.read_phobos_int(key, 0));
                if offset == 0 {
                    continue;
                }
                match self
                    .extra_barrel_offsets
                    .binary_search_by_key(&index, |&(slot, _)| slot)
                {
                    Ok(slot) => self.extra_barrel_offsets[slot].1 = offset,
                    Err(slot) => self.extra_barrel_offsets.insert(slot, (index, offset)),
                }
            }
        }
        self.extra_turret_count = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_int("ExtraTurretCount", self.extra_turret_count)
        });
        self.extra_turret_count = self.extra_turret_count.max(0);
        let count = self.extra_turret_count as usize;
        if count == 0 {
            self.extra_turret_offsets.clear();
            return;
        }
        // Read only numbered keys that are actually present. Phobos loops
        // `0..ExtraTurretCount`; scanning the section gives the same values
        // without allocating or parsing a huge count supplied by a map. The
        // vector stays sparse: absent slots default to `[0; 3]` at lookup.
        let mut offsets = Vec::new();
        for key in art.keys() {
            let Some(suffix) = key
                .get(.."ExtraTurretOffset".len())
                .filter(|prefix| prefix.eq_ignore_ascii_case("ExtraTurretOffset"))
                .and_then(|_| key.get("ExtraTurretOffset".len()..))
            else {
                continue;
            };
            let Ok(index) = suffix.parse::<usize>() else {
                continue;
            };
            // Phobos forms the key with `%d`, so `ExtraTurretOffset01` is a
            // different key and stays unread.
            if index.to_string() != suffix || index >= count {
                continue;
            }
            let offset =
                crate::rules::phobos_switch::phobos_read(|| art.read_phobos_coord3(key, [0; 3]));
            // An authored zero equals the zero-filled slot Phobos keeps for
            // every index; leaving it out keeps the digest semantic.
            if offset == [0; 3] {
                continue;
            }
            match offsets.binary_search_by_key(&index, |&(slot, _)| slot) {
                Ok(slot) => offsets[slot].1 = offset,
                Err(slot) => offsets.insert(slot, (index, offset)),
            }
        }
        self.extra_turret_offsets = offsets;
        self.burst_per_turret = crate::rules::phobos_switch::phobos_read(|| {
            art.read_phobos_int("BurstPerTurret", self.burst_per_turret)
        });
    }

    fn read_numbered(
        art: &IniSection,
        slot: usize,
        base: &mut WeaponSlotGeometry,
        elite: &mut WeaponSlotGeometry,
    ) {
        //715B3B..715D6E reads each base/elite record in order. The installed
        // Ares10040020 hook replaces that path with its own integer parser
        // when the Rules are read the Ares way.
        let ares = crate::rules::ares_switch::ares_way();
        let read_int = |key: &str, current| {
            if ares {
                crate::rules::ares_switch::not_ares_read(|| art.read_ares_int(key, current))
            } else {
                art.read_int(key, current)
            }
        };
        let read_coord3 = |key: &str, current| {
            if ares {
                crate::rules::ares_switch::not_ares_read(|| art.read_ares_coord3(key, current))
            } else {
                art.read_coord3(key, current)
            }
        };
        base.flh = read_coord3(&format!("Weapon{}FLH", slot + 1), base.flh);
        base.barrel_length = read_int(
            &format!("Weapon{}BarrelLength", slot + 1),
            base.barrel_length,
        );
        base.barrel_thickness = read_int(
            &format!("Weapon{}BarrelThickness", slot + 1),
            base.barrel_thickness,
        );
        elite.flh = read_coord3(&format!("EliteWeapon{}FLH", slot + 1), base.flh);
        elite.barrel_length = read_int(
            &format!("EliteWeapon{}BarrelLength", slot + 1),
            base.barrel_length,
        );
        elite.barrel_thickness = read_int(
            &format!("EliteWeapon{}BarrelThickness", slot + 1),
            base.barrel_thickness,
        );
    }

    /// GetFLH6F3B28's already-qualified base/elite WeaponStruct coordinate.
    /// Count governs reads, not the lifetime or runtime lookup of a slot.
    #[inline]
    pub fn weapon(&self, index: i32, elite: bool) -> Flh {
        let Some(slot) = usize::try_from(index).ok() else {
            return Flh::default();
        };
        let coordinate = if elite {
            self.elite.get(slot)
        } else {
            self.base.get(slot)
        };
        let coordinate = coordinate.or_else(|| {
            let extra = slot.checked_sub(WEAPON_SLOT_COUNT)?;
            if elite {
                self.extra_elite.get(extra)
            } else {
                self.extra_base.get(extra)
            }
        });
        coordinate
            .map(|record| record.flh)
            .unwrap_or_default()
            .into()
    }

    /// Kratos PP v0.2.4, Ext/TechnoType/CrawlingFLHData.h::Read. This
    /// component always reads the *named* ART fields, including on a type
    /// whose stock weapon records use Weapon1FLH/Weapon2FLH.
    pub(crate) fn read_kratos_infantry_flh(&mut self, art: &IniSection) {
        super::kratos_crawling_flh::read(art, &mut self.crawling, &mut self.elite_crawling);
    }

    pub fn kratos_crawling(&self) -> super::kratos_crawling_flh::CrawlingFlh<'_> {
        super::kratos_crawling_flh::CrawlingFlh {
            base: &self.crawling,
            elite: &self.elite_crawling,
        }
    }

    /// Ares Prism SupportWeapon reader `100103F0`: `slot` takes AlternateFLH0
    /// (base) or AlternateFLH1 (elite), else that array's slot-0 coordinate.
    pub(crate) fn copy_support_flh(&mut self, slot: usize, elite: bool) {
        let alternate = self.alternate[usize::from(elite)];
        let slots = if elite {
            &mut self.elite
        } else {
            &mut self.base
        };
        let flh = if alternate == [0; 3] {
            slots[0].flh
        } else {
            alternate
        };
        if let Some(entry) = slots.get_mut(slot) {
            entry.flh = flh;
        }
    }

    /// GetFLH6F3AF5..6F3B21: the stock game has five ports and answers zero
    /// past them, whatever ART holds. Phobos' `TechnoClass_GetFLH` hook
    /// (`Ext/Techno/Hooks.Firing.cpp`) answers every port from its
    /// `AlternateFLHs` instead, and zero past the last one.
    pub fn alternate(&self, port: usize, phobos: bool) -> Flh {
        let offset = if !phobos {
            self.alternate.get(port)
        } else if !self.phobos_alternate_flhs.is_empty() {
            self.phobos_alternate_flhs.get(port)
        } else if port == 5 {
            // Every type a rules pass read has the list. A world converted
            // from a writer before it answers as that writer did: the stock
            // five, then `AlternateFLH5`.
            self.alternate5.as_ref()
        } else {
            self.alternate.get(port)
        };
        offset.copied().unwrap_or_default().into()
    }

    /// The latest ART read's Phobos `AlternateFLH5=`, for the config digest
    /// and for a world converted from an older save, which has no Phobos list.
    /// Shots take the sixth port from [`Self::alternate`]: under Phobos that
    /// answers from the list, which keeps the first read's value.
    pub fn alternate5(&self) -> Option<Flh> {
        self.alternate5.map(Flh::from)
    }

    /// Phobos' `AlternateFLHs` where they answer some port apart from the
    /// stock five and `alternate5`, which the config digest covers already:
    /// a later rules pass appended its ports, a key after `AlternateFLH5`
    /// added one, or Phobos' parser read a stock port apart. `None` for a
    /// type read once without any of these, and for a converted world.
    pub fn distinct_phobos_alternate_flhs(&self) -> Option<&[[i32; 3]]> {
        let ports = &self.phobos_alternate_flhs;
        let stock = self.alternate.iter().chain(&self.alternate5);
        (!ports.is_empty() && !ports.iter().eq(stock)).then_some(ports.as_slice())
    }

    /// Phobos UnitType `ExtraTurretCount=`.
    pub fn extra_turret_count(&self) -> i32 {
        self.extra_turret_count
    }

    /// Phobos UnitType `ExtraTurretOffsetN=`.
    pub fn extra_turret_offset(&self, index: usize) -> Option<Flh> {
        self.extra_turret_offsets
            .binary_search_by_key(&index, |&(slot, _)| slot)
            .ok()
            .map(|slot| Flh::from(self.extra_turret_offsets[slot].1))
    }

    /// The numbered offsets actually read, for the simulation config digest.
    pub fn extra_turret_offsets(&self) -> &[(usize, [i32; 3])] {
        &self.extra_turret_offsets
    }

    /// Phobos UnitType `BurstPerTurret=`.
    pub fn burst_per_turret(&self) -> i32 {
        self.burst_per_turret
    }

    pub fn fire_up(&self) -> i32 {
        self.fire_up.unwrap_or(-1)
    }

    pub fn fire_up_reset_in_retarget(&self) -> bool {
        self.fire_up_reset_in_retarget.unwrap_or(true)
    }

    pub fn barrel_over_turret(&self) -> Option<bool> {
        self.barrel_over_turret
    }

    pub fn barrel_offset(&self) -> i32 {
        self.barrel_offset
    }

    pub fn extra_barrel_count(&self) -> i32 {
        self.extra_barrel_count
    }

    pub fn extra_barrel_offset(&self, index: usize) -> i32 {
        self.extra_barrel_offsets
            .binary_search_by_key(&index, |&(slot, _)| slot)
            .ok()
            .map(|slot| self.extra_barrel_offsets[slot].1)
            .unwrap_or(0)
    }

    pub fn extra_barrel_offsets(&self) -> &[(usize, i32)] {
        &self.extra_barrel_offsets
    }

    /// Phobos `ParseBurstFLHs`: authored per-burst FLH override for
    /// `(weapon_index, use_elite, burst_index)`. An omitted elite burst entry
    /// falls back to the base burst entry; `None` falls back to the regular
    /// weapon FLH with standard burst-parity mirroring.
    pub fn burst_flh(&self, weapon_index: i32, use_elite: bool, burst_index: i32) -> Option<Flh> {
        lookup_burst_flh(
            &self.burst_flhs,
            &self.elite_burst_flhs,
            weapon_index,
            use_elite,
            burst_index,
        )
    }

    /// Authored base and elite `Burst.FLH` tables, for the simulation config digest.
    pub fn burst_flh_entries(&self) -> (&[(usize, usize, [i32; 3])], &[(usize, usize, [i32; 3])]) {
        (&self.burst_flhs, &self.elite_burst_flhs)
    }

    /// Authored Phobos `InfantryTypeExt` prone/deployed FLH table, if any key
    /// is set, for the simulation config digest.
    pub fn infantry_phobos_flh(&self) -> Option<&InfantryPhobosFlh> {
        self.infantry_phobos_flh.as_deref()
    }

    /// Phobos `TechnoExt::GetBurstFLH` (`Ext/Techno/Body.Internal.cpp:107-127`)
    /// for infantry. `ParseBurstFLHs` resizes the posture tables to the weapon
    /// count for every infantry type with `WeaponCount > 0`, so deployed and
    /// prone infantry then consult their posture table even with no posture
    /// key authored; a missing slot or burst answers `None` and the caller
    /// falls through to `GetSimpleFLH` or the weapon FLH, never to the
    /// standing `WeaponBurstFLHs`. With `MultiWeapon=yes` and `WeaponCount <= 0`
    /// Phobos leaves the posture outer vector empty and can index past it;
    /// VERA20K treats that case as no posture row and falls through safely.
    pub fn infantry_burst_flh(
        &self,
        weapon_index: i32,
        use_elite: bool,
        burst_index: i32,
        is_deployed: bool,
        is_prone: bool,
    ) -> Option<Flh> {
        // Phobos `ParseBurstFLHs` gives every infantry with WeaponCount > 0
        // non-empty posture vectors, so deployed or prone infantry selects
        // its posture vector even before any posture key is authored. A
        // missing entry answers `None` for the caller's simple or weapon FLH
        // fallback; it never falls back to the standing `Burst.FLH` table.
        // (The MultiWeapon=yes, WeaponCount <= 0 edge is handled safely as a
        // missing posture row; Phobos' empty outer vector is not indexed.)
        if is_deployed {
            return self.infantry_phobos_flh.as_deref().and_then(|inf| {
                lookup_burst_flh(
                    &inf.deployed_burst_flhs,
                    &inf.elite_deployed_burst_flhs,
                    weapon_index,
                    use_elite,
                    burst_index,
                )
            });
        }
        if is_prone {
            return self.infantry_phobos_flh.as_deref().and_then(|inf| {
                lookup_burst_flh(
                    &inf.prone_burst_flhs,
                    &inf.elite_prone_burst_flhs,
                    weapon_index,
                    use_elite,
                    burst_index,
                )
            });
        }
        self.burst_flh(weapon_index, use_elite, burst_index)
    }

    /// Phobos `InfantryExt::GetSimpleFLH` (`Ext/Infantry/Body.cpp:14-31`).
    /// Reads `(Deployed|Prone)(Primary|Secondary)FireFLH` for the weapon slot.
    /// Phobos reads no elite variants of these simple keys: elite and
    /// non-elite infantry share the same four entries.
    pub fn infantry_simple_flh(
        &self,
        weapon_index: i32,
        is_deployed: bool,
        is_prone: bool,
    ) -> Option<Flh> {
        let inf = self.infantry_phobos_flh.as_deref()?;
        let slot = usize::try_from(weapon_index).ok()?;
        let coord = if is_deployed {
            inf.deployed.get(slot).copied().flatten()
        } else if is_prone {
            inf.prone.get(slot).copied().flatten()
        } else {
            None
        };
        coord.map(Flh::from)
    }

    /// Phobos `InfantryTypeExt::LoadFromINIFile` (`Ext/InfantryType/Body.cpp:24-60`):
    /// reads `Prone{Primary,Secondary}FireFLH`,
    /// `Deployed{Primary,Secondary}FireFLH`, and the matching
    /// `Prone*` / `Deployed*` `.BurstN` keys from ART for the Infantry family.
    pub(crate) fn read_infantry_phobos_flh(
        &mut self,
        art: &IniSection,
        turret_count: i32,
        weapon_count: i32,
        multi_weapon: bool,
    ) {
        let (uses_numbered, numbered_count) =
            Self::phobos_burst_flh_layout(turret_count, weapon_count, multi_weapon);
        let mut state = self
            .infantry_phobos_flh
            .take()
            .map(|boxed| *boxed)
            .unwrap_or_default();

        for (slot, key) in [(0, "PronePrimaryFireFLH"), (1, "ProneSecondaryFireFLH")] {
            state.prone[slot] = crate::rules::phobos_switch::phobos_read(|| {
                art.read_phobos_nullable_coord3(key, state.prone[slot])
            });
        }
        for (slot, key) in [
            (0, "DeployedPrimaryFireFLH"),
            (1, "DeployedSecondaryFireFLH"),
        ] {
            state.deployed[slot] = crate::rules::phobos_switch::phobos_read(|| {
                art.read_phobos_nullable_coord3(key, state.deployed[slot])
            });
        }

        let mut authored: BTreeMap<(InfantryBurstPosture, bool, usize, usize), &str> =
            BTreeMap::new();
        for key in art.keys() {
            if let Some((posture, elite, weapon_slot, burst_index)) =
                parse_infantry_burst_flh_key(key, uses_numbered, numbered_count)
            {
                authored.insert((posture, elite, weapon_slot, burst_index), key);
            }
        }
        let weapon_slots = if uses_numbered { numbered_count } else { 2 };
        read_infantry_posture_bursts(
            art,
            InfantryBurstPosture::Prone,
            &authored,
            weapon_slots,
            &mut state.prone_burst_flhs,
            &mut state.elite_prone_burst_flhs,
        );
        read_infantry_posture_bursts(
            art,
            InfantryBurstPosture::Deployed,
            &authored,
            weapon_slots,
            &mut state.deployed_burst_flhs,
            &mut state.elite_deployed_burst_flhs,
        );

        if !state.is_empty() {
            self.infantry_phobos_flh = Some(Box::new(state));
        }
    }

    /// Phobos `TechnoTypeExt::ParseBurstFLHs`: reads `(Elite)Weapon%dFLH.BurstN`
    /// when `uses_numbered` (`MultiWeapon || (TurretCount > 0 && WeaponCount > 0)`),
    /// otherwise `(Elite)PrimaryFireFLH.BurstN` / `(Elite)SecondaryFireFLH.BurstN`.
    fn read_burst_flhs(&mut self, art: &IniSection, uses_numbered: bool, numbered_count: usize) {
        let mut authored: BTreeMap<(bool, usize, usize), &str> = BTreeMap::new();
        for key in art.keys() {
            if let Some((elite, weapon_slot, burst_index)) =
                parse_burst_flh_key(key, uses_numbered, numbered_count)
            {
                authored.insert((elite, weapon_slot, burst_index), key);
            }
        }
        let weapon_slots = if uses_numbered { numbered_count } else { 2 };
        for weapon_slot in 0..weapon_slots {
            let mut burst_index = 0usize;
            // Phobos `ParseBurstFLHs` reads Burst0, Burst1, ... for each
            // weapon slot and stops at the first index where both the base
            // and elite keys are unset. An elite-only index still pushes
            // `Nullable<CoordStruct>()::Get()` (a zero coordinate) into the
            // base vector.
            while burst_index < i32::MAX as usize {
                let base_key = authored.get(&(false, weapon_slot, burst_index)).copied();
                let elite_key = authored.get(&(true, weapon_slot, burst_index)).copied();
                if !apply_burst_flh_index(
                    art,
                    base_key,
                    elite_key,
                    &mut self.burst_flhs,
                    &mut self.elite_burst_flhs,
                    weapon_slot,
                    burst_index,
                ) {
                    break;
                }
                burst_index += 1;
            }
        }
    }

    /// ART `AlternateFLH.OnTurret=`; `None` asks the `[General]` fallback.
    pub fn alternate_flh_on_turret(&self) -> Option<bool> {
        self.alternate_flh_on_turret
    }

    /// ART `AlternateFLH.ApplyVehicle=`; `None` asks the `[General]` fallback.
    pub fn alternate_flh_apply_vehicle(&self) -> Option<bool> {
        self.alternate_flh_apply_vehicle
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum InfantryBurstPosture {
    Prone,
    Deployed,
}

fn lookup_burst_flh(
    base: &[(usize, usize, [i32; 3])],
    elite: &[(usize, usize, [i32; 3])],
    weapon_index: i32,
    use_elite: bool,
    burst_index: i32,
) -> Option<Flh> {
    let weapon_slot = usize::try_from(weapon_index).ok()?;
    let burst = usize::try_from(burst_index).ok()?;
    let lookup = |entries: &[(usize, usize, [i32; 3])]| {
        entries
            .binary_search_by_key(&(weapon_slot, burst), |&(w, b, _)| (w, b))
            .ok()
            .map(|idx| Flh::from(entries[idx].2))
    };
    if use_elite {
        lookup(elite).or_else(|| lookup(base))
    } else {
        lookup(base)
    }
}

fn burst_flh_entry(
    entries: &[(usize, usize, [i32; 3])],
    weapon_slot: usize,
    burst_index: usize,
) -> Option<[i32; 3]> {
    entries
        .binary_search_by_key(&(weapon_slot, burst_index), |&(w, b, _)| (w, b))
        .ok()
        .map(|idx| entries[idx].2)
}

fn set_burst_flh_entry(
    entries: &mut Vec<(usize, usize, [i32; 3])>,
    weapon_slot: usize,
    burst_index: usize,
    value: Option<[i32; 3]>,
) {
    let pos = entries.binary_search_by_key(&(weapon_slot, burst_index), |&(w, b, _)| (w, b));
    match (value, pos) {
        (Some(coord), Ok(idx)) => entries[idx].2 = coord,
        (Some(coord), Err(idx)) => entries.insert(idx, (weapon_slot, burst_index, coord)),
        (None, Ok(idx)) => {
            entries.remove(idx);
        }
        (None, Err(_)) => {}
    }
}

/// Reads one `BurstN` index for a base and optional elite key. Returns false
/// when Phobos `ParseBurstFLHs` ends this weapon slot's run.
fn apply_burst_flh_index(
    art: &IniSection,
    base_key: Option<&str>,
    elite_key: Option<&str>,
    base_table: &mut Vec<(usize, usize, [i32; 3])>,
    elite_table: &mut Vec<(usize, usize, [i32; 3])>,
    weapon_slot: usize,
    burst_index: usize,
) -> bool {
    if base_key.is_none() && elite_key.is_none() {
        return false;
    }
    let base_read = base_key.map(|key| {
        let existing = burst_flh_entry(base_table, weapon_slot, burst_index);
        crate::rules::phobos_switch::phobos_read(|| art.read_phobos_nullable_coord3(key, existing))
    });
    let elite_read = elite_key.map(|key| {
        let existing = burst_flh_entry(elite_table, weapon_slot, burst_index);
        crate::rules::phobos_switch::phobos_read(|| art.read_phobos_nullable_coord3(key, existing))
    });
    if let Some(value) = base_read {
        set_burst_flh_entry(base_table, weapon_slot, burst_index, value);
    }
    if let Some(value) = elite_read {
        set_burst_flh_entry(elite_table, weapon_slot, burst_index, value);
    }
    let base_value = base_read.flatten();
    let elite_value = elite_read.flatten();
    if base_value.is_none() && elite_value.is_some() {
        set_burst_flh_entry(base_table, weapon_slot, burst_index, Some([0, 0, 0]));
    }
    !(base_value.is_none() && elite_value.is_none())
}

fn read_infantry_posture_bursts(
    art: &IniSection,
    posture: InfantryBurstPosture,
    authored: &BTreeMap<(InfantryBurstPosture, bool, usize, usize), &str>,
    weapon_slots: usize,
    base_table: &mut Vec<(usize, usize, [i32; 3])>,
    elite_table: &mut Vec<(usize, usize, [i32; 3])>,
) {
    for weapon_slot in 0..weapon_slots {
        let mut burst_index = 0usize;
        while burst_index < i32::MAX as usize {
            let base_key = authored
                .get(&(posture, false, weapon_slot, burst_index))
                .copied();
            let elite_key = authored
                .get(&(posture, true, weapon_slot, burst_index))
                .copied();
            if !apply_burst_flh_index(
                art,
                base_key,
                elite_key,
                base_table,
                elite_table,
                weapon_slot,
                burst_index,
            ) {
                break;
            }
            burst_index += 1;
        }
    }
}

fn split_burst_key(key: &str) -> Option<(bool, &str, usize)> {
    if !key.is_ascii() {
        return None;
    }
    let dot = key.rfind('.')?;
    let (prefix, suffix) = (&key[..dot], &key[dot + 1..]);
    let burst_str = suffix.strip_prefix("Burst").or_else(|| {
        (suffix.len() > 5 && suffix[..5].eq_ignore_ascii_case("Burst")).then(|| &suffix[5..])
    })?;
    if burst_str.is_empty()
        || !burst_str.bytes().all(|b| b.is_ascii_digit())
        || (burst_str.len() > 1 && burst_str.starts_with('0'))
    {
        return None;
    }
    let burst_index = usize::try_from(burst_str.parse::<i32>().ok()?).ok()?;
    let (elite, rest) = if prefix.len() > 5 && prefix[..5].eq_ignore_ascii_case("Elite") {
        (true, &prefix[5..])
    } else {
        (false, prefix)
    };
    Some((elite, rest, burst_index))
}

fn parse_weapon_slot_stem(rest: &str, uses_numbered: bool, numbered_count: usize) -> Option<usize> {
    if uses_numbered {
        if rest.len() <= 9
            || !rest[..6].eq_ignore_ascii_case("Weapon")
            || !rest[rest.len() - 3..].eq_ignore_ascii_case("FLH")
        {
            return None;
        }
        let num_str = &rest[6..rest.len() - 3];
        if num_str.is_empty()
            || !num_str.bytes().all(|b| b.is_ascii_digit())
            || num_str.starts_with('0')
        {
            return None;
        }
        let one_based: usize = num_str.parse().ok()?;
        if one_based == 0 || one_based > numbered_count {
            return None;
        }
        Some(one_based - 1)
    } else if rest.eq_ignore_ascii_case("PrimaryFireFLH") {
        Some(0)
    } else if rest.eq_ignore_ascii_case("SecondaryFireFLH") {
        Some(1)
    } else {
        None
    }
}

/// Parses a Phobos `ParseBurstFLHs` ART key into `(is_elite, weapon_slot_0_based, burst_index)`:
/// - When `uses_numbered` (`MultiWeapon || (TurretCount > 0 && WeaponCount > 0)`):
///   `(Elite)Weapon{W}FLH.Burst{N}` for 1-based `W` in `1..=numbered_count`.
/// - Otherwise: `(Elite)PrimaryFireFLH.Burst{N}` (slot 0) and
///   `(Elite)SecondaryFireFLH.Burst{N}` (slot 1).
fn parse_burst_flh_key(
    key: &str,
    uses_numbered: bool,
    numbered_count: usize,
) -> Option<(bool, usize, usize)> {
    let (elite, rest, burst_index) = split_burst_key(key)?;
    let weapon_slot = parse_weapon_slot_stem(rest, uses_numbered, numbered_count)?;
    Some((elite, weapon_slot, burst_index))
}

/// Parses a Phobos `InfantryTypeExt` prone/deployed `ParseBurstFLHs` ART key
/// into `(posture, is_elite, weapon_slot_0_based, burst_index)`:
/// - `(Elite)Prone(PrimaryFireFLH|SecondaryFireFLH|Weapon{W}FLH).Burst{N}`
/// - `(Elite)Deployed(PrimaryFireFLH|SecondaryFireFLH|Weapon{W}FLH).Burst{N}`
fn parse_infantry_burst_flh_key(
    key: &str,
    uses_numbered: bool,
    numbered_count: usize,
) -> Option<(InfantryBurstPosture, bool, usize, usize)> {
    let (elite, rest, burst_index) = split_burst_key(key)?;
    let (posture, stem) = if rest.len() > 5 && rest[..5].eq_ignore_ascii_case("Prone") {
        (InfantryBurstPosture::Prone, &rest[5..])
    } else if rest.len() > 8 && rest[..8].eq_ignore_ascii_case("Deployed") {
        (InfantryBurstPosture::Deployed, &rest[8..])
    } else {
        return None;
    };
    let weapon_slot = parse_weapon_slot_stem(stem, uses_numbered, numbered_count)?;
    Some((posture, elite, weapon_slot, burst_index))
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;
    use crate::util::save_codec;

    fn offsets<'a>(processed: &'a ProcessedRulesLayers, name: &str) -> &'a WeaponOffsets {
        processed
            .weapon_slot_states()
            .find(|(_, id, _)| *id == name)
            .unwrap()
            .2
            .offsets()
    }

    fn pair(record: WeaponSlotGeometry) -> (i32, i32) {
        (record.barrel_length, record.barrel_thickness)
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_barrels_survive_saved_type_state() {
        let Some((root, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let processed = RulesLayerStack::new(root)
            .process_with_fixed_art(&art)
            .unwrap();
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&processed).unwrap()).unwrap();
        // Physical ARTMD inputs reach the native legacy-slot reader, even
        // for a civilian truck without an active WeaponType pointer.
        for state in [&processed, &restored] {
            for (name, expected) in [
                ("NALASR", (200, 48)),
                ("TRUCKA", (192, 0)),
                ("TRUCKB", (192, 0)),
            ] {
                let slots = state
                    .weapon_slot_states()
                    .find(|(_, id, _)| *id == name)
                    .unwrap()
                    .2;
                assert_eq!(slots.turret_count(), 0);
                assert_eq!(pair(slots.offsets().base[0]), expected, "{name} base");
                assert_eq!(pair(slots.offsets().elite[0]), expected, "{name} elite");
            }
        }
    }

    #[test]
    fn barrel_reads_follow_image_count_and_elite_defaults_across_layers() {
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=T\n[T]\nImage=A\nWeaponCount=2\nPrimary=GUN\n",
        ));
        let art = IniFile::from_str(
            "[A]\nPBarrelLength=-7\nPBarrelThickness=11\nElitePBarrelLength=-9\n\
             SBarrelLength=13\nSBarrelThickness=17\nEliteSBarrelThickness=19\n\
             Weapon1BarrelLength=999\n\
             [B]\nWeapon1BarrelLength=29\nWeapon1BarrelThickness=31\nEliteWeapon1BarrelLength=37\n\
             Weapon2BarrelLength=41\nWeapon2BarrelThickness=43\nPBarrelLength=999\n\
             [C]\nWeapon1BarrelLength=-5\nweapon1barrelthickness=999\n",
        );
        let first = layers.process_with_fixed_art(&art).unwrap();
        let legacy = offsets(&first, "T");
        assert_eq!(pair(legacy.base[0]), (-7, 11));
        assert_eq!(pair(legacy.elite[0]), (-9, 11));
        assert_eq!(pair(legacy.base[1]), (13, 17));
        assert_eq!(pair(legacy.elite[1]), (13, 19));
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[T]\nImage=B\nTurretCount=1\n"),
        );
        let second = layers.process_with_fixed_art(&art).unwrap();
        assert_eq!(pair(offsets(&second, "T").elite[0]), (37, 31));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[T]\nImage=C\nWeaponCount=1\nClearAllWeapons=yes\n"),
        );
        let final_state = layers.process_with_fixed_art(&art).unwrap();
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&final_state).unwrap()).unwrap();
        for state in [&final_state, &restored] {
            let slots = state
                .weapon_slot_states()
                .find(|(_, id, _)| *id == "T")
                .unwrap()
                .2;
            assert!(slots.base().iter().all(Option::is_none));
            assert_eq!(pair(slots.offsets().base[0]), (-5, 31));
            assert_eq!(pair(slots.offsets().elite[0]), (-5, 31));
            assert_eq!(pair(slots.offsets().base[1]), (41, 43));
            assert_eq!(pair(slots.offsets().elite[1]), (41, 43));
            assert_eq!(pair(slots.offsets().base[2]), (0, 0));
        }
    }

    #[test]
    fn alternate_flh_gates_read_nullable_art_keys() {
        let mut layers =
            RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nImage=A\n"));
        let art = IniFile::from_str(
            "[A]\nAlternateFLH.OnTurret=no\nAlternateFLH.ApplyVehicle=yes\n\
             [B]\nAlternateFLH.OnTurret=<default>\nAlternateFLH.ApplyVehicle=<default>\n",
        );
        let first = layers.process_with_fixed_art(&art).unwrap();
        let first_offsets = offsets(&first, "T");
        assert_eq!(first_offsets.alternate_flh_on_turret(), Some(false));
        assert_eq!(first_offsets.alternate_flh_apply_vehicle(), Some(true));
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&first).unwrap()).unwrap();
        let restored_offsets = offsets(&restored, "T");
        assert_eq!(restored_offsets.alternate_flh_on_turret(), Some(false));
        assert_eq!(restored_offsets.alternate_flh_apply_vehicle(), Some(true));
        assert!(
            RuleSet::from_processed_rules(&first).unwrap().phobos(),
            "an ART gate key alone turns Phobos on"
        );
        assert!(
            !RuleSet::from_ini(&IniFile::from_str("[General]\n"))
                .unwrap()
                .phobos(),
            "reading a missing gate key does not turn Phobos on"
        );
        assert!(
            RuleSet::from_ini(&IniFile::from_str("[General]\nAlternateFLH.OnTurret=no\n"))
                .unwrap()
                .phobos(),
            "a global gate key alone turns Phobos on"
        );

        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[T]\nImage=B\n"),
        );
        let cleared = layers.process_with_fixed_art(&art).unwrap();
        let cleared_offsets = offsets(&cleared, "T");
        assert_eq!(cleared_offsets.alternate_flh_on_turret(), None);
        assert_eq!(cleared_offsets.alternate_flh_apply_vehicle(), None);
    }

    #[test]
    fn alternate_flh_apply_vehicle_key_alone_turns_phobos_on() {
        let layers = RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nImage=A\n"));
        let art = IniFile::from_str("[A]\nAlternateFLH.ApplyVehicle=yes\n");
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let gates = offsets(&processed, "T");
        assert_eq!(gates.alternate_flh_apply_vehicle(), Some(true));
        assert!(
            RuleSet::from_processed_rules(&processed).unwrap().phobos(),
            "AlternateFLH.ApplyVehicle alone must turn Phobos on"
        );
    }

    fn port(offsets: &WeaponOffsets, port: usize, phobos: bool) -> [i32; 3] {
        let flh = offsets.alternate(port, phobos);
        [flh.forward, flh.lateral, flh.height]
    }

    /// Phobos' `AlternateFLH%u` loop reads the five stock ports with its own
    /// parser, an unset one taking the Weapon[0] coordinate, then runs on
    /// from `AlternateFLH5` until a key sets nothing. Each rules pass that
    /// reads the type appends its ports again; the stock game keeps five
    /// ports, which each pass reads anew.
    #[test]
    fn phobos_alternate_flhs_run_on_and_each_read_appends() {
        const W: [i32; 3] = [1, 2, 3];
        let mut layers =
            RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nImage=A\n"));
        let art = IniFile::from_str(
            "[A]\nPrimaryFireFLH=1,2,3\nAlternateFLH0=10,0,0\nAlternateFLH1=$20,1Ah,0\n\
             AlternateFLH5=50,0,0\nAlternateFLH6=60,0,0\nAlternateFLH7=70,1,2\n\
             AlternateFLH9=90,0,0\n\
             [B]\nAlternateFLH0=15,0,0\nAlternateFLH5=55,0,0\n\
             [C]\nAlternateFLH5=<default>\nAlternateFLH6=99,0,0\n",
        );
        let first = layers.process_with_fixed_art(&art).unwrap();
        assert!(RuleSet::from_processed_rules(&first).unwrap().phobos());
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&first).unwrap()).unwrap();
        for state in [&first, &restored] {
            let offsets = offsets(state, "T");
            assert_eq!(
                offsets.phobos_alternate_flhs,
                [
                    [10, 0, 0],
                    [20, 26, 0],
                    W,
                    W,
                    W,
                    [50, 0, 0],
                    [60, 0, 0],
                    [70, 1, 2]
                ]
            );
            assert_eq!(
                port(offsets, 1, false),
                W,
                "the stock reader rejects `$20,1Ah,0`"
            );
            assert_eq!(port(offsets, 1, true), [20, 26, 0]);
            assert_eq!(port(offsets, 7, true), [70, 1, 2]);
            assert_eq!(
                port(offsets, 8, true),
                [0; 3],
                "the missing AlternateFLH8 ends the ports"
            );
            assert_eq!(
                port(offsets, 9, true),
                [0; 3],
                "a key past the gap is never read"
            );
            assert_eq!(
                port(offsets, 5, false),
                [0; 3],
                "Phobos off keeps the stock five"
            );
        }

        // A game mode that reads T again appends its new image's ports after
        // the first read's: the ninth port is B's AlternateFLH0. The stock
        // five follow the latest read.
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[T]\nImage=B\n"),
        );
        let second = layers.process_with_fixed_art(&art).unwrap();
        let offsets_b = offsets(&second, "T");
        assert_eq!(offsets_b.phobos_alternate_flhs.len(), 8 + 6);
        assert_eq!(port(offsets_b, 0, true), [10, 0, 0]);
        assert_eq!(port(offsets_b, 0, false), [15, 0, 0]);
        assert_eq!(port(offsets_b, 5, true), [50, 0, 0]);
        assert_eq!(port(offsets_b, 8, true), [15, 0, 0]);
        assert_eq!(port(offsets_b, 13, true), [55, 0, 0]);
        assert_eq!(port(offsets_b, 14, true), [0; 3]);
        assert_eq!(offsets_b.alternate5, Some([55, 0, 0]));

        // A cleared `AlternateFLH5` ends a read after its five stock ports.
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[T]\nImage=C\n"),
        );
        let third = layers.process_with_fixed_art(&art).unwrap();
        let offsets_c = offsets(&third, "T");
        assert_eq!(offsets_c.phobos_alternate_flhs.len(), 8 + 6 + 5);
        assert_eq!(offsets_c.phobos_alternate_flhs[14..], [W; 5]);
        assert_eq!(port(offsets_c, 19, true), [0; 3]);
        assert_eq!(offsets_c.alternate5, None);
    }

    /// An unset one of the first five takes the Weapon[0] FLH that the weapon
    /// block left, `Weapon1FLH` on a type with turrets. A later pass without
    /// the type's own section does not read it again, so it appends nothing.
    #[test]
    fn phobos_alternate_flhs_default_to_weapon1_and_skip_passes_without_the_type() {
        const W1: [i32; 3] = [4, 5, 6];
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=T\n[T]\nImage=A\nTurretCount=1\nWeaponCount=1\n",
        ));
        let art = IniFile::from_str(
            "[A]\nPrimaryFireFLH=9,9,9\nWeapon1FLH=4,5,6\nAlternateFLH1=7,0,0\n\
             AlternateFLH5=50,0,0\n",
        );
        let expected = [W1, [7, 0, 0], W1, W1, W1, [50, 0, 0]];
        let first = layers.process_with_fixed_art(&art).unwrap();
        assert_eq!(offsets(&first, "T").phobos_alternate_flhs, expected);
        for kind in [RulesLayerKind::GameMode, RulesLayerKind::Scenario] {
            layers.push(kind, IniFile::from_str("[OTHER]\nStrength=1\n"));
            let later = layers.process_with_fixed_art(&art).unwrap();
            assert_eq!(
                offsets(&later, "T").phobos_alternate_flhs,
                expected,
                "{kind:?}"
            );
        }
    }

    /// The first key after the stock five that sets nothing ends the run,
    /// whatever follows: an empty value, a clearing token or text that is
    /// not three numbers. Without a set `AlternateFLH5`, `AlternateFLH6` is
    /// never read, so it neither adds a port nor turns Phobos on.
    #[test]
    fn phobos_alternate_flhs_end_at_the_first_key_that_sets_nothing() {
        let read = |art: &str| {
            RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nImage=A\n"))
                .process_with_fixed_art(&IniFile::from_str(art))
                .unwrap()
        };
        for (stop, value) in [
            (5, ""),
            (5, "1,2"),
            (6, "none"),
            (6, "<default>"),
            (6, "60,0,x"),
            (7, "<none>"),
        ] {
            let keys: String = (5..9)
                .map(|port| {
                    if port == stop {
                        format!("AlternateFLH{port}={value}\n")
                    } else {
                        format!("AlternateFLH{port}={port}0,0,0\n")
                    }
                })
                .collect();
            let processed = read(&format!("[A]\n{keys}"));
            let offsets = offsets(&processed, "T");
            assert_eq!(
                offsets.phobos_alternate_flhs.len(),
                stop,
                "AlternateFLH{stop}={value}"
            );
            assert_eq!(port(offsets, stop, true), [0; 3]);
        }

        let processed = read("[A]\nAlternateFLH6=60,0,0\n");
        let offsets = offsets(&processed, "T");
        assert!(offsets.alternate5().is_none());
        assert_eq!(offsets.phobos_alternate_flhs, [[0; 3]; 5]);
        assert_eq!(port(offsets, 6, true), [0; 3]);
        assert!(!RuleSet::from_processed_rules(&processed).unwrap().phobos());
    }

    #[test]
    fn ares_extra_barrels_use_the_extension_reader_and_regrow_zeroed() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=T\n[T]\nImage=A\nTurretCount=1\nWeaponCount=19\n",
        ));
        let art = IniFile::from_str(
            "[A]\nWeapon19BarrelLength=$17\nWeapon19BarrelThickness=1Ah\n\
             [B]\nWeapon19BarrelLength=999\n",
        );
        let first = layers.process_with_fixed_art(&art).unwrap();
        let extra = offsets(&first, "T");
        assert_eq!(pair(extra.extra_base[0]), (17, 26));
        assert_eq!(pair(extra.extra_elite[0]), (17, 26));
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[T]\nImage=B\nTurretCount=0\n"),
        );
        let legacy = layers.process_with_fixed_art(&art).unwrap();
        assert_eq!(pair(offsets(&legacy, "T").extra_base[0]), (17, 26));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[T]\nTurretCount=1\nWeaponCount=18\n"),
        );
        let shrunk = layers.process_with_fixed_art(&art).unwrap();
        assert!(offsets(&shrunk, "T").extra_base.is_empty());
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[T]\nImage=MISSING\nWeaponCount=19\n"),
        );
        let regrown = layers.process_with_fixed_art(&art).unwrap();
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&regrown).unwrap()).unwrap();
        assert_eq!(pair(offsets(&restored, "T").extra_base[0]), (0, 0));
        assert_eq!(pair(offsets(&restored, "T").extra_elite[0]), (0, 0));
    }

    #[test]
    fn phobos_off_preserves_primary_despite_numbered_weapons() {
        let rules = IniFile::from_str(
            "[General]\nPhobos=no\n[VehicleTypes]\n0=MW\n[WeaponTypes]\n0=W1\n1=W2\n\
             [W1]\nDamage=10\n[W2]\nDamage=20\n\
             [MW]\nPrimary=W1\nMultiWeapon=yes\nWeaponCount=2\nWeapon1=W2\n",
        );
        let art = IniFile::from_str("[MW]\nPrimaryFireFLH.Burst0=100,0,0\n");
        let rules = RuleSet::from_ini_with_fixed_art_for_test(&rules, &art).unwrap();
        let obj = rules.object("MW").unwrap();
        assert!(!rules.phobos());
        assert!(!obj.multi_weapon);
        assert_eq!(obj.primary(), Some("W1"));
        assert_eq!(obj.burst_flh(0, false, 0), None);
        assert!(parse_burst_flh_key("Weapon1FLH.Burst4294967296", true, 2).is_none());
    }

    #[test]
    fn turret_count_without_weapons_skips_legacy_flh_geometry() {
        let rules_ini = IniFile::from_str(
            "[VehicleTypes]\n0=TURRETED\n[WeaponTypes]\n0=W1\n[W1]\nDamage=10\n\
             [TURRETED]\nImage=TURRETEDART\nTurretCount=1\nWeaponCount=0\nPrimary=W1\n",
        );
        let art_ini = IniFile::from_str(
            "[TURRETEDART]\n\
             PrimaryFireFLH=50,10,20\nSecondaryFireFLH=60,11,21\n\
             PBarrelLength=7\nPBarrelThickness=3\nSBarrelLength=9\nSBarrelThickness=4\n\
             ElitePrimaryFireFLH=70,12,22\n\
             Weapon1FLH=100,20,30\n",
        );
        let processed = RulesLayerStack::new(rules_ini)
            .process_with_fixed_art(&art_ini)
            .unwrap();
        let off = offsets(&processed, "TURRETED");
        assert_eq!(off.weapon(0, false), Flh::default());
        assert_eq!(off.weapon(1, false), Flh::default());
        assert_eq!(off.weapon(0, true), Flh::default());
        assert_eq!(pair(off.base[0]), (0, 0));
        assert_eq!(pair(off.base[1]), (0, 0));
        assert_eq!(pair(off.elite[0]), (0, 0));
        assert_eq!(pair(off.elite[1]), (0, 0));
    }

    #[test]
    fn multi_weapon_without_turret_uses_numbered_weapon_and_burst_flh_layout() {
        let rules_ini = IniFile::from_str(
            "[VehicleTypes]\n0=MW\n1=PLAIN\n\
             [WeaponTypes]\n0=W1\n1=W2\n2=W3\n\
             [W1]\nDamage=10\n\
             [W2]\nDamage=20\n\
             [W3]\nDamage=30\n\
             [MW]\nImage=MWART\nTurretCount=0\nMultiWeapon=yes\nWeaponCount=3\n\
             MultiWeapon.SelectCount=3\nMultiWeapon.IsSecondary=1,2\n\
             Weapon1=W1\nWeapon2=W2\nWeapon3=W3\nEliteWeapon1=W3\n\
             [PLAIN]\nImage=PLAINART\nTurretCount=0\nPrimary=W1\nSecondary=W2\n",
        );
        let art_ini = IniFile::from_str(
            "[MWART]\n\
             Weapon1FLH=100,20,30\n\
             Weapon2FLH=110,25,35\n\
             Weapon3FLH=120,30,40\n\
             Weapon1FLH.Burst0=101,11,31\n\
             Weapon1FLH.Burst1=102,-12,32\n\
             Weapon01FLH.Burst0=901,901,901\n\
             Weapon1FLH.Burst01=902,902,902\n\
             中文Key.Burst0=903,903,903\n\
             EliteWeapon1FLH.Burst0=201,21,41\n\
             PrimaryFireFLH.Burst0=999,999,999\n\
             [PLAINART]\n\
             PrimaryFireFLH=50,10,20\n\
             PrimaryFireFLH.Burst0=51,11,21\n\
             SecondaryFireFLH.Burst0=60,20,30\n\
             SecondaryFireFLH.Burst1=62,22,32\n\
             PrimaryFireFLH.Burst3=53,13,23\n\
             ElitePrimaryFireFLH.Burst0=71,31,41\n\
             ElitePrimaryFireFLH.Burst1=72,32,42\n\
             Weapon1FLH.Burst0=888,888,888\n",
        );
        let processed = RulesLayerStack::new(rules_ini.clone())
            .process_with_fixed_art(&art_ini)
            .unwrap();
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&processed).unwrap()).unwrap();

        for state in [&processed, &restored] {
            let mw_slots = state
                .weapon_slot_states()
                .find(|(_, id, _)| *id == "MW")
                .unwrap()
                .2;
            assert!(mw_slots.multi_weapon());
            assert_eq!(mw_slots.multi_weapon_select_count(), 3);
            assert_eq!(mw_slots.multi_weapon_is_secondary(), &[1, 2]);
            assert_eq!(mw_slots.base()[0].as_deref(), Some("W1"));
            assert_eq!(mw_slots.base()[1].as_deref(), Some("W2"));
            assert_eq!(mw_slots.base()[2].as_deref(), Some("W3"));
            assert_eq!(mw_slots.elite()[0].as_deref(), Some("W3"));

            let mw_off = mw_slots.offsets();
            assert_eq!(mw_off.weapon(0, false), Flh::from([100, 20, 30]));
            assert_eq!(mw_off.weapon(1, false), Flh::from([110, 25, 35]));
            assert_eq!(mw_off.weapon(2, false), Flh::from([120, 30, 40]));
            assert_eq!(
                mw_off.burst_flh(0, false, 0),
                Some(Flh::from([101, 11, 31]))
            );
            assert_eq!(
                mw_off.burst_flh(0, false, 1),
                Some(Flh::from([102, -12, 32]))
            );
            assert_eq!(mw_off.burst_flh(0, true, 0), Some(Flh::from([201, 21, 41])));
            // Omitted EliteWeapon1FLH.Burst1 inherits Weapon1FLH.Burst1.
            assert_eq!(
                mw_off.burst_flh(0, true, 1),
                Some(Flh::from([102, -12, 32]))
            );
            // Unauthored burst slot returns None.
            assert_eq!(mw_off.burst_flh(0, false, 2), None);

            let plain_off = offsets(state, "PLAIN");
            assert_eq!(
                plain_off.burst_flh(0, false, 0),
                Some(Flh::from([51, 11, 21]))
            );
            // An elite-only Burst1 pushes the zero coordinate into the base row.
            assert_eq!(plain_off.burst_flh(0, false, 1), Some(Flh::from([0, 0, 0])));
            assert_eq!(
                plain_off.burst_flh(1, false, 1),
                Some(Flh::from([62, 22, 32]))
            );
            assert_eq!(
                plain_off.burst_flh(0, true, 0),
                Some(Flh::from([71, 31, 41]))
            );
            assert_eq!(
                plain_off.burst_flh(0, true, 1),
                Some(Flh::from([72, 32, 42]))
            );
            assert_eq!(
                plain_off.burst_flh(1, true, 1),
                Some(Flh::from([62, 22, 32]))
            );
            // ParseBurstFLHs stops before the first missing Burst index.
            assert_eq!(plain_off.burst_flh(0, false, 3), None);
            assert_eq!(plain_off.burst_flh(0, true, 3), None);
        }

        let rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
        assert!(
            rules.phobos(),
            "MultiWeapon keys must open the Phobos switch"
        );
        let mw = rules.object("MW").unwrap();
        assert!(mw.uses_multi_weapon(true));
        assert!(!mw.uses_multi_weapon(false));
        assert_eq!(mw.multi_weapon_select_count(), 3);
        assert!(!mw.multi_weapon_is_secondary(0));
        assert!(mw.multi_weapon_is_secondary(1));
        assert!(mw.multi_weapon_is_secondary(2));

        // A later INI layer clearing a previously authored Burst.FLH removes it.
        let mut layered = RulesLayerStack::new(rules_ini);
        layered.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[MW]\nImage=MWCLEAR\n"),
        );
        let clear_art = IniFile::from_str(
            "[MWART]\n\
             Weapon1FLH.Burst0=101,11,31\n\
             [MWCLEAR]\n\
             Weapon1FLH.Burst0=<none>\n",
        );
        let cleared = layered.process_with_fixed_art(&clear_art).unwrap();
        assert_eq!(offsets(&cleared, "MW").burst_flh(0, false, 0), None);
    }

    #[test]
    fn phobos_infantry_prone_and_deployed_flh_and_burst_keys() {
        let rules_ini = IniFile::from_str(
            "[InfantryTypes]\n0=GI\n1=MWINF\n\
             [VehicleTypes]\n0=TANK\n\
             [WeaponTypes]\n0=W1\n1=W2\n\
             [W1]\nDamage=10\n[W2]\nDamage=20\n\
             [GI]\nImage=GIART\nPrimary=W1\nSecondary=W2\n\
             [MWINF]\nImage=MWINFART\nMultiWeapon=yes\nWeaponCount=2\nWeapon1=W1\nWeapon2=W2\n\
             [TANK]\nImage=GIART\nPrimary=W1\nSecondary=W2\n",
        );
        let art_ini = IniFile::from_str(
            "[GIART]\n\
             PrimaryFireFLH=10,20,30\n\
             PronePrimaryFireFLH=11,21,5\n\
             ProneSecondaryFireFLH=12,22,6\n\
             DeployedPrimaryFireFLH=14,24,8\n\
             DeployedSecondaryFireFLH=15,25,9\n\
             PrimaryFireFLH.Burst0=100,10,30\n\
             PronePrimaryFireFLH.Burst0=110,11,5\n\
             ElitePronePrimaryFireFLH.Burst0=111,12,6\n\
             PronePrimaryFireFLH.Burst2=112,12,7\n\
             ProneSecondaryFireFLH.Burst1=113,13,8\n\
             DeployedPrimaryFireFLH.Burst0=120,13,8\n\
             EliteDeployedSecondaryFireFLH.Burst0=61,62,63\n\
             PronePrimaryFireFLH.Burst01=999,999,999\n\
             中文PronePrimaryFireFLH.Burst0=888,888,888\n\
             [MWINFART]\n\
             ProneWeapon1FLH.Burst0=201,1,2\n\
             DeployedWeapon2FLH.Burst0=200,2,3\n\
             EliteDeployedWeapon2FLH.Burst1=202,3,4\n",
        );

        let processed = RulesLayerStack::new(rules_ini.clone())
            .process_with_fixed_art(&art_ini)
            .unwrap();
        let restored: ProcessedRulesLayers =
            save_codec::deserialize(&save_codec::serialize(&processed).unwrap()).unwrap();

        for state in [&processed, &restored] {
            let gi = offsets(state, "GI");
            assert!(gi.infantry_phobos_flh().is_some());
            // Simple FLH: standing returns None; prone/deployed resolve the same
            // four keys for rookie and elite (Phobos has no elite simple keys).
            assert_eq!(gi.infantry_simple_flh(0, false, false), None);
            assert_eq!(
                gi.infantry_simple_flh(0, false, true),
                Some(Flh::from([11, 21, 5]))
            );
            assert_eq!(
                gi.infantry_simple_flh(1, false, true),
                Some(Flh::from([12, 22, 6]))
            );
            // Deployed takes precedence over prone when both are true.
            assert_eq!(
                gi.infantry_simple_flh(0, true, true),
                Some(Flh::from([14, 24, 8]))
            );
            assert_eq!(
                gi.infantry_simple_flh(1, true, false),
                Some(Flh::from([15, 25, 9]))
            );
            assert_eq!(gi.infantry_simple_flh(2, true, false), None);

            // Burst FLH: standing -> ordinary; prone -> prone table; deployed -> deployed table.
            assert_eq!(
                gi.infantry_burst_flh(0, false, 0, false, false),
                Some(Flh::from([100, 10, 30]))
            );
            assert_eq!(
                gi.infantry_burst_flh(0, false, 0, false, true),
                Some(Flh::from([110, 11, 5]))
            );
            assert_eq!(
                gi.infantry_burst_flh(0, true, 0, false, true),
                Some(Flh::from([111, 12, 6]))
            );
            assert_eq!(
                gi.infantry_burst_flh(0, false, 0, true, true),
                Some(Flh::from([120, 13, 8]))
            );
            // Deployed burst table is non-empty, so an unauthored burst index
            // returns None (letting GetSimpleFLH handle it) rather than
            // falling through to ordinary standing burst FLH.
            assert_eq!(gi.infantry_burst_flh(0, false, 1, true, false), None);
            // Missing Burst1 stops the run; Burst2 and Burst1 without Burst0
            // are never read.
            assert_eq!(gi.infantry_burst_flh(0, false, 2, false, true), None);
            assert_eq!(gi.infantry_burst_flh(1, false, 1, false, true), None);
            // An elite-only index pushes the zero coordinate into the base row.
            assert_eq!(
                gi.infantry_burst_flh(1, false, 0, true, false),
                Some(Flh::from([0, 0, 0]))
            );
            assert_eq!(
                gi.infantry_burst_flh(1, true, 0, true, false),
                Some(Flh::from([61, 62, 63]))
            );

            // MultiWeapon infantry parses numbered ProneWeaponN / DeployedWeaponN burst keys.
            let mwinf = offsets(state, "MWINF");
            assert_eq!(
                mwinf.infantry_burst_flh(0, false, 0, false, true),
                Some(Flh::from([201, 1, 2]))
            );
            assert_eq!(
                mwinf.infantry_burst_flh(1, true, 1, true, false),
                Some(Flh::from([202, 3, 4]))
            );

            // Non-infantry types sharing the same ART section never read InfantryTypeExt keys.
            let tank = offsets(state, "TANK");
            assert!(tank.infantry_phobos_flh().is_none());
        }

        // Clearing every authored key on a later INI layer collapses infantry_phobos_flh to None.
        let mut layered =
            RulesLayerStack::new(IniFile::from_str("[InfantryTypes]\n0=GI\n[GI]\nImage=A\n"));
        layered.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[GI]\nImage=B\n"),
        );
        let clear_art = IniFile::from_str(
            "[A]\nPronePrimaryFireFLH=11,21,5\nPronePrimaryFireFLH.Burst0=110,11,5\n\
             [B]\nPronePrimaryFireFLH=<none>\nPronePrimaryFireFLH.Burst0=<none>\n",
        );
        let cleared = layered.process_with_fixed_art(&clear_art).unwrap();
        assert!(offsets(&cleared, "GI").infantry_phobos_flh().is_none());

        // Phobos=no keeps InfantryTypeExt keys inactive.
        let phobos_off = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[General]\nPhobos=no\n[InfantryTypes]\n0=GI\n[GI]\nImage=GIART\n"),
            &art_ini,
        )
        .unwrap();
        assert!(!phobos_off.phobos());
        assert!(
            phobos_off
                .object("GI")
                .unwrap()
                .infantry_phobos_flh()
                .is_none()
        );

        // Posture precedence & cross-weapon isolation:
        // 1) Standing PrimaryFireFLH.Burst0 must NOT shadow PronePrimaryFireFLH
        //    when prone has no burst entries for slot 0.
        // 2) Deployed + prone with no deployed burst entries must NOT fall into
        //    prone burst entries; it yields to DeployedPrimaryFireFLH.
        // 3) Once prone, only the prone table is consulted: a slot 1 prone burst
        //    does not make slot 0 fall back to standing PrimaryFireFLH.Burst0.
        let edge_rules = IniFile::from_str(
            "[InfantryTypes]\n0=A\n1=B\n\
             [A]\nImage=AART\n[B]\nImage=BART\n",
        );
        let edge_art = IniFile::from_str(
            "[AART]\n\
             PrimaryFireFLH.Burst0=100,0,50\n\
             PronePrimaryFireFLH=100,0,10\n\
             DeployedPrimaryFireFLH=100,0,90\n\
             ProneSecondaryFireFLH.Burst0=200,0,15\n\
             [BART]\n\
             PrimaryFireFLH.Burst0=100,0,50\n\
             ProneSecondaryFireFLH.Burst0=200,0,15\n",
        );
        let edge_processed = RulesLayerStack::new(edge_rules)
            .process_with_fixed_art(&edge_art)
            .unwrap();
        let a = offsets(&edge_processed, "A");
        // Standing still gets PrimaryFireFLH.Burst0.
        assert_eq!(
            a.infantry_burst_flh(0, false, 0, false, false),
            Some(Flh::from([100, 0, 50]))
        );
        // Prone has PronePrimaryFireFLH -> burst lookup returns None so simple FLH wins.
        assert_eq!(a.infantry_burst_flh(0, false, 0, false, true), None);
        assert_eq!(
            a.infantry_simple_flh(0, false, true),
            Some(Flh::from([100, 0, 10]))
        );
        // Deployed + prone has DeployedPrimaryFireFLH and no deployed burst ->
        // must NOT fall into prone burst; yields to DeployedPrimaryFireFLH.
        assert_eq!(a.infantry_burst_flh(0, false, 0, true, true), None);
        assert_eq!(a.infantry_burst_flh(1, false, 0, true, true), None);
        assert_eq!(
            a.infantry_simple_flh(0, true, true),
            Some(Flh::from([100, 0, 90]))
        );
        // Unit B has ProneSecondaryFireFLH.Burst0 (slot 1) only. Prone still
        // always uses the prone table, so slot 0 answers None instead of
        // standing PrimaryFireFLH.Burst0, and slot 1 resolves its prone burst.
        let b = offsets(&edge_processed, "B");
        assert_eq!(
            b.infantry_burst_flh(0, false, 0, false, false),
            Some(Flh::from([100, 0, 50]))
        );
        assert_eq!(b.infantry_burst_flh(0, false, 0, false, true), None);
        assert_eq!(
            b.infantry_burst_flh(1, false, 0, false, true),
            Some(Flh::from([200, 0, 15]))
        );
        assert_eq!(
            b.infantry_burst_flh(1, true, 0, false, true),
            Some(Flh::from([200, 0, 15]))
        );
        assert_eq!(b.infantry_burst_flh(0, false, 0, true, true), None);
    }

    #[test]
    fn phobos_infantry_posture_without_posture_keys_never_uses_standing_burst_table() {
        let rules_ini = IniFile::from_str(
            "[InfantryTypes]\n0=GI\n[WeaponTypes]\n0=W1\n[GI]\nImage=GIART\nPrimary=W1\n",
        );
        let art_ini = IniFile::from_str(
            "[GIART]\n\
             PrimaryFireFLH=10,20,30\n\
             PrimaryFireFLH.Burst0=100,10,50\n",
        );
        let processed = RulesLayerStack::new(rules_ini)
            .with_phobos_setting(crate::util::extension_setting::ExtensionSetting::On)
            .process_with_fixed_art(&art_ini)
            .unwrap();
        let gi = offsets(&processed, "GI");
        assert!(
            gi.infantry_phobos_flh().is_none(),
            "no posture key is authored"
        );
        assert_eq!(
            gi.infantry_burst_flh(0, false, 0, false, false),
            Some(Flh::from([100, 10, 50])),
            "standing infantry still uses the ordinary Burst.FLH table"
        );
        // Deployed and prone infantry select their empty posture vectors and
        // fall through to simple/weapon FLH, never to standing Burst0.
        assert_eq!(gi.infantry_burst_flh(0, false, 0, true, false), None);
        assert_eq!(gi.infantry_burst_flh(0, false, 0, false, true), None);
        assert_eq!(gi.infantry_burst_flh(0, true, 0, true, false), None);
        assert_eq!(gi.infantry_burst_flh(0, true, 0, false, true), None);
        assert_eq!(gi.infantry_simple_flh(0, true, false), None);
        assert_eq!(gi.infantry_simple_flh(0, false, true), None);
    }
}
