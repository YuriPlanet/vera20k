//! TerrainTypeClass data read from layered RULESMD sections.
//!
//! Distinct from `terrain_rules` (which parses LAND types like Clear/Rough/Water).
//! These are per-object-type definitions for terrain decorations — currently
//! bound terrain objects contribute their theater-selected occupation byte to
//! resolved terrain. Animation fields drive retained Terrain AI, including
//! the TIBTRE (Tiberium Tree) midpoint's forced ore spread.

use crate::rules::foundation;
use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::NativeF32Bits;

/// The stock forest-fire Rules keys gamemd reads but never consumes; Ares
/// 3.0's terrain fire (`sim::terrain_fire`) is their consumer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ForestFireRules {
    /// `[AudioVisual] TreeFire=` (TypeList<AnimTypeClass*>, ReadAudioVisual
    /// `0x0066AFC8`; constructor empty, an empty read retains it), the anims
    /// `TerrainClass::Catch_Fire @ 0x0071C5B0` picks from.
    pub tree_fire: Vec<String>,
    /// `[General] TreeFlammability=` (Rules+0x588; the constructor stores
    /// 0.1 at `0x00665D9C`, ReadGeneral `0x0066EC08` retains the current
    /// value): the chance a burning tree sets each unburnt neighbour alight.
    pub tree_flammability: crate::util::native_x87::NativeF64Bits,
}

impl Default for ForestFireRules {
    fn default() -> Self {
        Self {
            tree_fire: Vec::new(),
            tree_flammability: crate::util::native_x87::NativeF64Bits::from_bits(
                0x3FB9_9999_9999_999A,
            ),
        }
    }
}

