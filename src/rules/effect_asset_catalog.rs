//! GPU-independent effect assets used by authoritative match systems.
//!
//! Besides SHP frame counts, the catalog admits the loaded custom palette
//! capability used by original Building DestroyAnim remapping. A rules request
//! alone cannot substitute for the native loader's non-null group.
//!
//! The renderer may consume this catalog when deciding which effect frames to
//! make resident, but it is not the source of the counts. Binding happens from
//! merged rules/ART plus the active theater's asset search path, so graphical
//! and headless matches receive the same immutable inputs.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use crate::assets::asset_manager::AssetManager;
use crate::assets::shp_file::ShpFile;
use crate::rules::art_data;
use crate::rules::overlay_types::{OverlayId, OverlayTypeRegistry};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase;

/// Raw and consumer-visible frame counts for one authoritative effect asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EffectAssetFrameCounts {
    raw: u16,
    available: u16,
}

/// Deterministic match input derived from effect SHPs and palette availability.
///
/// Keys are trimmed, uppercase asset IDs. A `BTreeMap` is deliberate: binding
/// and hashing must not inherit `HashMap`'s process-random iteration order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectAssetCatalog {
    entries: BTreeMap<String, EffectAssetFrameCounts>,
    /// Successfully loaded groups admitted by the shared resource resolver:
    /// all names with Ares, only the selected singleton otherwise. Rebuilt
    /// with this catalog so failed requests never borrow another group.
    extra_building_palette_names: BTreeSet<String>,
    /// Header admission for each declared overlay picture, by overlay ID.
    overlay_pictures: BTreeMap<OverlayId, OverlayPicture>,
    /// VERA: the overlay types without a CellAnim that have an image at
    /// bind, from a picture or an SHP ([`overlay_admitted`]). A CellAnim
    /// admits the overlay on its own (ReadMapOverlayPacks 0x005FD36D), so
    /// these are the admissions authored placement reads from files: what
    /// `RuleSet::file_inputs_hash` folds ([`Self::fold_overlay_admission`]),
    /// whatever file gave them. Not in [`Hash`].
    overlay_admission: BTreeSet<OverlayId>,
}

/// VERA-only, experimental (docs/en/picture-model-art.md): a declared overlay
/// picture's admission.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OverlayPicture {
    /// The picture was found and readable: the overlay has an image.
    loaded: bool,
    /// The overlay has no CellAnim, so this admission decides placement.
    places: bool,
    /// The game-folder file that supplied a picture whose admission is not
    /// the shipped SHP's, or that stands in for an SHP a retail install
    /// lacks (`FolderFiles::note_stand_in`), for a refused start to name.
    /// Naming only: nothing hashes it.
    file: Option<String>,
}

/// The config hash's overlay fold (`RuleSet::simulation_config_hash`, saves
/// and replays) is the declared pictures' admission, as before the start's
/// own fold existed: nothing for retail art.
impl Hash for EffectAssetCatalog {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.entries.hash(state);
        self.extra_building_palette_names.hash(state);
        let mut facts = self
            .overlay_pictures
            .iter()
            .filter(|(_, picture)| picture.places)
            .peekable();
        if facts.peek().is_some() {
            b"overlay-picture-admission-v1".hash(state);
            for (id, picture) in facts {
                id.hash(state);
                picture.loaded.hash(state);
            }
        }
    }
}

