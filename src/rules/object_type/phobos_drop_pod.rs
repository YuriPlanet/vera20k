//! Phobos `DroppodTypeClass` values on a non-Building TechnoType.
//!
//! `TechnoTypeExt::LoadFromINI` creates a `DroppodType` for every
//! non-Building type and reads its `DropPod.*` keys after the stock body
//! (`src/Ext/TechnoType/Body.cpp`); a BuildingType resets it. Each field is
//! unset until a reached Rules pass authors its key, and resolution then falls
//! back to the Ares/stock DropPod globals.

use crate::rules::ini_parser::IniSection;
use crate::rules::superweapon_type::AresDropPodGlobalRules;
use crate::util::native_x87::NativeF64Bits;

/// One `Nullable<AnimTypeClass*>` / `Nullable<WeaponTypeClass*>` /
/// `Nullable<SHPStruct*>` read. Phobos' `Nullable::Read` keeps an absent key,
/// resets on `<default>` (so `Get(global)` falls back) and stores an explicit
/// null for `none`; those are two different results and need three states.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum NullableName {
    /// `<default>`: reset to the global fallback.
    Default,
    /// `none` / `<none>`: an explicit null.
    Cleared,
    Value(String),
}

impl NullableName {
    fn resolve<'a>(&'a self, fallback: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::Default => fallback,
            Self::Cleared => None,
            Self::Value(value) => Some(value),
        }
    }
}

/// `DroppodTypeClass::LoadFromINI` reads these keys in this order:
/// Angle, AtmosphereEntry, GroundAnim, AirImage, Height, Puff, Speed,
/// Trailer, Trailer.SpawnDelay, Trailer.Attached, Weapon,
/// Weapon.HitLandOnly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosDropPod {
    /// `DropPod.Angle=`: a `Valueable<double>`, no clamp. Stored as the
    /// native double bits so the rules value is hashable and byte-exact.
    angle: Option<NativeF64Bits>,
    /// `DropPod.AtmosphereEntry=`: an anim type. `Default` falls back to the
    /// Ares global, `Cleared` suppresses it.
    atmosphere_entry: Option<NullableName>,
    /// `DropPod.GroundAnim=`: an anim list. A present non-empty list replaces
    /// the old one; items 0 and 1 are the normal and OutOfMap animations (a
    /// one-item list uses item 0 for both).
    ground_anim: Option<Vec<String>>,
    /// `DropPod.AirImage=`: the SHP an Infantry draws while the pod flies.
    /// Unset or `Default` uses `POD`; `Cleared` draws nothing.
    air_image: Option<NullableName>,
    /// `DropPod.Height=`
    height: Option<i32>,
    /// `DropPod.Puff=`
    puff: Option<NullableName>,
    /// `DropPod.Speed=`
    speed: Option<i32>,
    /// `DropPod.Trailer=`
    trailer: Option<NullableName>,
    /// `DropPod.Trailer.SpawnDelay=` in game frames.
    trailer_spawn_delay: Option<i32>,
    /// `DropPod.Trailer.Attached=`
    trailer_attached: Option<bool>,
    /// `DropPod.Weapon=`
    weapon: Option<NullableName>,
    /// `DropPod.Weapon.HitLandOnly=`
    weapon_hit_land_only: Option<bool>,
}

/// One type's resolved DropPod values: its own `DropPod.*` overrides over the
/// Ares/stock globals.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedDropPod<'a> {
    pub angle: NativeF64Bits,
    pub height: i32,
    pub speed: i32,
    pub atmosphere_entry: Option<&'a str>,
    pub ground_anim: [Option<&'a str>; 2],
    pub puff: Option<&'a str>,
    /// `None` leaves the stock `SMOKEY` fallback to the caller, which checks
    /// that the anim type exists; `Some(None)` is an explicit clearing.
    pub trailer: Option<Option<&'a str>>,
    pub trailer_spawn_delay: i32,
    pub trailer_attached: bool,
    pub weapon: Option<&'a str>,
    pub weapon_hit_land_only: bool,
}

impl<'a> ResolvedDropPod<'a> {
    /// The Ares/stock defaults alone, for a type the rules do not hold.
    pub fn from_globals(globals: &'a AresDropPodGlobalRules) -> Self {
        let locomotor = &globals.locomotor;
        Self {
            angle: locomotor.angle,
            height: locomotor.height,
            speed: locomotor.speed,
            atmosphere_entry: locomotor.atmosphere_entry.as_deref(),
            ground_anim: [
                locomotor.anims.first().map(String::as_str),
                locomotor.anims.get(1).map(String::as_str),
            ],
            puff: locomotor.puff.as_deref(),
            trailer: match &globals.trailer {
                Some(trailer) => Some(trailer.as_deref()),
                None => None,
            },
            trailer_spawn_delay: 6,
            trailer_attached: false,
            weapon: locomotor.weapon.as_deref(),
            weapon_hit_land_only: false,
        }
    }
}