/// Type-class data for a terrain object (e.g. `[TIBTRE01]`).
///
/// Fields consumed by terrain occupation, damage and animation. Other terrain
/// mechanisms retain their existing gaps; this is not the complete native type.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerrainObjectType {
    /// Section name, e.g. "TIBTRE01".
    pub name: String,
    /// ObjectType ImageFile+1F8 and Theater+22C, retained by the process reader.
    image_file: String,
    theater: bool,
    /// Inherited `ObjectTypeClass::ReadINI @ 0x005F92D0` AlphaImage buffer
    /// (`+0x213`, `char[25]`), separate from TerrainType art metadata.
    pub alpha_image: String,
    /// ObjectTypeCtor5F7140 starts at-1. The process owner resolves only this
    /// Terrain member's reached Rules reads through ObjectRead5F93C1..5F9403.
    ambient_sound: Option<String>,
    /// Inherited IsLogic, initialized by TerrainType ctor71DB1E and cleared
    /// by the reached IsVeinhole post-read71DF05. It is not an INI key.
    is_logic: bool,
    /// `SpawnsTiberium=yes` — periodically spawns ore in adjacent cells.
    pub spawns_tiberium: bool,
    /// `IsAnimated=yes` — required gate for SpawnsTiberium logic.
    pub is_animated: bool,
    /// Signed logic frames per animation step; native ReadInt stores without clamps.
    pub animation_rate: i32,
    /// Native ReadDouble/FSTP-float result, preserved without micros quantization.
    pub animation_probability: NativeF32Bits,
    /// Inherited `Armor=`. TerrainTypeClass constructor defaults to Wood.
    /// Kept as authored text for diagnostics; gameplay uses `armor_id()`.
    pub armor: String,
    armor_id: crate::rules::armor::ArmorId,
    /// Inherited `Strength=`. The constructor value and explicit -1 resolve
    /// through `[General] TreeStrength` after successful ObjectType ReadINI.
    pub strength: i32,
    /// Inherited `Immune=`. Stock TIBTRE sets this, blocking normal terrain damage.
    pub immune: bool,
    /// Inherited `LegalTarget=`. `IsVeinhole=yes` force-enables it in gamemd.
    pub legal_target: bool,
    /// `IsFlammable`: `TerrainTypeClass::ReadINI @ 0x0071DEA0` passes the
    /// current `+0x2B2` byte to `CCINIClass::ReadBool @ 0x005295F0` at
    /// `0x0071DF56`; `TerrainTypeClass::Constructor @ 0x0071DA80` defaults it
    /// to false.
    pub is_flammable: bool,
    /// Inherited `Bombable=` (`+0x22E`): ObjectTypeClass::ReadINI's
    /// ReadBool over the constructor's 1 (`0x005F9417..0x005F9431`). No
    /// retail TerrainType sets it, so a Crazy Ivan may bomb every one.
    pub bombable: bool,
    /// Inherited `Insignificant=`. TerrainTypeClass constructor defaults true.
    pub insignificant: bool,
    /// Inherited `RadarInvisible=`. TerrainTypeClass constructor defaults true.
    pub radar_invisible: bool,
    /// TerrainTypeClass constructor `0x0071DA80` clears +0x29C..+0x29E.
    /// Each successful TerrainTypeClass::ReadINI pass `0x0071DEA0` replaces
    /// this with Image frame 0's SHP header RGB before reading `RadarColor`.
    /// GenerateTerrainPreview641602 uses this RGB for a Terrain ground head.
    pub radar_color: [u8; 3],
    /// Ordered per-pass inputs projected from NativeRulesProcessOwner until
    /// the terrain asset binder applies the deferred SHP-derived defaults.
    /// `radar_color` remains the only final typed value.
    #[serde(skip)]
    pub(crate) radar_color_read_passes: Vec<TerrainRadarColorReadPass>,
    /// `WaterBound=`.
    pub water_bound: bool,
    /// `IsVeinhole=`; when true, gamemd also forces `LegalTarget=true`.
    pub is_veinhole: bool,
    /// Raw `TemperateOccupationBits=` ReadInt, including signed/high bits.
    pub temperate_occupation_bits: i32,
    /// Raw `SnowOccupationBits=` ReadInt, including signed/high bits.
    pub snow_occupation_bits: i32,
    /// Art `Foundation=`. Defaults to 1x1 until art.ini merge patches it.
    pub foundation: String,
    /// Phobos `TerrainTypeExt`'s five `SpawnsTiberium.*` fields. Always present
    /// for layered parsing; [`crate::rules::ruleset::RuleSet::phobos`] decides
    /// whether the spawner consumes them. With the switch off the stock
    /// spawner keeps its own-cell-neighbour spread and Riparius fallback.
    #[serde(default = "PhobosSpawnsTiberium::ctor")]
    pub spawns_tiberium_ext: PhobosSpawnsTiberium,
    /// Phobos `TerrainTypeExt`'s animated-terrain and destroy-effect fields.
    /// Read in the same pass as `spawns_tiberium_ext`; the per-game Phobos
    /// switch decides whether the simulation consumes them.
    #[serde(default = "PhobosTerrainExt::ctor")]
    pub phobos_terrain_ext: PhobosTerrainExt,
    /// Phobos `TerrainTypeExt::IsPassable` (`Nullable<bool>`). `None` takes
    /// `[General] Tibtree.IsPassable` for a `SpawnsTiberium=yes` type and
    /// `Terrain.IsPassable` otherwise (`Extensions/TerrainType/Hooks.Passable.cpp`,
    /// hook `0x71C110`).
    #[serde(default)]
    pub is_passable: Option<bool>,
    /// Phobos `TerrainTypeExt::CanBeBuiltOn` (`Nullable<bool>`). `None` takes
    /// the matching `Tibtree.CanBeBuiltOn`/`Terrain.CanBeBuiltOn` default.
    #[serde(default)]
    pub can_be_built_on: Option<bool>,
    /// Phobos `TerrainTypeExt::HasCrumblingFrames` (`Valueable<bool>`, default
    /// false): a lethal hit starts the collapse frames instead of UnInit'ing
    /// the object in the damage call (`0x71BB2C`).
    #[serde(default)]
    pub has_crumbling_frames: bool,
    /// Phobos `TerrainTypeExt::CrumblingSound` (`ValueableIdx<VocClass>`),
    /// bound from the type's own Rules section and played once when the
    /// collapse starts. `None` is the invalid Voc index.
    #[serde(default)]
    pub crumbling_sound: Option<String>,
    /// TerrainType+2B8 is null after71DAF1, independently of index+298.
    /// ReadINI71DF96 and saved Load71E22D bind that index's static list.
    #[serde(default = "legacy_bound_terrain_field")]
    occupy_list_bound: bool,
    /// A reached resource request, not proof that a physical SHP exists.
    #[serde(default = "legacy_bound_terrain_field")]
    shape_requested: bool,
    /// Phobos `TerrainTypeExt::MinimapColor` (`Nullable<ColorStruct>`): replaces
    /// the terrain object's radar color in
    /// `CellClass_CellColor_TerrainRadarColor @ 0x0047C065`. `None` keeps the
    /// stock terrain-object color.
    #[serde(default)]
    pub minimap_color: Option<[u8; 3]>,
}