impl EffectAssetCatalog {
    /// Bind every particle image root and the admitted custom palette groups.
    ///
    /// Missing or malformed assets are optional at this layer: the entry is
    /// omitted after a warning and each simulation consumer retains its
    /// established local fallback. Scheduler-owned terrain/damage-fire
    /// animations remain the responsibility of `bind_scheduler_anim_assets`,
    /// whose required-asset failure semantics are intentionally stricter.
    pub fn bind(
        rules: &RuleSet,
        asset_manager: &AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) -> Self {
        let requests: BTreeSet<_> = rules
            .all_objects()
            .filter_map(|object| object.custom_palette_name())
            .collect();
        let mut catalog = Self::default();
        for name in requests {
            if rules
                .load_extra_building_palette(asset_manager, theater_ext, Some(name))
                .is_some()
            {
                catalog.extra_building_palette_names.insert(name.to_owned());
            }
        }

        for name in authoritative_effect_roots(rules) {
            // VERA-only, experimental (docs/en/picture-model-art.md): an image
            // whose art section declares `Picture=` counts the picture's
            // frames; its SHP is never opened.
            let raw = if let Some((section, decl)) = rules.art().resolve_declared_picture(&name, "")
            {
                let Some(raw) = rules
                    .art()
                    .picture_header(section, decl, asset_manager, theater_name)
                    .and_then(|facts| u16::try_from(facts.frames).ok())
                else {
                    continue;
                };
                raw
            } else {
                let image_id = rules.art().resolve_effective_image_id(&name, &name);
                let candidates = art_data::effect_shp_candidates(
                    crate::rules::art_data::EffectImageKind::Particle,
                    Some(rules.art()),
                    &name,
                    &image_id,
                    theater_ext,
                    theater_name,
                );
                let Some((file_name, data)) = candidates.iter().find_map(|candidate| {
                    asset_manager
                        .get_ref(candidate)
                        .map(|data| (candidate, data))
                }) else {
                    log::warn!(
                        "Authoritative effect asset [{name}] is missing; consumers will use their fallback"
                    );
                    continue;
                };
                match ShpFile::frame_count_from_bytes(data) {
                    Ok(count) => count,
                    Err(error) => {
                        log::warn!(
                            "Authoritative effect asset [{name}] ({file_name}) has an invalid SHP header: {error}; consumers will use their fallback"
                        );
                        continue;
                    }
                }
            };
            let scheduler_owned = rules.art().scheduler_anim_types().contains(&name);
            let shadow = rules
                .art()
                .anim_runtime_config(&name)
                .is_some_and(|config| config.shadow);
            let available = available_effect_anim_frame_count(raw, scheduler_owned, shadow);
            catalog.insert(name, raw, available);
        }

        let overlays = rules.overlay_registry();
        if rules.art().declares_any_picture() {
            let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
            for id in 0..overlays.len().min(usize::from(u16::MAX)) {
                let id = id as OverlayId;
                let Some(name) = overlays.name(id) else {
                    continue;
                };
                let Some((section, decl)) = overlays.declared_picture(name, rules.art()) else {
                    continue;
                };
                let facts = rules
                    .art()
                    .picture_header(section, decl, asset_manager, theater_name);
                let loaded = facts.is_some();
                let places = overlays
                    .flags(id)
                    .is_some_and(|flags| flags.cell_anim.is_none());
                let mut file = BTreeSet::new();
                // Named when it admits otherwise than the shipped SHP
                // (`load_overlay_shape`), or stands in for one a retail
                // install lacks.
                if places {
                    folder.note_stand_in(
                        facts.as_ref().map_or(&decl.file, |facts| &facts.file),
                        loaded.then_some(()),
                        overlays.shp_candidates(name, theater_ext, theater_name),
                        |bytes| ShpFile::from_bytes(bytes).ok().map(drop),
                        &mut file,
                    );
                }
                catalog.overlay_pictures.insert(
                    id,
                    OverlayPicture {
                        loaded,
                        places,
                        file: file.pop_first(),
                    },
                );
            }
        }
        // VERA: every placing overlay's admission, from its picture or its
        // SHP, as authored placement takes it (`resolved_overlay_shp_ids`).
        let admission = (0..overlays.len().min(usize::from(u16::MAX)))
            .map(|id| id as OverlayId)
            .filter(|&id| {
                overlays
                    .flags(id)
                    .is_some_and(|flags| flags.cell_anim.is_none())
                    && overlay_admitted(
                        overlays,
                        &catalog,
                        asset_manager,
                        id,
                        theater_ext,
                        theater_name,
                    )
            })
            .collect();
        catalog.overlay_admission = admission;
        catalog
    }

    /// VERA: which overlay types without a CellAnim have an image, from a
    /// picture or an SHP alike: what `RuleSet::file_inputs_hash` folds of
    /// overlays. Equal admissions give equal folds whether the SHP is there
    /// or a picture stands in for it.
    pub(crate) fn fold_overlay_admission<H: Hasher>(&self, state: &mut H) {
        b"overlay-admission-v1".hash(state);
        self.overlay_admission.hash(state);
    }

    pub(crate) fn overlay_picture_files(&self) -> impl Iterator<Item = &str> {
        self.overlay_pictures
            .values()
            .filter_map(|picture| picture.file.as_deref())
    }

    pub(crate) fn loaded_extra_building_palette_name(&self, name: &str) -> Option<&str> {
        self.extra_building_palette_names
            .get(name)
            .map(String::as_str)
    }

    /// Consumer-visible frame count (particle image timing).
    #[cfg(any(test, feature = "test-support"))]
    pub fn effect_frame_count(&self, name: &str) -> Option<u16> {
        self.entry(name).map(|counts| counts.available)
    }

    /// Literal unsigned SHP header frame count.
    ///
    /// Particle animation-state parity can consume this independently of the
    /// AnimType body/shadow split. Native behavior for a modded particle image
    /// carrying `Shadow=yes` remains UNCHECKED; retaining both values prevents
    /// the catalog from baking that policy decision into asset binding.
    #[cfg(any(test, feature = "test-support"))]
    pub fn raw_frame_count(&self, name: &str) -> Option<u16> {
        self.entry(name).map(|counts| counts.raw)
    }

    /// Entries in canonical asset-name order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn iter(&self) -> impl Iterator<Item = (&str, EffectAssetFrameCounts)> {
        self.entries
            .iter()
            .map(|(name, counts)| (name.as_str(), *counts))
    }

    #[cfg(any(test, feature = "test-support"))]
    fn entry(&self, name: &str) -> Option<&EffectAssetFrameCounts> {
        canonical_asset_id(name).and_then(|name| self.entries.get(&name))
    }

    fn insert(&mut self, name: String, raw: u16, available: u16) {
        let Some(name) = canonical_asset_id(&name) else {
            return;
        };
        self.entries
            .insert(name, EffectAssetFrameCounts { raw, available });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, name: &str, raw: u16, available: u16) {
        self.insert(name.to_string(), raw, available);
    }
}

/// Number of SHP frames visible to the frame-count consumer.
///
/// gamemd's `AnimTypeClass` INI load at `0x00427D00` calls the SHP loader at
/// `0x00427B50`, which seeds `End` from the signed SHP header count and halves
/// it for `Shadow=yes`. Scheduler-owned types retain the raw range here because
/// their already-bound runtime metadata owns the exact body/shadow bounds. This
/// is the behavior previously embedded in `SpriteAtlas`.
pub fn available_effect_anim_frame_count(
    raw_count: u16,
    scheduler_owned: bool,
    shadow: bool,
) -> u16 {
    if scheduler_owned || !shadow {
        return raw_count;
    }

    let body_count = raw_count / 2;
    if body_count > 0 {
        body_count
    } else {
        raw_count
    }
}

