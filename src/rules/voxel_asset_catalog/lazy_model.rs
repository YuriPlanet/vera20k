//! The browser build's declared models (VERA-only, experimental,
//! `docs/picture-model-art.md`), decoded in full when first drawn.
//!
//! Binding admits every `Model=` of the rules, as the desktop does: it reads
//! and decodes each file, refuses the same ones, takes the same digest and
//! the same tilt half sizes from the same bytes at the same time, so the
//! catalog hashes and the simulation read what they read on the desktop. It
//! then keeps of a decode only what admission checks (the nodes and the
//! vertex positions, [`admission_skeleton`]) until binding ends, and nothing
//! after: the geometry and textures a renderer needs are decoded again from
//! the file the first time something draws the model. Wasm memory never
//! shrinks, and a match draws a fraction of the models its rules declare.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::assets::mix_archive::Reread;
use crate::assets::model_file::Model;

/// One declared model file, shared by every section that declares it.
pub struct LazyModel {
    /// The file name, for the logs.
    file: String,
    /// Where the file is read again; None only for a model decoded already.
    source: Option<Reread>,
    /// FNV-1a of the bytes admission decoded: a read whose bytes differ
    /// draws nothing rather than another model than the one admitted.
    digest: u64,
    /// About how many bytes the full decode holds ([`decoded_bytes`]).
    bytes: usize,
    /// While binding runs: what admission checks of the decode.
    admission: Mutex<Option<Arc<Model>>>,
    /// The full decode, from the first draw on.
    drawn: OnceLock<Arc<Model>>,
}

impl std::fmt::Debug for LazyModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LazyModel")
            .field("file", &self.file)
            .field("digest", &format_args!("{:016x}", self.digest))
            .field("decoded", &self.is_decoded())
            .finish()
    }
}

impl LazyModel {
    /// `model`, decoded at binding from the bytes of `file` whose digest is
    /// `digest`: its skeleton serves the admissions of the file until
    /// [`end_binding`].
    pub fn admitting(file: String, source: Option<Reread>, digest: u64, model: Model) -> Self {
        let bytes = decoded_bytes(&model);
        Self {
            file,
            source,
            digest,
            bytes,
            admission: Mutex::new(Some(Arc::new(admission_skeleton(model)))),
            drawn: OnceLock::new(),
        }
    }

    /// `model`, decoded at binding and admitted already (a `NoSpawnAlt=`
    /// model): nothing of it is kept.
    pub fn released(file: String, source: Option<Reread>, digest: u64, model: &Model) -> Self {
        Self {
            file,
            source,
            digest,
            bytes: decoded_bytes(model),
            admission: Mutex::new(None),
            drawn: OnceLock::new(),
        }
    }

    /// A model decoded already (tests of drawing).
    pub fn decoded(model: Arc<Model>) -> Self {
        let bytes = decoded_bytes(&model);
        Self {
            file: String::new(),
            source: None,
            digest: 0,
            bytes,
            admission: Mutex::new(None),
            drawn: OnceLock::from(model),
        }
    }

    /// What an admission checks: the binding's skeleton; past binding, the
    /// full model.
    pub fn admission(&self) -> Arc<Model> {
        let held = self
            .admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        held.unwrap_or_else(|| Arc::clone(self.drawn()))
    }

    pub fn is_decoded(&self) -> bool {
        self.drawn.get().is_some()
    }

    fn drawn(&self) -> &Arc<Model> {
        self.drawn.get_or_init(|| self.decode())
    }

    /// The full model, read and decoded again; an empty one, which draws
    /// nothing, when the file cannot be read again, its bytes differ from
    /// the admitted ones, or they no longer decode.
    fn decode(&self) -> Arc<Model> {
        let decoded = match self.source.as_ref().and_then(Reread::read) {
            Some(bytes) if super::fnv1a64(&bytes) == self.digest => {
                Model::from_glb(&bytes).map_err(|error| error.to_string())
            }
            Some(_) => Err("its bytes differ from those bound".into()),
            None => Err("it cannot be read again".into()),
        };
        match decoded {
            Ok(model) => {
                log::info!(
                    "Model={} decoded when first drawn ({:.1} MiB)",
                    self.file,
                    mib(decoded_bytes(&model))
                );
                Arc::new(model)
            }
            Err(why) => {
                log::warn!("Model={} is not drawn: {why}", self.file);
                Arc::new(empty())
            }
        }
    }
}

impl std::ops::Deref for LazyModel {
    type Target = Model;

    /// The full model, decoded the first time.
    fn deref(&self) -> &Model {
        self.drawn()
    }
}