fn legacy_bound_terrain_field() -> bool {
    true
}

impl TerrainObjectType {
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_ini_section(name: &str, section: &IniSection) -> Self {
        Self::from_ini_section_with_tree_strength(
            name,
            section,
            crate::rules::ruleset::GeneralRules::default().tree_strength,
        )
    }

    pub fn from_ini_section_with_tree_strength(
        name: &str,
        section: &IniSection,
        tree_strength: i32,
    ) -> Self {
        let mut read_state = TerrainTypeReadState::new();
        let mut image = crate::rules::object_image::ObjectImageState::new(name);
        read_state.read_pass(
            section,
            &crate::rules::ini_parser::IniFile::empty(),
            &mut image,
            crate::rules::object_image::ImageTheater::Uninitialized,
            tree_strength,
        );
        Self::from_retained(name, section, &read_state, &image)
    }

    /// Immutable projection of this family's actual retained body. A late
    /// FindOrAllocate71E2A0 never reads an earlier same-named Rules/ART body.
    pub fn from_retained(
        name: &str,
        section: &IniSection,
        read_state: &TerrainTypeReadState,
        image: &crate::rules::object_image::ObjectImageState,
    ) -> Self {
        let armor = section
            .read_name("Armor", 0x80)
            .unwrap_or("wood")
            .to_ascii_lowercase();
        let animation_probability =
            section.read_double_to_float("AnimationProbability", NativeF32Bits::POSITIVE_ZERO);

        let mut terrain = Self {
            name: name.to_string(),
            image_file: image.image().to_string(),
            theater: image.theater(),
            alpha_image: section.read_object_alpha_image(""),
            ambient_sound: None,
            is_logic: read_state.is_logic,
            spawns_tiberium: section.read_bool("SpawnsTiberium", false),
            is_animated: section.read_bool("IsAnimated", false),
            animation_rate: section.read_int("AnimationRate", 0),
            animation_probability,
            // ObjectType `Armor=` (`0x005F94C8`): ReadString 0x80 ahead of the
            // armor-name lookup, over the constructor's Wood (`0x0071DBB6`).
            armor_id: crate::rules::armor::armor_index(&armor),
            armor,
            strength: read_state.strength,
            immune: section.read_bool("Immune", false),
            legal_target: read_state.legal_target,
            is_flammable: section.read_bool("IsFlammable", false),
            bombable: section.read_bool("Bombable", true),
            insignificant: section.read_bool("Insignificant", true),
            radar_invisible: section.read_bool("RadarInvisible", true),
            radar_color: [0; 3],
            radar_color_read_passes: Vec::new(),
            water_bound: section.read_bool("WaterBound", false),
            is_veinhole: read_state.is_veinhole,
            // TerrainTypeCtor71DAB7/71DABD starts both dwords at7.
            // TerrainTypeReadINI71E079..71E0A0 stores ReadInt directly,
            // without clamps; the shared reader folds prior rule passes.
            temperate_occupation_bits: section.read_int("TemperateOccupationBits", 7),
            snow_occupation_bits: section.read_int("SnowOccupationBits", 7),
            foundation: foundation::FOUNDATION_TABLE[usize::from(read_state.foundation)]
                .name
                .to_string(),
            occupy_list_bound: read_state.has_occupy_list(),
            shape_requested: image.theater() || !image.shp_loads().is_empty(),
            spawns_tiberium_ext: PhobosSpawnsTiberium::ctor(),
            phobos_terrain_ext: PhobosTerrainExt::ctor(),
            is_passable: None,
            can_be_built_on: None,
            has_crumbling_frames: false,
            crumbling_sound: None,
            minimap_color: None,
        };
        read_state.project_into(&mut terrain, image);
        terrain
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn merge_art_foundation(&mut self, foundation_name: &str) {
        self.foundation = foundation::foundation_name(foundation_name).to_string();
    }

    /// Terrain InitTheater71DCD8..71DD3B loads its stored ID and extension.
    /// The fresh non-theater reader71DF9E..71DFC0 loads only ImageFile.SHP;
    /// neither branch follows ART Image redirects or alternate candidates.
    pub fn shape_filename(&self, theater_ext: &str) -> String {
        if self.theater {
            format!("{}.{}", self.name, theater_ext)
        } else {
            format!("{}.SHP", self.image_file)
        }
    }

    /// VERA-only, experimental (`docs/en/picture-model-art.md`): the art
    /// section this type reads its image through (`ImageFile`, else its own
    /// name) and that section's `Picture=`, when it declares one.
    pub fn declared_picture<'a>(
        &self,
        art: &'a crate::rules::art_data::ArtRegistry,
    ) -> Option<(&'a str, &'a crate::rules::art_data::PictureDecl)> {
        art.resolve_declared_picture(&self.name, &self.image_file)
    }