/// Animation types `Simulation`'s cliff-collapse producer names literally.
pub const CLIFF_COLLAPSE_ANIMS: [&str; 3] = ["XGRYMED1", "XGRYMED2", "XGRYSML1"];

/// The smoke a burning or crashing aircraft trails: `AircraftClass::AI` finds
/// it by this literal (`0x004150EF..0x00415102`), no rules key names it.
pub const AIRCRAFT_SMOKE_ANIM: &str = "SGRYSMK1";

/// The launch puffs and trail a missile's Rocket locomotor constructs:
/// `RocketLocomotionClass::Process @ 0x006622C0` finds them by
/// `AnimTypeClass::FindIndex @ 0x00427CB0` on the literals `[0x008399AC]`
/// (`0x008399BC`) and `[0x008399B0]` (`0x008399B4`); no rules key names them.
pub(crate) const ROCKET_TAKEOFF_ANIM: &str = "V3TAKOFF";
pub(crate) const ROCKET_TRAIL_ANIM: &str = "V3TRAIL";

/// The fireball a `NUKE` warhead's bullet waits on: `BulletClass::AI` finds
/// it by `AnimTypeClass::FindIndex @ 0x00427CB0` on the literal
/// `0x0081AF8C` (`0x00467EB1`); no rules key names it.
pub const NUKE_BALL_ANIM: &str = "NUKEBALL";

/// Nuclear warning literal81907C: one-time Launch6CDB86 ->43B5E0 and
/// Building Mission_Missile44C9DC. Both construct an ordinary AnimClass.
pub const PSI_WARNING_ANIM: &str = "PSIWARN";

/// ParasiteClass::UpdateSquidGrapple6298CC looks up this executable literal
/// (83665C), independently of weapon AnimList and other authored roots.
pub const SQUID_GRAPPLE_ANIM: &str = "SQDG";

/// Every animation name the simulation can turn into an `AnimClass` instance,
/// which the loader must bind before the match starts.
///
/// Combat fills `CombatResult::explosion_effects` from three producers:
/// - the killing warhead's `AnimList=` pick
///   (`WarheadTypeClass::Detonate` -> `Warhead::SelectExplosionAnim @ 0x0048A4F0`),
/// - the infantry death animation for the warhead's `InfDeath=`,
/// - the dying object's own `Explosion=` / `DestroyAnim=` picks
///   (`UnitClass::Death_Explosion @ 0x00738680`,
///   `BuildingClass::DestructionEffects @ 0x004415F0`, and the Aircraft death
///   arm at `0x0041661F`, which picks `Explosion=` only).
///
/// The other roots (muzzle flashes, warps, superweapon and bridge animations,
/// ore twinkle, cliff collapse) are named at their inserts below.
///
/// The list is derived from loaded rules, never hand-written, and retail
/// authors several names with no art section or sprite, which is why the
/// binder that consumes it is the tolerant one.
pub fn anim_class_roots(rules: &RuleSet) -> Vec<String> {
    anim_class_roots_for_load(rules, TerrainAssetLoadPhase::Fresh)
}