/// Binding is over: drop the skeletons `models` hold for admission, and log
/// how many were declared, how many are decoded already and how much the
/// others' decodes wait for their first draw. A file several sections
/// declare may be listed more than once.
pub fn end_binding<'a>(models: impl Iterator<Item = &'a Arc<LazyModel>>) {
    let mut seen = std::collections::BTreeSet::new();
    let (mut declared, mut decoded, mut waiting) = (0, 0, 0);
    for model in models {
        if !seen.insert(Arc::as_ptr(model)) {
            continue;
        }
        *model
            .admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        declared += 1;
        if model.is_decoded() {
            decoded += 1;
        } else {
            waiting += model.bytes;
        }
    }
    if declared > 0 {
        log::info!(
            "Declared models: {declared} bound, {decoded} decoded; \
             {:.1} MiB of geometry and textures decode when first drawn",
            mib(waiting)
        );
    }
}

/// `model` with only what admission reads of it (`Model::part`,
/// `Model::body_bounds`): its nodes and tree, and its meshes' vertex
/// positions, which give the same bounds; no images, animations, normals,
/// texture coordinates, colours or indices. Never drawn.
fn admission_skeleton(mut model: Model) -> Model {
    model.images = Vec::new();
    model.animations = Vec::new();
    for primitive in model
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        primitive.normals = None;
        primitive.uvs = None;
        primitive.colors = None;
        primitive.indices = Vec::new();
    }
    model
}

/// About how many bytes `model`'s vertex, index, image and key data hold.
fn decoded_bytes(model: &Model) -> usize {
    let primitives: usize = model
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.primitives)
        .map(|p| {
            p.positions.len() * 12
                + p.normals.as_ref().map_or(0, |n| n.len() * 12)
                + p.uvs.as_ref().map_or(0, |uvs| uvs.len() * 8)
                + p.colors.as_ref().map_or(0, |c| c.len() * 16)
                + p.indices.len() * 4
        })
        .sum();
    let images: usize = model.images.iter().map(|image| image.rgba.len()).sum();
    let keys: usize = model
        .animations
        .iter()
        .flat_map(|animation| &animation.channels)
        .map(|channel| channel.times.len() * 4 + channel.values.len() * 16)
        .sum();
    primitives + images + keys
}

fn mib(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn empty() -> Model {
    Model {
        nodes: Vec::new(),
        parents: Vec::new(),
        roots: Vec::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        images: Vec::new(),
        animations: Vec::new(),
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::assets::model_file::{ModelPart, test_glb::box_model};

    fn lazy(bytes: &[u8]) -> LazyModel {
        let model = Model::from_glb(bytes).unwrap();
        LazyModel::admitting(
            "TANK.GLB".into(),
            Some(Reread::from(Arc::<[u8]>::from(bytes))),
            super::super::fnv1a64(bytes),
            model,
        )
    }

    /// Admission reads the binding's skeleton, which gives the full model's
    /// parts and body bounds; nothing is decoded until the first draw,
    /// which decodes the file in full once.
    #[test]
    fn admission_checks_the_skeleton_and_the_first_draw_decodes_in_full() {
        let glb = box_model(2.0, 1.0, 4.0, &["turret0"]);
        let full = Model::from_glb(&glb).unwrap();
        let model = Arc::new(lazy(&glb));
        let skeleton = model.admission();
        assert_eq!(skeleton.body_bounds(), full.body_bounds());
        assert_eq!(
            skeleton.part(ModelPart::Turret(0)),
            full.part(ModelPart::Turret(0))
        );
        assert!(skeleton.meshes[0].primitives[0].indices.is_empty());
        end_binding([&model, &model].into_iter());
        assert!(
            model.admission.lock().unwrap().is_none(),
            "skeleton dropped"
        );
        assert!(!model.is_decoded());
        assert_eq!(*model.drawn(), Arc::new(full));
        let first = Arc::as_ptr(model.drawn());
        assert_eq!(Arc::as_ptr(&model.admission()), first, "decoded once");
        assert!(model.is_decoded());
    }

    /// A first draw whose file now holds other bytes draws an empty model
    /// rather than one that was not admitted.
    #[test]
    fn a_file_whose_bytes_changed_draws_nothing() {
        let glb = box_model(2.0, 1.0, 4.0, &[]);
        let other = box_model(3.0, 1.0, 4.0, &[]);
        let model = LazyModel::released(
            "TANK.GLB".into(),
            Some(Reread::from(Arc::<[u8]>::from(other.as_slice()))),
            super::super::fnv1a64(&glb),
            &Model::from_glb(&glb).unwrap(),
        );
        assert!(model.nodes.is_empty());
        assert!(model.body_bounds().is_none());
    }
}