    pub(crate) fn uses_theater_shape(&self) -> bool {
        self.theater
    }

    /// The inherited `ImageFile` buffer; its ART section supplies the Phobos
    /// TerrainType `Palette=`.
    pub fn image_file(&self) -> &str {
        &self.image_file
    }

    pub(crate) fn shape_requested(&self) -> bool {
        self.shape_requested
    }

    pub fn has_occupy_list(&self) -> bool {
        self.occupy_list_bound
    }

    /// TerrainTypeOccupyList71DE40 returns the cached Terrain list, not the
    /// Building list selected by the same ReadFoundation474DA0 token. Original
    /// initializer71D580 builds selectors0..6 as the named rectangles, but
    /// selector7 atB0EED8 is4x2 despite the reader's `3x5` name. The remaining
    /// source is zeroed/unterminated71DA51..75; refuse its execution rather than
    /// inventing Building geometry. An unused retained Type is still valid.
    pub fn occupied_cell_offsets(
        &self,
    ) -> Result<Vec<(i16, i16)>, crate::rules::error::RulesError> {
        if !self.occupy_list_bound {
            return Ok(Vec::new());
        }
        match foundation::foundation_id(&self.foundation) {
            0..=6 => Ok(foundation::foundation_cell_offsets(&self.foundation)),
            7 => Ok(foundation::foundation_cell_offsets("4x2")),
            _ => Err(crate::rules::error::RulesError::InvalidValue {
                section: self.name.clone(),
                key: "Foundation".into(),
                expected: "an initialized Terrain list (native selector0..7)".into(),
                value: self.foundation.clone(),
            }),
        }
    }

    pub fn armor_id(&self) -> crate::rules::armor::ArmorId {
        self.armor_id
    }

    pub fn raw_occupation_bits(&self, snow_theater: bool) -> i32 {
        if snow_theater {
            self.snow_occupation_bits
        } else {
            self.temperate_occupation_bits
        }
    }

    pub fn is_logic(&self) -> bool {
        self.is_logic
    }

    pub(crate) fn bind_armor(&mut self, armor: crate::rules::armor::ArmorId) {
        self.armor_id = armor;
    }

    pub(crate) fn bind_sound_references(
        &mut self,
        section: &IniSection,
        sounds: &crate::rules::sound_ini::SoundRegistry,
    ) {
        // TerrainRead71DEBB inherits ObjectRead5F93E4: own Rules section,
        // ReadString128, registered Voc lookup, current-ID retention on misses.
        self.ambient_sound = sounds.read_rules_reference(section, "AmbientSound", None);
        // Phobos `TerrainTypeExt::LoadFromINI` reads CrumblingSound through
        // `ValueableIdx<VocClass>`; a missing or unknown name retains the
        // current reference, and finding the key turns the Phobos switch on.
        self.crumbling_sound = crate::rules::phobos_switch::phobos_read(|| {
            sounds.read_rules_reference(section, "CrumblingSound", self.crumbling_sound.clone())
        });
    }