fn anim_class_roots_for_load(rules: &RuleSet, phase: TerrainAssetLoadPhase) -> Vec<String> {
    let mut roots = BTreeSet::new();
    let mut insert = |name: &str| {
        // Type factory references are literal IDs: comma tokens may contain
        // spaces. Particle asset filenames use their own canonicalizer below.
        if !name.is_empty() {
            roots.insert(name.to_ascii_uppercase());
        }
    };
    // The Ares roots below join only for Rules read the Ares way.
    let ares_way = crate::rules::ares_switch::ares_way();
    // Ares common Launch10033068..100330AA constructs SW.Animation through
    // the same AnimClass owner as other effects, even when it is hidden.
    if ares_way {
        for sw in rules.super_weapons.values() {
            if let Some(Some(animation)) = &sw.presentation.animation {
                insert(animation);
            }
            // The Ares Dominator follows its own AnimClass instances for
            // strike timing. Their damage and Next chains need physical
            // frames even when the global defaults use different types.
            if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::PsychicDominator
                && let Some(metadata) = rules.super_weapon_metadata(&sw.id)
            {
                let dom = metadata.launch().dominator();
                for name in [&dom.first_anim, &dom.second_anim, &dom.control_anim]
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    insert(name);
                }
            }
        }
    }
    for warhead in rules.warheads_iter() {
        for name in &warhead.anim_list {
            insert(name);
        }
        // Installed Ares EMP10062610/10062FD0 constructs the retained
        // Warhead sparkle as AnimClass421EA0. Existing-pointer lookup alone
        // does not bind its physical bounds for that constructor.
        if ares_way && let Some(name) = warhead.ares_rules().and_then(|emp| emp.sparkles()) {
            insert(name);
        }
        // AttachedEffect 100586E0 constructs the registered AnimClass with
        // flags 0x600 and then attaches it to the victim. It needs physical
        // bounds through this same loader closure before construction.
        if ares_way
            && let Some(name) = warhead
                .ares_rules()
                .and_then(|wh| wh.attach_effect().animation())
        {
            insert(name);
        }
        // Ares `InfDeathAnim=` replaces the death-table arm with a literal
        // AnimClass built at the victim's cell, so it is an ordinary
        // construction root and needs the same physical bounds. A warhead may
        // set only `InfDeathAnim`, with no `InfDeath=`, so nothing else names
        // the animation, and without this root the constructor refuses with
        // `animation type [X] has no bound SHP frame count` and the kill plays
        // no death animation at all.
        if ares_way
            && let Some(name) = warhead
                .ares_combat()
                .and_then(|combat| combat.inf_death_anim())
        {
            insert(name);
        }
    }
    // First activation10062625 may fall back through Type/General, while
    // refresh uses only the explicit Warhead pointer. Bind every configured
    // producer through this same closure, for graphical and headless loads.
    if ares_way {
        for object in rules.all_objects() {
            if let Some(Some(name)) = object.emp_rules().and_then(|emp| emp.sparkles()) {
                insert(name);
            }
            // Self effects reach the same Anim constructor as Warhead effects
            // (Ares Update10058E00, self-attach10058FC5 -> Attach10058520
            // -> CreateAnim100586E0). Their image
            // bounds are gameplay inputs too: an attached anim may kill its
            // parent through ordinary AnimAI damage and its death weapon.
            if let Some(name) = object
                .self_attach_effect()
                .and_then(|effect| effect.animation())
            {
                insert(name);
            }
        }
        if let Some(name) = rules.emp_sparkles() {
            insert(name);
        }
    }
    // Muzzle animations `TechnoClass::Fire_At` constructs
    // (`sim::world::damage_consequences`, `combat::fire_coord`), and the
    // assault anim at each occupant KillOccupants (`0x004586B7`) kills.
    for weapon in rules.weapons_iter() {
        for name in weapon
            .anim
            .iter()
            .chain(&weapon.occupant_anim)
            .chain(&weapon.assault_anim)
        {
            insert(name);
        }
    }
    // Bullet AI466826..4668B8 constructs the retained ART Trailer before
    // moving the projectile. Its ordinary AnimClass needs the same binding
    // as every other producer, including in headless matches.
    for projectile in rules.projectiles_iter() {
        if let Some(name) = projectile.trailer.as_deref() {
            insert(name);
        }
    }
    // AircraftAI414ED0..414F42 constructs this retained fixed-ART AnimType
    // through ordinary Anim421EA0, including dynamically allocated aliases.
    for object in rules.all_objects() {
        if let Some(name) = object.aircraft_trailer().animation() {
            insert(name);
        }
    }
    for name in rules.general.infantry_death_anims.iter().flatten() {
        insert(name);
    }
    // Death debris chunks (`TechnoClass::ReceiveDamage 0x00702281`): a
    // type's own `DebrisAnims=` or `[General] MetallicDebris=`.
    for object in rules.all_objects() {
        for name in object
            .explosion_anims
            .iter()
            .chain(&object.destroy_anims)
            .chain(&object.debris_anims)
            .chain(&object.deploying_anim)
            .chain(&object.deploying_anims)
            .chain(&object.dead_bodies)
        {
            insert(name);
        }
    }
    // Infantry520BC6..520CA4 constructs its type's DeadBodies, else the
    // General list. The completion owner must find bound physical shapes
    // even when no warhead or other producer names these corpse animations.
    for name in &rules.general.dead_bodies {
        insert(name);
    }
    // BuildingReceiveDamage442832..4428F4 constructs an OnFire Anim before
    // attaching it. Keep each resolved slot key, including unread late AV
    // allocations, in the ordinary AnimClass asset-binding closure.
    for name in &rules.general.on_fire {
        insert(name);
    }
    for name in &rules.general.metallic_debris {
        insert(name);
    }
    // AnimStart424DCC..424E5F constructs the retained mineral Debris type.
    // Bind these roots even when no weapon or death effect names them.
    for tiberium in rules.tiberium_types.types() {
        for name in tiberium.debris() {
            insert(name);
        }
    }
    // AreaDamage48A34D constructs the retained BarrelExplode; Voxel749F30
    // constructs its ExpireAnim74A1AF and BounceAnim74A87F. Bind these
    // producers explicitly rather than depending on another warhead's list.
    if let Some(name) = rules.general.barrel_explode.as_deref() {
        insert(name);
    }
    for kind in rules.voxel_anim_types_iter() {
        for name in kind.expire_anim.iter().chain(&kind.bounce_anim) {
            insert(name);
        }
    }
    // BuildingDestructionEffects441AF3 uses find-only on literal FIRE3.
    // An orphan ART section must not create a registered Type.
    if rules.anim_type_names.contains("FIRE3") {
        insert("FIRE3");
    }
    // A chunk landing in water below the deck: `Wake=` and the first
    // `SplashList=` entry (`AnimClass::AI 0x00423D46..0x00423DDD`).
    insert(&rules.general.wake.name);
    // Phobos wake chains: a type's own `Wake`, `Wake.Grapple` and
    // `Wake.Sinking`, and the two `[General]` fallbacks, are ordinary
    // AnimType constructors even when no other producer names them. The
    // keys are ignored while Phobos is off, so their art stays unbound then.
    if rules.phobos() {
        // Phobos `[AudioVisual] SmallFire=`/`LargeFire=` and AnimTypeExt fire
        // and water-impact lists are constructor roots even when no other list
        // names them.
        insert(&rules.general.small_fire.name);
        insert(&rules.general.large_fire.name);
        for anim_type in &rules.anim_type_names {
            let Some(config) = rules.art().anim_runtime_config(anim_type) else {
                continue;
            };
            for name in config
                .phobos_wake_anim
                .iter()
                .chain(config.phobos_splash_anims.iter().flatten())
                .chain(&config.phobos_small_fire_anims)
                .chain(&config.phobos_large_fire_anims)
            {
                insert(name);
            }
        }
        for name in [
            rules.general.wake_grapple.as_deref(),
            rules.general.wake_sinking.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            insert(name);
        }
        for object in rules.all_objects() {
            for name in [
                object.wake_name(rules),
                object.grapple_wake_name(rules),
                object.sinking_wake_name(rules),
            ] {
                insert(name);
            }
        }
        // An effect can be the only producer of an animation. Bind its
        // own type even when its frames come from another image.
        for effect in rules.attach_effect_types().types() {
            for name in effect
                .animation
                .iter()
                .chain(&effect.cumulative_animations)
                .chain(&effect.armor_multiplier_hit_anim)
            {
                insert(name);
            }
        }
        // Phobos `TerrainTypeExt::DestroyAnim=` constructs one of these on
        // the lethal path, even when no other producer names the anim.
        for terrain in rules.terrain_object_types.values() {
            for name in &terrain.phobos_terrain_ext.destroy_anim {
                insert(name);
            }
        }
    }
    // Kratos `AnimType [WakeAnimOnWater=]`/`ExpireAnimOnWater=` replace the
    // stock landing anims with a Kratos-only constructor when Kratos is on;
    // keep their registered types bound even when no rules list names them.
    if rules.kratos() {
        for anim_type in &rules.anim_type_names {
            let Some(config) = rules.art().anim_runtime_config(anim_type) else {
                continue;
            };
            for name in [
                config.kratos_wake_anim_on_water.as_deref(),
                config.kratos_expire_anim_on_water.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                if rules.has_anim_type(name) {
                    insert(name);
                }
            }
        }
    }
    for name in &rules.combat_damage.splash_list {
        insert(name);
    }
    // Phobos `VoxelAnimTypeExt::WakeAnim`/`SplashAnims`: a water landing may
    // construct one of these instead of the two stock lists.
    for kind in rules.voxel_anim_types_iter() {
        let authored = kind.splash_anims.iter().flatten();
        for name in kind.wake_anims.iter().chain(authored) {
            insert(name);
        }
    }
    // SelectAnim48A594 returns this retained AnimType for LightningWarhead.
    insert(&rules.general.weather_con_bolt_explosion);
    // Bullet46A2A1 substitutes this after an Iron Curtain area receipt2.
    insert(&rules.general.weapon_nullify_anim);
    // `[General] Parachute=`: the canopy `ObjectClass::Paradrop` attaches to a
    // dropped object (`sim::movement::parachute_descent`).
    if let Some(name) = rules.general.parachute_shp.as_deref() {
        insert(name);
    }
    // NPSE ObjectClass::Paradrop C2F939..C2F94D substitutes Rules+400
    // for non-infantry. It needs the same physical bounds as Parachute.
    if rules.npatch()
        && let Some(name) = rules.general.vehicle_parachute.as_deref()
    {
        insert(name);
    }
    // Ares Type/Country/Side `Parachute.Anim=`: an attached canopy needs the same
    // physical animation bounds before the simulator creates it.
    if rules.ares() {
        for name in rules.parachute_animations() {
            insert(name);
        }
    }
    // Techno70F1D0 attaches [General] Behind= to an obscured object. Its
    // AnimClass must have physical frame bounds before the AI can create it.
    if let Some(name) = rules.general.behind.as_deref() {
        insert(name);
    }
    // `[General] WarpOut=`: the teleport locomotor constructs it at both ends
    // of a relocation (`sim::movement::teleport_movement`).
    insert(&rules.general.warp_out.name);
    // TemporalClass::Update71A8FA..71A909 constructs WarpAway at the erased
    // target's Location. The frozen leaf AI constructs ChronoSparkle1 every
    // 24 frames (Unit73622F, Infantry51BAF6..51BB69, Building4403D4).
    // Both need physical frame bounds before sim::temporal can spawn them;
    // the bound scheduler set also supplies the atlas's anim.pal effect roots.
    insert(&rules.general.warp_away.name);
    insert(&rules.general.chrono_sparkle1.name);
    // `[General] MoveFlash=`: the marker a Move click on a Cell constructs
    // there (`FootClass::ClickedAction_Cell`, `0x004D7F8A`;
    // `Simulation::spawn_move_flash`).
    insert(&rules.general.move_flash.name);
    // `SuperClass::Launch` invoke animations (`sim::superweapon`).
    insert(&rules.general.iron_curtain_invoke_anim);
    insert(&rules.general.force_shield_invoke_anim);
    insert(&rules.general.ion_blast_anim);
    insert(&rules.general.ion_beam_anim);
    // The Chronosphere's source loop and both Chrono Warp blasts
    // (`sim::superweapon::chronosphere`).
    insert(&rules.general.chrono_placement_anim);
    insert(&rules.general.chrono_blast_anim);
    insert(&rules.general.chrono_blast_dest_anim);
    // The Psychic Dominator's two anims (`PsyDom::Start @ 0x0053AE50`,
    // `PsyDom::MindControlArea @ 0x0053B080`, `sim::superweapon::
    // psychic_dominator`): without them the strike follows no anim and lands
    // at once.
    insert(&rules.general.dominator_first_anim);
    insert(&rules.general.dominator_second_anim);
    // TechnoClass::Install_Drain_Link70FD70 constructs Rules+31C's
    // DrainAnimationType at70FDF5..70FE14 and attaches it to the drainer.
    // Bind its physical frames before Fire_At6FDF8C can create the AnimClass;
    // the same scheduler closure supplies the renderer's animation atlas.
    if let Some(name) = rules.combat_damage.drain_animation_type.as_deref() {
        insert(name);
    }
    // `[CombatDamage] ControlledAnimationType=` and
    // `PermaControlledAnimationType=`: the rings a captured or Dominated
    // object wears (`sim::capture_manager`).
    for name in [
        &rules.mind_control.controlled_anim,
        &rules.mind_control.perma_controlled_anim,
    ]
    .into_iter()
    .flatten()
    {
        insert(name);
    }
    // `[General] WeatherConClouds=` and `WeatherConBolts=`: the Lightning
    // Storm's clouds and bolts (`sim::superweapon::lightning_storm`).
    for name in rules
        .general
        .weather_con_clouds
        .iter()
        .chain(&rules.general.weather_con_bolts)
    {
        insert(name);
    }
    // `[General] BridgeExplosions=`: `CellClass::BlowUpBridge` and the
    // `CollapseBridge_*` walkers construct them (`world::bridge_orchestrator`).
    // Stock lists the same four types in `[TankOGas] AnimList=`, but nothing
    // ties the two lists together.
    for name in &rules.bridge_rules.explosions {
        insert(name);
    }
    // `[General] OreTwinkle=`: the post-`Full_Init` twinkle tail
    // (`sim::ore_twinkle`). No other list names it, so without this root every
    // twinkle failed to construct.
    if let Some(name) = rules.general.ore_twinkle.as_deref() {
        insert(name);
    }
    // `[Powerups]` token 2: the pickup anim `CellClass::PickupCrate @
    // 0x00481A00` constructs 200 leptons above the crate (`0x00483384`,
    // `sim::crates::pickup`). No warhead list names MONEY, HEALALL, ARMOR,
    // FIREPOWR, SPEED, VETERAN or REVEAL. A row's absent default (`NONE`)
    // and a mod's unregistered name resolve to native's `-1`: no root.
    for &index in rules.powerups.animation_indices() {
        if let Some(name) = rules.anim_type_runtime_key_by_index(index) {
            insert(&name);
        }
    }
    // The cliff-collapse debris types are literals in the producer
    // (`sim::world`); stock binds them only through warhead `AnimList=`.
    for name in CLIFF_COLLAPSE_ANIMS {
        insert(name);
    }
    // The aircraft smoke (`sim::world::crash`): without this root SGRYSMK1
    // never bound and every puff failed to construct.
    insert(AIRCRAFT_SMOKE_ANIM);
    // The rocket's puffs and trail (`sim::movement::rocket_movement`): without
    // these roots neither ever constructed.
    insert(ROCKET_TAKEOFF_ANIM);
    insert(ROCKET_TRAIL_ANIM);
    // The nuke's buildup (`sim::superweapon::nuke`): without this root the
    // falling missile waited on no anim and struck one frame after landing.
    insert(NUKE_BALL_ANIM);
    // Check the incoming save against the animations it recorded. Then
    // load the silo blast and sound for play, so a recording made after
    // loading an old save starts with the same effects as its playback.
    if phase != TerrainAssetLoadPhase::VerifySaved {
        insert(&rules.general.nuke_take_off);
    }
    insert(PSI_WARNING_ANIM);
    insert(SQUID_GRAPPLE_ANIM);
    // Phobos `Parasite.GrappleAnim` (global and per warhead) replaces the
    // stock squid grapple animation; with Phobos off the keys are ignored, so
    // their ART stays unbound then.
    if rules.phobos() {
        if let Some(Some(name)) = rules
            .general
            .parasite_grapple_anim
            .as_ref()
            .map(|name| name.as_deref())
        {
            insert(name);
        }
        for warhead in rules.warheads_iter() {
            if let Some(Some(name)) = warhead.parasite_grapple_anim() {
                insert(name);
            }
        }
    }
    roots.into_iter().collect()
}

