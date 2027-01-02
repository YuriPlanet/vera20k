//! `RuleSet::file_inputs_hash`: simulation-relevant picture and model facts
//! bound from game-folder assets.

use std::hash::{Hash, Hasher};

use crate::rules::object_type::ObjectCategory;

use super::super::RuleSet;

impl RuleSet {
    /// VERA: what the simulation takes from the contents of picture and
    /// model files, in one number that a network match's start certifies
    /// (`net::live_commands::StartupAgreement::new`). No room
    /// compares those files, so two games whose rules agree could still time
    /// a building's unfolding, an animation's end or a shot's origin
    /// differently and leave step in mid-match; with this they do not start.
    ///
    /// It folds only what a simulation reader takes from a file: the Buildup
    /// SHP's frame count behind the construction and sale controls, a
    /// resource spawner's frame count, which LeaveRubble images are long
    /// enough, which main voxel models loaded with their first limb's half
    /// sizes, the frame count, bounds and middle frame of each animation that
    /// affects play or that a simulation owner waits on, the first weather
    /// bolt image height that lifts the Lightning Storm clouds (the stock list
    /// and each Ares superweapon's `Lightning.Bolts=` override), whether a
    /// scorching or cratering animation's frame is large, which overlay types
    /// without a CellAnim have an image, and in an Ares game which particle
    /// AlphaImage SHPs loaded. Each is
    /// the fact itself, whichever file gave it (an SHP, a VXL, a picture or
    /// a model), so equal facts fold equally whether or not the retail file
    /// is there. A file that changes only how something looks (other pixels,
    /// another palette, a model's other parts, the file that supplied an
    /// image, the frames of an effect animation that changes nothing but its
    /// picture) leaves the number as it is, so players with such files play
    /// together. Values the INI text decides ride along where they share a
    /// fold; the rules digest compares them already.
    ///
    /// MAINTENANCE: changing what this method folds (or `StateHasher` or any
    /// folded asset catalog) changes the unmodified retail baseline digests in
    /// `rules::retail_art_hash::ORIGINAL_THEATER_ART_HASHES`. Update
    /// those constants and verify
    /// `rules::retail_art_hash::tests::retail_shipped_art_hashes_match_and_ignore_language_archives`
    /// with retail assets whenever this digest changes.
    pub fn file_inputs_hash(&self) -> u64 {
        let mut hasher = crate::util::state_hasher::StateHasher::new();
        b"rules-file-inputs-v1".hash(&mut hasher);
        // Construction and sale timing (`world_spawn::construction`,
        // `production_sell`), TIBTRE timing (`terrain_spawn`) and the rubble
        // a destroyed building leaves (`building_after_destruction`).
        self.buildup_assets.hash(&mut hasher);
        self.terrain_assets.hash(&mut hasher);
        self.rubble_assets.fold_admissions(&mut hasher);
        // Which overlays authored placement admits (`authored_overlay`),
        // from an SHP or a picture alike.
        self.effect_assets.fold_overlay_admission(&mut hasher);
        // IsVoxel and the tilt matrix behind a shot's origin
        // (`combat::area_rocker`, `combat::fire_coord`).
        self.voxel_assets.fold_loaded(&mut hasher);
        // The length and middle frame of each anim that affects play
        // (`anim_class`), and of the ones that pace a deployment
        // (`unit_simple_deploy`), a delayed-fire building's ActiveAnim and
        // SpecialAnim, the Psychic Dominator, the Lightning Storm
        // (`Simulation::anim_stage_and_frames`) and Ares superweapon lists.
        self.art_registry
            .fold_anim_frame_bounds(self.paced_anims(), &mut hasher);
        // `LightningStorm::CreateCloudBolt` (`0x0053A16B`) lifts its clouds
        // by half the first bolt image's height: the stock list, or the
        // active Ares superweapon's own `Lightning.Bolts=` list.
        self.general
            .weather_con_bolts
            .first()
            .map(|bolt| {
                self.art_registry
                    .anim_runtime_config(bolt)
                    .and_then(|config| config.raw_shp_height)
            })
            .hash(&mut hasher);
        self.ares_super_weapon_metadata
            .iter()
            .filter_map(|(id, metadata)| {
                let lightning = metadata.launch().lightning();
                if lightning.cloud_height >= 0 {
                    return None;
                }
                let bolts = lightning.bolts.as_deref()?;
                let height = bolts.first().map(|bolt| {
                    self.art_registry
                        .anim_runtime_config(bolt)
                        .and_then(|config| config.raw_shp_height)
                });
                Some((id.as_str(), height))
            })
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        // The smudge a scorching or cratering anim leaves (`anim_class::ai`).
        self.art_registry.fold_smudge_frame_classes(&mut hasher);
        // Ares picks its own particle simulation for a system whose held
        // type has no loaded AlphaImage (`particles::ares_system`). Without
        // Ares an alpha image only lights and draws.
        if self.ares {
            b"ares-particle-alpha-images-v1".hash(&mut hasher);
            self.particle_types_iter()
                .filter(|particle| self.alpha_images.loaded(&particle.alpha_image))
                .map(|particle| particle.alpha_image.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .hash(&mut hasher);
        }
        hasher.finish()
    }

    /// The picture-only AnimTypes a simulation owner waits on, which
    /// [`Self::file_inputs_hash`] folds with the ones that affect play: each
    /// unit's `DeployingAnim=` and `DeployingAnims=`, a building whose art
    /// sets `IsAnimDelayedFire=yes` and its regular `ActiveAnim`/`SpecialAnim`
    /// entries, the Psychic Dominator's two, the Lightning Storm's clouds and
    /// an Ares superweapon's own `Lightning.Clouds=`/`Lightning.Bolts=`/
    /// `Lightning.Debris=` lists.
    fn paced_anims(&self) -> impl Iterator<Item = &str> {
        let mut anims: Vec<&str> = Vec::new();
        for object in &self.object_list {
            if let Some(name) = object.deploying_anim.as_deref() {
                anims.push(name);
            }
            anims.extend(object.deploying_anims.iter().map(String::as_str));
            if object.category != ObjectCategory::Building {
                continue;
            }
            let Some(entry) = self
                .art_registry
                .resolve_metadata_entry(&object.id, &object.image)
            else {
                continue;
            };
            if !entry.is_anim_delayed_fire {
                continue;
            }
            for anim in &entry.building_anims {
                if anim.native_slot != 3 && anim.native_slot != 10 {
                    continue;
                }
                anims.push(anim.anim_type.as_str());
                if let Some(damaged) = &anim.damaged_variant {
                    anims.push(damaged.anim_type.as_str());
                }
                if let Some(garrisoned) = &anim.garrisoned_variant {
                    anims.push(garrisoned.anim_type.as_str());
                }
            }
        }
        anims.push(self.general.dominator_first_anim.as_str());
        anims.push(self.general.dominator_second_anim.as_str());
        anims.extend(self.general.weather_con_clouds.iter().map(String::as_str));
        for metadata in self.ares_super_weapon_metadata.values() {
            let lightning = metadata.launch().lightning();
            for list in [&lightning.clouds, &lightning.bolts, &lightning.debris] {
                if let Some(names) = list {
                    anims.extend(names.iter().map(String::as_str));
                }
            }
        }
        anims.into_iter()
    }

    /// The first bolt animation whose SHP height lifts the Lightning Storm
    /// clouds: the stock `[General] WeatherConBolts=` first and each Ares
    /// superweapon's own `Lightning.Bolts=` first, when it has one and its
    /// `Lightning.CloudHeight` is negative.
    fn lightning_bolt_height_anims(&self) -> impl Iterator<Item = &str> {
        let general = self.general.weather_con_bolts.first().map(String::as_str);
        let per_weapon = self
            .ares_super_weapon_metadata
            .values()
            .filter_map(|metadata| {
                let lightning = metadata.launch().lightning();
                if lightning.cloud_height >= 0 {
                    return None;
                }
                lightning.bolts.as_deref()?.first().map(String::as_str)
            });
        general.into_iter().chain(per_weapon)
    }

    /// VERA: the game-folder files (a loose file's name, else an archive's,
    /// `retail_sources::game_folder_file`) that change what
    /// [`Self::file_inputs_hash`] folds, in name order: each supplies a
    /// picture or model whose folded value is not the one the copy a retail
    /// install reads gives, or one a retail install lacks. Empty for a game
    /// whose folder changes none, a graphics pack that only redraws
    /// included. Each binder notes them as it reads
    /// (`retail_sources::FolderFiles`), and a refused start names them
    /// (`agreement::start_changes_text`).
    pub fn file_input_folder_files(&self) -> Vec<String> {
        let mut files: std::collections::BTreeSet<&str> = self
            .art_registry
            .anim_folder_files(self.paced_anims(), self.lightning_bolt_height_anims());
        files.extend(self.buildup_assets.folder_files());
        files.extend(self.terrain_assets.folder_files());
        files.extend(self.rubble_assets.folder_files());
        files.extend(self.effect_assets.overlay_picture_files());
        files.extend(self.voxel_assets.folder_files());
        if self.ares {
            files.extend(
                self.particle_types_iter()
                    .filter_map(|particle| self.alpha_images.folder_file(&particle.alpha_image)),
            );
        }
        files.into_iter().map(str::to_owned).collect()
    }
}