    pub fn ambient_sound(&self) -> Option<&str> {
        self.ambient_sound.as_deref()
    }

    pub fn crumbling_sound(&self) -> Option<&str> {
        self.crumbling_sound.as_deref()
    }

    /// Phobos `Body.cpp`'s per-type `IsPassable.Get(fallback)`: the fallback is
    /// chosen by `SpawnsTiberium`, never by the art or the theater.
    pub fn is_passable(&self, tibtree_default: bool, terrain_default: bool) -> bool {
        self.is_passable.unwrap_or(if self.spawns_tiberium {
            tibtree_default
        } else {
            terrain_default
        })
    }

    /// The `CanBeBuiltOn` projection with the same per-`SpawnsTiberium`
    /// global default.
    pub fn can_be_built_on(&self, tibtree_default: bool, terrain_default: bool) -> bool {
        self.can_be_built_on.unwrap_or(if self.spawns_tiberium {
            tibtree_default
        } else {
            terrain_default
        })
    }

    /// Phobos `HasDamagedFrames=`: the draw threshold and the default
    /// animation-length quarter (`0x71C1FE`, `0x71C84D`).
    pub fn has_damaged_frames(&self) -> bool {
        self.phobos_terrain_ext.has_damaged_frames
    }

    /// Phobos `AnimationLength=`: the animated `Stage` reset value.
    pub fn animation_length(&self) -> Option<i32> {
        self.phobos_terrain_ext.animation_length
    }
}

/// Phobos `TerrainTypeExt`'s ore-spawner fields
/// (`src/Ext/TerrainType/Body.{h,cpp}`). `TerrainTypeExt::LoadFromINI` runs at
/// the `TerrainTypeClass_LoadFromINI @ 0x0071E0A6` hook — the end of every
/// `TerrainTypeClass::ReadINI @ 0x0071DEA0` pass — and each `Valueable` read
/// retains the current field when its key is absent or cannot be parsed.
///
/// Constructor defaults are `Body.h`'s initializer list: type 0, range 1, one
/// growth stage 3, one cell per animation 1 and no particle (-1).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosSpawnsTiberium {
    /// `SpawnsTiberium.Type=`: the `[Tiberiums]` index the spawner germinates.
    pub tiberium_type: i32,
    /// `SpawnsTiberium.Range=`: the CellSpread radius searched per attempt.
    pub range: i32,
    /// `SpawnsTiberium.GrowthStage=`: the density written, or its random range.
    pub growth_stage: crate::rules::ini_value::PartialIntPair,
    /// `SpawnsTiberium.CellsPerAnim=`: forced spreads one animation emits.
    pub cells_per_anim: crate::rules::ini_value::PartialIntPair,
    /// `SpawnsTiberium.Particle=`: the `[Particles]` type emitted at the
    /// spawner's Location. `None` is Phobos' -1.
    pub particle: Option<String>,
}

impl PhobosSpawnsTiberium {
    /// `TerrainTypeExt`'s member initializers.
    pub const fn ctor() -> Self {
        Self {
            tiberium_type: 0,
            range: 1,
            growth_stage: crate::rules::ini_value::PartialIntPair::single(3),
            cells_per_anim: crate::rules::ini_value::PartialIntPair::single(1),
            particle: None,
        }
    }

    /// The five reads in `TerrainTypeExt::LoadFromINI`'s order. `find_particle`
    /// answers with the canonical section name when a token resolves in the
    /// live `ParticleTypeClass` array: `ValueableIdx<ParticleTypeClass>::Read`
    /// uses `FindIndex` without allocating, so an unknown name reports a parse
    /// failure and retains the current reference.
    pub fn read_pass(
        &mut self,
        section: &IniSection,
        mut find_particle: impl FnMut(&str) -> Option<String>,
    ) {
        // These five keys are Phobos readers: finding one turns the per-game
        // Phobos switch on, and `RuleSet::phobos` then decides whether the
        // spawner consumes the values.
        crate::rules::phobos_switch::phobos_read(|| {
            self.tiberium_type = section.read_ares_int("SpawnsTiberium.Type", self.tiberium_type);
            self.range = section.read_ares_int("SpawnsTiberium.Range", self.range);
            self.growth_stage =
                section.read_ares_partial_int_pair("SpawnsTiberium.GrowthStage", self.growth_stage);
            self.cells_per_anim = section
                .read_ares_partial_int_pair("SpawnsTiberium.CellsPerAnim", self.cells_per_anim);
            if let Some(name) = section.read_name("SpawnsTiberium.Particle", 2048) {
                // Phobos TemplateDef.h ValueableIdx::Read updates only on a found
                // index or an explicit blank sentinel; an unknown name retains.
                if let Some(particle) = find_particle(name) {
                    self.particle = Some(particle);
                } else if crate::rules::ini_parser::is_native_none_type_name(name) {
                    self.particle = None;
                }
            }
        });
    }
}