/// AnimClass asset roots bound tolerantly: a type whose SHP is missing draws
/// nothing, as natively, instead of failing the load.
///
/// Building animations belong here, not in the strict scheduler closure. Art
/// defines building sections no rules list names and whose sprites retail never
/// shipped (`[CAARAY]` with `ActiveAnim=CAARAY_A`), and a few real buildings
/// name animations no archive holds (`GAGAP_A`, `GAREFNL4`), so requiring every
/// art building animation made every retail map fail to load. (Most of the
/// names that first failed were a separate resolver fault, since fixed in
/// `art_data::effect_shp_candidates`.)
pub fn tolerant_anim_class_roots(rules: &RuleSet) -> Vec<String> {
    tolerant_anim_class_roots_for_load(rules, TerrainAssetLoadPhase::Fresh)
}

pub(super) fn tolerant_anim_class_roots_for_load(
    rules: &RuleSet,
    phase: TerrainAssetLoadPhase,
) -> Vec<String> {
    let mut roots = anim_class_roots_for_load(rules, phase);
    roots.extend(
        rules
            .art()
            .building_anim_roots()
            .into_iter()
            .filter(|name| rules.anim_type_names.contains(name)),
    );
    // Slot 9's names are on the rules section (`0x00464450..0x004644FD`), so
    // no art row above reaches them. Unbound, the constructor is refused and
    // Grand_Opening (`0x00446662`) leaves the turret undrawn.
    roots.extend(
        rules
            .all_objects()
            .filter_map(crate::rules::art_data::shp_turret_anim_config)
            .flat_map(|row| {
                let damaged = row.damaged_variant.map(|variant| variant.anim_type);
                std::iter::once(row.anim_type).chain(damaged)
            })
            .filter(|name| rules.anim_type_names.contains(name)),
    );
    roots
}