impl PhobosDropPod {
    /// Read one Rules pass. An absent key retains the current field, as the
    /// `Valueable`/`Nullable` readers do.
    pub(crate) fn read_pass(&mut self, raw: &IniSection, ground_anim: Option<Vec<String>>) {
        self.angle = raw
            .read_phobos_nullable_double(
                "DropPod.Angle",
                self.angle.map(|bits| f64::from_bits(bits.bits())),
            )
            .map(|angle| NativeF64Bits::from_bits(angle.to_bits()));
        self.atmosphere_entry = read_nullable_name(raw, "DropPod.AtmosphereEntry")
            .or_else(|| self.atmosphere_entry.clone());
        // Phobos replaces the list only when the read list is non-empty; an
        // empty `DropPod.GroundAnim=` leaves the previous value (and so the
        // global fallback) in place.
        if let Some(ground_anim) = ground_anim
            && !ground_anim.is_empty()
        {
            self.ground_anim = Some(ground_anim);
        }
        self.air_image =
            read_nullable_name(raw, "DropPod.AirImage").or_else(|| self.air_image.clone());
        self.height = raw.read_phobos_nullable_int("DropPod.Height", self.height);
        self.puff = read_nullable_name(raw, "DropPod.Puff").or_else(|| self.puff.clone());
        self.speed = raw.read_phobos_nullable_int("DropPod.Speed", self.speed);
        self.trailer = read_nullable_name(raw, "DropPod.Trailer").or_else(|| self.trailer.clone());
        self.trailer_spawn_delay = {
            // `Valueable<int>`: a clearing token or a failed read keeps the
            // current value, and 6 is the native default.
            let delay = raw.read_phobos_int(
                "DropPod.Trailer.SpawnDelay",
                self.trailer_spawn_delay.unwrap_or(6),
            );
            (delay != 6).then_some(delay)
        };
        self.trailer_attached = {
            // `Valueable<bool>`, default false.
            let attached = raw.read_phobos_bool(
                "DropPod.Trailer.Attached",
                self.trailer_attached.unwrap_or(false),
            );
            attached.then_some(true)
        };
        self.weapon = read_nullable_name(raw, "DropPod.Weapon").or_else(|| self.weapon.clone());
        self.weapon_hit_land_only = {
            // `Valueable<bool>`, default false.
            let hit_land_only = raw.read_phobos_bool(
                "DropPod.Weapon.HitLandOnly",
                self.weapon_hit_land_only.unwrap_or(false),
            );
            hit_land_only.then_some(true)
        };
    }

    /// True when any override changes what the type resolves to. `<default>`
    /// alone behaves like an absent key (both use the global), so it must not
    /// make an otherwise stock game enter the config-hash domain.
    pub(crate) fn is_custom(&self) -> bool {
        let name_custom = |name: &Option<NullableName>| {
            matches!(name, Some(NullableName::Cleared | NullableName::Value(_)))
        };
        self.angle.is_some()
            || name_custom(&self.atmosphere_entry)
            || self.ground_anim.is_some()
            || name_custom(&self.air_image)
            || self.height.is_some()
            || name_custom(&self.puff)
            || self.speed.is_some()
            || name_custom(&self.trailer)
            || self.trailer_spawn_delay.is_some()
            || self.trailer_attached.is_some()
            || name_custom(&self.weapon)
            || self.weapon_hit_land_only.is_some()
    }

    /// The SHP an Infantry draws while this type's pod flies. Unset and
    /// `<default>` use `POD`; `none` draws nothing.
    pub fn air_image(&self) -> Option<&str> {
        match &self.air_image {
            None | Some(NullableName::Default) => Some("POD"),
            Some(NullableName::Cleared) => None,
            Some(NullableName::Value(image)) => Some(image),
        }
    }

    /// This type's values over `globals`.
    pub fn resolve<'a>(&'a self, globals: &'a AresDropPodGlobalRules) -> ResolvedDropPod<'a> {
        let locomotor = &globals.locomotor;
        let ground_anim = match &self.ground_anim {
            Some(anims) => {
                [anims.first(), anims.get(1).or(anims.first())].map(|anim| anim.map(String::as_str))
            }
            None => [
                locomotor.anims.first().map(String::as_str),
                locomotor.anims.get(1).map(String::as_str),
            ],
        };
        let global_trailer = match &globals.trailer {
            Some(trailer) => Some(trailer.as_deref()),
            None => None,
        };
        ResolvedDropPod {
            angle: self.angle.unwrap_or(locomotor.angle),
            height: self.height.unwrap_or(locomotor.height),
            speed: self.speed.unwrap_or(locomotor.speed),
            atmosphere_entry: self
                .atmosphere_entry
                .as_ref()
                .map_or(locomotor.atmosphere_entry.as_deref(), |anim| {
                    anim.resolve(locomotor.atmosphere_entry.as_deref())
                }),
            ground_anim,
            puff: self
                .puff
                .as_ref()
                .map_or(locomotor.puff.as_deref(), |anim| {
                    anim.resolve(locomotor.puff.as_deref())
                }),
            trailer: match &self.trailer {
                None | Some(NullableName::Default) => global_trailer,
                Some(NullableName::Cleared) => Some(None),
                Some(NullableName::Value(trailer)) => Some(Some(trailer.as_str())),
            },
            // Phobos divides the frame counter by this value; a non-positive
            // delay would crash there. VERA refuses it instead of panicking.
            trailer_spawn_delay: self.trailer_spawn_delay.unwrap_or(6).max(1),
            trailer_attached: self.trailer_attached.unwrap_or(false),
            weapon: self
                .weapon
                .as_ref()
                .map_or(locomotor.weapon.as_deref(), |weapon| {
                    weapon.resolve(locomotor.weapon.as_deref())
                }),
            weapon_hit_land_only: self.weapon_hit_land_only.unwrap_or(false),
        }
    }
}

/// A Phobos nullable string read: absent keeps the field, `<default>` resets
/// to the global fallback, `none` clears it, anything else sets it.
fn read_nullable_name(raw: &IniSection, key: &str) -> Option<NullableName> {
    let name = raw.read_name(key, 0x800)?;
    if name.eq_ignore_ascii_case("<default>") {
        Some(NullableName::Default)
    } else if crate::rules::ini_parser::is_native_none_type_name(name) {
        Some(NullableName::Cleared)
    } else {
        Some(NullableName::Value(name.to_owned()))
    }
}