/// Phobos `TerrainTypeExt`'s animated-terrain and destroyed-object fields
/// (`src/Ext/TerrainType/Body.{h,cpp}`). They are read by the same
/// `TerrainTypeClass_LoadFromINI @ 0x0071E0A6` hook as
/// [`PhobosSpawnsTiberium`], after the five `SpawnsTiberium.*` reads.
/// `DestroyAnim` and `DestroySound` default to none; `AnimationLength` is
/// `Nullable<int>` and has no value until a key names one; damaged frames
/// default off.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosTerrainExt {
    /// `DestroyAnim=`: an `AnimTypeClass*` list; Phobos chooses one entry with
    /// `ScenarioClass::Random.RandomRanged(0, len - 1)` when the object dies.
    pub destroy_anim: Vec<String>,
    /// `DestroySound=`: the `VocClass` played at the object's coordinates.
    /// `None` is Phobos' -1.
    pub destroy_sound: Option<String>,
    /// `AnimationLength=`: the frame value at which `TerrainClass_AI_Animated`
    /// resets. `None` keeps the image-derived default.
    pub animation_length: Option<i32>,
    /// `HasDamagedFrames=`: makes the default animation length a quarter of
    /// the image's frames instead of half. Only the length default is consumed
    /// here; damaged-frame drawing remains a separate Phobos mechanism.
    pub has_damaged_frames: bool,
}

impl PhobosTerrainExt {
    /// `TerrainTypeExt`'s member initializers for these fields.
    pub const fn ctor() -> Self {
        Self {
            destroy_anim: Vec::new(),
            destroy_sound: None,
            animation_length: None,
            has_damaged_frames: false,
        }
    }

    /// The reads in `TerrainTypeExt::LoadFromINI` order after the ore-spawner
    /// block. `destroy_anim` is the already-resolved list for this pass
    /// (`None` means the key was absent, so the retained list stays).
    /// `find_sound` resolves a `VocClass` name without allocating; an unknown
    /// name retains the previous reference, while an explicit blank sentinel
    /// clears it.
    pub fn read_pass(
        &mut self,
        section: &IniSection,
        destroy_anim: Option<Vec<String>>,
        mut find_sound: impl FnMut(&str) -> Option<String>,
    ) {
        crate::rules::phobos_switch::phobos_read(|| {
            if let Some(destroy_anim) = destroy_anim {
                self.destroy_anim = destroy_anim;
            }
            self.destroy_sound = section.read_phobos_index_reference(
                "DestroySound",
                self.destroy_sound.take(),
                |name| find_sound(name),
            );
            self.has_damaged_frames =
                section.read_bool("HasDamagedFrames", self.has_damaged_frames);
            self.animation_length =
                section.read_phobos_nullable_int("AnimationLength", self.animation_length);
        });
    }
}

/// The two relevant native inputs in one admitted TerrainTypeClass::ReadINI
/// pass. Image is the inherited ObjectTypeClass `+0x1F8` buffer; its asset
/// color is deferred until the existing terrain asset binding phase.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TerrainRadarColorReadPass {
    pub image: Option<String>,
    pub radar_color: Option<String>,
}