/// Report how many `anim_class_roots` the tolerant binder could not bind.
///
/// The binder already emits a per-name `warn!`, but a per-name line is invisible
/// in aggregate unless the count is stated once. Retail's standing count on a
/// TEMPERATE map is 35, all building animation names: 28 belong to art sections
/// no `[BuildingTypes]` entry uses, 7 to real buildings whose files no archive
/// holds. A data change shows up as a different number.
pub fn log_unbound_combat_explosion_roots(unbound: usize) {
    if unbound == 0 {
        return;
    }
    log::info!("{unbound} AnimClass animation root(s) did not bind and will draw nothing");
}

/// Overlay type IDs whose native SHP candidates load as an SHP from the active
/// theater's archives. Authored-overlay finalization (`map::authored_overlay`)
/// reads it on graphical and headless loads alike.
///
/// VERA-only, experimental (`docs/en/picture-model-art.md`): a type whose art
/// declares `Picture=` has an image when its picture is found and readable;
/// its SHP is never opened.
pub(super) fn resolved_overlay_shp_ids(
    registry: &OverlayTypeRegistry,
    catalog: &EffectAssetCatalog,
    asset_manager: &AssetManager,
    theater_ext: &str,
    theater_name: &str,
) -> BTreeSet<OverlayId> {
    (0..registry.len().min(usize::from(u16::MAX)))
        .map(|raw_id| raw_id as OverlayId)
        .filter(|&overlay_id| {
            overlay_admitted(
                registry,
                catalog,
                asset_manager,
                overlay_id,
                theater_ext,
                theater_name,
            )
        })
        .collect()
}

/// Whether overlay type `overlay_id` has an image: its declared picture
/// loaded ([`EffectAssetCatalog::bind`]), else its SHP loads
/// ([`load_overlay_shape`]). The one admission authored placement and the
/// start's file inputs read.
fn overlay_admitted(
    registry: &OverlayTypeRegistry,
    catalog: &EffectAssetCatalog,
    asset_manager: &AssetManager,
    overlay_id: OverlayId,
    theater_ext: &str,
    theater_name: &str,
) -> bool {
    let Some(name) = registry.name(overlay_id) else {
        return false;
    };
    match catalog.overlay_pictures.get(&overlay_id) {
        Some(picture) => picture.loaded,
        None => {
            load_overlay_shape(asset_manager, registry, name, theater_ext, theater_name).is_some()
        }
    }
}

/// Resolve the reached OverlayRead5FE928 / InitTheater5FE620 / saved
/// Load5FEAF0 plan once, using native cached LoadFileFromMIX5B40B0 selection.
/// The first physical SHP is the resident image even if its frames are empty.
/// Authored admission, drawing and radar all consume this same resource owner.
pub fn load_overlay_shape(
    asset_manager: &AssetManager,
    registry: &OverlayTypeRegistry,
    name: &str,
    theater_ext: &str,
    theater_name: &str,
) -> Option<(String, ShpFile)> {
    registry
        .shp_candidates(name, theater_ext, theater_name)
        .into_iter()
        .find_map(|candidate| {
            let loaded = asset_manager.load_file_from_mix(&candidate)?;
            let shp = ShpFile::from_bytes(&loaded.bytes).ok()?;
            Some((candidate, shp))
        })
}

fn authoritative_effect_roots(rules: &RuleSet) -> BTreeSet<String> {
    let mut roots = BTreeSet::new();
    let mut insert = |name: &str| {
        if let Some(name) = canonical_asset_id(name) {
            roots.insert(name);
        }
    };

    // Particle images are the only frame counts a consumer asks for
    // (`sim::particles::system_ai`). Every animation producer constructs an
    // `AnimClass`, whose frame bounds come from `bind_anim_class_assets`.
    for particle in rules.particle_types_iter() {
        insert(&particle.image);
    }

    roots
}

fn canonical_asset_id(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_ascii_uppercase())
}