/// Process-owned TerrainType state that cannot be reconstructed from a merged
/// section: current Strength, ordered color inputs and the IsVeinhole
/// post-read. Inherited image fields live in the same ProcessedType's
/// ObjectImageState.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerrainTypeReadState {
    strength: i32,
    foundation: u8,
    /// Missing in older processed saves: admitted reads already identify
    /// their bound list. New constructor-only state explicitly retains null.
    #[serde(default)]
    occupy_list_bound: Option<bool>,
    #[serde(default)]
    reads: Vec<TerrainRadarColorReadPass>,
    is_logic: bool,
    is_veinhole: bool,
    legal_target: bool,
    /// Phobos reads its extension at the end of the same ReadINI pass, so the
    /// per-pass retention belongs to this state, not the merged section.
    #[serde(default = "PhobosSpawnsTiberium::ctor")]
    spawns_tiberium_ext: PhobosSpawnsTiberium,
    #[serde(default = "PhobosTerrainExt::ctor")]
    phobos_terrain_ext: PhobosTerrainExt,
    #[serde(default)]
    is_passable: Option<bool>,
    #[serde(default)]
    can_be_built_on: Option<bool>,
    #[serde(default)]
    has_crumbling_frames: bool,
    /// Phobos `TerrainTypeExt::MinimapColor`, retained per ReadINI pass.
    #[serde(default)]
    minimap_color: Option<[u8; 3]>,
}

impl TerrainTypeReadState {
    /// Fresh Terrain subclass fields, alongside its inherited image owner.
    pub fn new() -> Self {
        Self {
            // TerrainTypeCtor71DBAC overwrites ObjectType Strength to -1.
            strength: -1,
            foundation: foundation::DEFAULT_FOUNDATION_ID,
            occupy_list_bound: Some(false),
            reads: Vec::new(),
            is_logic: true,
            is_veinhole: false,
            legal_target: false,
            spawns_tiberium_ext: PhobosSpawnsTiberium::ctor(),
            phobos_terrain_ext: PhobosTerrainExt::ctor(),
            is_passable: None,
            can_be_built_on: None,
            has_crumbling_frames: false,
            minimap_color: None,
        }
    }

    /// TerrainTypeClass::ReadINI @0x0071DEA0 first calls inherited
    /// ObjectTypeClass::ReadINI @0x005F92D0, whose current Image buffer is
    /// the default to ReadString("Image", ..., 0x19). The derived reader then
    /// loads frame 0 and reads RadarColor with that current RGB as default.
    pub fn read_pass(
        &mut self,
        section: &crate::rules::ini_parser::IniSection,
        fixed_art: &crate::rules::ini_parser::IniFile,
        image: &mut crate::rules::object_image::ObjectImageState,
        theater: crate::rules::object_image::ImageTheater,
        tree_strength: i32,
    ) {
        // ObjectTypeReadINI5F94D3..5F94ED reads over CURRENT Strength.
        // TerrainTypeReadINI71DEC8..71DEDC substitutes this pass's current
        // Rules+1144 only when that stored result is exactly -1. Missing type
        // sections never enter this body; an explicit -1 repeats the fallback.
        // Original single-pass controls: spatial_oracle/terrain_strength.
        self.strength = section.read_int("Strength", self.strength);
        if self.strength == -1 {
            self.strength = tree_strength;
        }
        let cached_art = image.read_ini(
            section,
            fixed_art,
            crate::rules::object_image::ObjectImageKind::Terrain,
            theater,
        );
        // INI ReadFoundation71DF79 reuses the ImageFile pointer cached by
        // ObjectRead5F9592..5F962E. A hit retains the pre-Arctic section; a
        // miss clears the cache and permits lookup under the mutated name.
        let image_art = cached_art.unwrap_or_else(|| fixed_art.section_or_empty(image.image()));
        self.foundation = foundation::read_foundation(image_art, self.foundation);
        self.occupy_list_bound = Some(true);
        // Original instructions: ObjectTypeClass::ReadINI5F9499..5F94C2
        // reads LegalTarget with its current value. TerrainTypeClass::ReadINI
        //71DEEA..71DF0C then reads IsVeinhole and, when true, clears IsLogic
        // and forces LegalTarget. A later false never restores IsLogic.
        self.legal_target = section.read_bool("LegalTarget", self.legal_target);
        self.is_veinhole = section.read_bool("IsVeinhole", self.is_veinhole);
        if self.is_veinhole {
            self.is_logic = false;
            self.legal_target = true;
        }
        if !image.theater() {
            image.load_plain_shp();
        }
        self.reads.push(TerrainRadarColorReadPass {
            // Object LoadSHP5F9203/5F923E clears then skips TerrainType.
            // Only fresh non-theater71DF9C..71DFC0 reloads ImageFile.SHP
            // before the optional GetColor71DFD0..71DFF5.
            image: image.shp_loads().first().map(|load| load.image.clone()),
            radar_color: section.raw_value("RadarColor").map(str::to_string),
        });
    }