#[cfg(all(test, tests_rules_a_n))]
mod anim_class_root_tests {
    use super::anim_class_roots;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn roots_cover_per_weapon_ares_dominator_animations() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Animations]\n0=VORTEX\n1=BURST\n2=CONTROLFX\n\
             [SuperWeaponTypes]\n0=Storm\n[Storm]\nType=PsychicDominator\n\
             Dominator.FirstAnim=VORTEX\nDominator.SecondAnim=BURST\nDominator.ControlAnim=CONTROLFX\n",
        ))
        .unwrap();
        let roots = anim_class_roots(&rules);
        for name in ["VORTEX", "BURST", "CONTROLFX"] {
            assert!(roots.iter().any(|root| root == name), "{name} missing");
        }
    }

    #[test]
    fn bridge_roots_preserve_literal_factory_tokens_and_unread_types() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            // FX is registered: Ares reads BridgeExplosions Find-only
            // (Buf_General 1005BB00, hook 0x66D55E).
            "[Animations]\n0=FX\n[General]\nMetallicDebris=ONE, FX, none, ,D,ONE\n\
             BridgeExplosions=FX, FX,none,<none>\n",
        ))
        .unwrap();
        let roots = anim_class_roots(&rules);
        for name in ["ONE", " FX", " NONE", " ", "D", "FX"] {
            assert!(roots.iter().any(|root| root == name), "{name:?}: {roots:?}");
        }
        assert!(!roots.iter().any(|root| root == "NONE"));
    }

    /// Every producer that constructs an `AnimClass` needs its type bound by
    /// the loader, or the animation silently draws nothing. The roots come
    /// from rules, so a renamed `[General]` key must show up here.
    #[test]
    fn roots_cover_teleport_superweapon_and_lightning_producers() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            // The weather anims are registered for Ares's Find-only lists.
            "[Animations]\n0=MYCLOUD1\n1=MYCLOUD2\n2=MYBOLT\n\
             [General]\nBehind=MYBEHIND\nWarpOut=MYWARP\nIronCurtainInvokeAnim=MYIRON\n\
             ForceShieldInvokeAnim=MYSHIELD\nIonBlast=MYRING\nNukeTakeOff=MYLIFT\n\
             DominatorFirstAnim=MYHEAD\nDominatorSecondAnim=MYLOC\n\
             WeatherConClouds=MYCLOUD1,MYCLOUD2\nWeatherConBolts=MYBOLT\n\
             [CombatDamage]\nControlledAnimationType=MYMIND\n\
             PermaControlledAnimationType=MYPERMA\n",
        ))
        .expect("rules");
        let roots = anim_class_roots(&rules);
        for name in [
            "MYBEHIND", "MYWARP", "MYIRON", "MYSHIELD", "MYRING", "MYCLOUD1", "MYCLOUD2", "MYBOLT",
            "MYHEAD", "MYLOC", "MYMIND", "MYPERMA", "MYLIFT",
        ] {
            assert!(
                roots.iter().any(|root| root == name),
                "{name} missing: {roots:?}"
            );
        }
    }

    /// Producers that name their type outside any warhead list: the ore
    /// twinkle, the cliff-collapse literals and the rocket's puffs and trail.
    #[test]
    fn roots_cover_ore_twinkle_and_producer_literals() {
        let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nOreTwinkle=MYTWINKLE\n"))
            .expect("rules");
        let roots = anim_class_roots(&rules);
        for name in [
            "MYTWINKLE",
            "XGRYMED1",
            "XGRYMED2",
            "XGRYSML1",
            "V3TAKOFF",
            "V3TRAIL",
        ] {
            assert!(
                roots.iter().any(|root| root == name),
                "{name} missing: {roots:?}"
            );
        }
    }

    /// `[Powerups]` anims reach the binder; a `<none>` token and an absent
    /// row (the default `0,NONE`) contribute no root.
    #[test]
    fn roots_cover_overlay_and_voxel_death_producers() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nBarrelExplode=MYBLAST\n[VoxelAnims]\n0=MYCHUNK\n\
             [MYCHUNK]\nExpireAnim=MYEXPIRE\nBounceAnim=MYBOUNCE\n\
             [Animations]\n999=FIRE3\n",
        ))
        .unwrap();
        let roots = anim_class_roots(&rules);
        for name in ["MYBLAST", "MYEXPIRE", "MYBOUNCE", "FIRE3"] {
            assert!(
                roots.iter().any(|root| root == name),
                "{name} absent: {roots:?}"
            );
        }
    }

    #[test]
    fn roots_cover_powerup_pickup_anims() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Animations]\n0=MONEY\n1=SPEED\n\
             [Powerups]\nMoney=20,MONEY,yes,2000\nUnit=20,<none>,no\nSpeed=10,SPEED,yes,1.2\n\
             Armor=10,UNREGISTERED,yes,1.5\n",
        ))
        .expect("rules");
        let roots = anim_class_roots(&rules);
        assert!(roots.iter().any(|root| root == "MONEY"), "{roots:?}");
        assert!(roots.iter().any(|root| root == "SPEED"), "{roots:?}");
        assert!(
            roots
                .iter()
                .all(|root| root != "NONE" && root != "<NONE>" && root != "UNREGISTERED")
        );
    }

    /// Phobos `Parasite.GrappleAnim` names add their animation types to the
    /// loader roots only while the Phobos switch is on.
    #[test]
    fn roots_include_phobos_parasite_grapple_animations_only_while_on() {
        // The Ares electrocuted-death projection may name AnimTypes[1] when
        // no ELECTRO is registered, so keep a filler there instead of either
        // grapple animation this test checks.
        let fixture = |phobos: &str| {
            format!(
                "[General]\n{phobos}\n[AudioVisual]\nParasite.GrappleAnim=GLOBAL_G\n\
                 [Warheads]\n0=W\n[W]\nParasite.GrappleAnim=WH_G\n\
                 [Animations]\n100=GLOBAL_G\n101=FILLER\n102=WH_G\n"
            )
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(&fixture("Phobos=yes"))).unwrap();
        let roots = anim_class_roots(&rules);
        for name in ["GLOBAL_G", "WH_G"] {
            assert!(roots.iter().any(|root| root == name), "{name}: {roots:?}");
        }
        let off = RuleSet::from_ini(&IniFile::from_str(&fixture("Phobos=no"))).unwrap();
        assert!(!off.phobos(), "master switch stays off");
        let roots = anim_class_roots(&off);
        assert!(
            roots
                .iter()
                .all(|root| root != "GLOBAL_G" && root != "WH_G"),
            "{roots:?}"
        );
    }
}