    pub(crate) fn project_into(
        &self,
        terrain: &mut TerrainObjectType,
        image: &crate::rules::object_image::ObjectImageState,
    ) {
        terrain.strength = self.strength;
        terrain.is_logic = self.is_logic;
        terrain.is_veinhole = self.is_veinhole;
        terrain.legal_target = self.legal_target;
        terrain.image_file = image.image().to_string();
        terrain.theater = image.theater();
        terrain.foundation = foundation::FOUNDATION_TABLE[usize::from(self.foundation)]
            .name
            .to_string();
        terrain.occupy_list_bound = self.has_occupy_list();
        terrain.shape_requested = image.theater() || !image.shp_loads().is_empty();
        terrain.radar_color_read_passes.clone_from(&self.reads);
        terrain
            .spawns_tiberium_ext
            .clone_from(&self.spawns_tiberium_ext);
        terrain
            .phobos_terrain_ext
            .clone_from(&self.phobos_terrain_ext);
        terrain.is_passable = self.is_passable;
        terrain.can_be_built_on = self.can_be_built_on;
        terrain.has_crumbling_frames = self.has_crumbling_frames;
        terrain.minimap_color = self.minimap_color;
    }

    /// The `TerrainTypeExt::LoadFromINI @ 0x0071E0A6` half of this ReadINI pass.
    /// `destroy_anim` is resolved once by the caller from this pass's
    /// `DestroyAnim=` list so the extension retains it with the same per-pass
    /// order as the other fields.
    pub(crate) fn read_phobos_pass(
        &mut self,
        section: &crate::rules::ini_parser::IniSection,
        find_particle: impl FnMut(&str) -> Option<String>,
        destroy_anim: Option<Vec<String>>,
        find_sound: impl FnMut(&str) -> Option<String>,
    ) {
        crate::rules::phobos_switch::phobos_read(|| {
            // `TerrainTypeExt::LoadFromINI`'s own fields after the
            // SpawnsTiberium block: IsPassable, CanBeBuiltOn, HasCrumblingFrames
            // (CrumblingSound binds through the sound binder). `AnimationLength`
            // and `HasDamagedFrames` belong to `PhobosTerrainExt` below, which
            // already owns the destroy-effect and animation fields.
            self.is_passable = section.read_phobos_nullable_bool("IsPassable", self.is_passable);
            self.can_be_built_on =
                section.read_phobos_nullable_bool("CanBeBuiltOn", self.can_be_built_on);
            self.has_crumbling_frames =
                section.read_bool("HasCrumblingFrames", self.has_crumbling_frames);
            // `TerrainTypeExt::LoadFromINI` reads MinimapColor right after
            // CanBeBuiltOn; an absent or malformed value keeps the current one.
            self.minimap_color =
                section.read_phobos_nullable_color("MinimapColor", self.minimap_color);
        });
        self.spawns_tiberium_ext.read_pass(section, find_particle);
        self.phobos_terrain_ext
            .read_pass(section, destroy_anim, find_sound);
    }

    fn has_occupy_list(&self) -> bool {
        self.occupy_list_bound.unwrap_or(!self.reads.is_empty())
    }

    /// TerrainTypeLoad71E21D..71E22D rebinds the retained Foundation index;
    /// it does not place any already saved Terrain instance into Cell content.
    pub(crate) fn restore_occupy_list(&mut self) {
        self.occupy_list_bound = Some(true);
    }

    pub fn validate_saved_state(&self) -> Result<(), crate::rules::error::RulesError> {
        if usize::from(self.foundation) >= foundation::FOUNDATION_TABLE.len() {
            return Err(crate::rules::error::RulesError::InvalidSavedState(
                "Terrain Foundation is outside its native table",
            ));
        }
        Ok(())
    }
}
