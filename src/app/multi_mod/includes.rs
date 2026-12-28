//! Which mod's copy an include list in a stack means.
//!
//! An include list names a file but not whose, and the game looks every name
//! up in the one staged folder. Two mods that each include their own
//! `units.ini` would share the later mod's copy, so the other copies are
//! staged under names of their own and the lists that mean them follow.
//!
//! A mod's list means the mod's own file, unless a later mod replaces it: a
//! patch ships `units.ini` without including it itself. A file the mod does
//! not ship is the nearest earlier mod's. Copies that say the same stay one
//! file, which the game reads once, in the first mod's turn: read again in a
//! later one it would undo what the mods between changed.
//!
//! Lists inside MIX archives, encrypted INIs and maps cannot follow a renamed
//! file. They get the copy that keeps the plain name.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use super::{ini_header, normalize_ares_includes_to_phobos, uses_ares_includes};
use crate::util::{content_crypt, file_system};

/// The loose files at the top of one mod's folder that a list can name.
#[derive(Default)]
pub(super) struct ModFiles {
    /// Its core INI roots, by lowercase name. The composer stages these.
    pub roots: BTreeMap<String, PathBuf>,
    /// Its other files, by lowercase name.
    pub others: BTreeMap<String, LooseFile>,
    /// The core INI roots its archives hold, and the archived files those
    /// list, by lowercase name.
    pub archived: BTreeMap<String, Vec<u8>>,
    /// A client's own installation. Its archives can list anything, so its
    /// copies keep their names.
    pub is_client: bool,
}

pub(super) struct LooseFile {
    pub name: String,
    pub path: PathBuf,
}

/// One file to stage in place of, or beside, the plain copy of its name.
pub(super) enum StagedInclude {
    Link { source: PathBuf, name: String },
    Bytes { name: String, bytes: Vec<u8> },
}

pub(super) struct IncludePlan {
    mods: Vec<ModFiles>,
    /// Per mod, the names each of its files lists.
    lists: Vec<HashMap<String, Vec<String>>>,
    /// Per mod, the names in its lists that cannot be rewritten.
    fixed: Vec<HashSet<String>>,
    /// Per mod, whose copy a name in its lists means, where that copy is
    /// staged under another name ([`Self::staged_name`]).
    renames: Vec<HashMap<String, usize>>,
    /// For a name with several copies, the mod whose copy keeps it. `None`
    /// leaves the name to a core root or to the original game's file.
    keepers: HashMap<String, Option<usize>>,
    /// Files whose `[#include]` becomes `[$Include]`.
    normalized: BTreeSet<(usize, String)>,
}

impl IncludePlan {
    /// `stock_roots`: the original game's name of each core root that the
    /// stack loads first and then two or more mods' own on top of.
    pub fn new(mods: Vec<ModFiles>, stock_roots: &HashSet<String>) -> Result<Self, String> {
        let mut plan = Self {
            lists: vec![HashMap::new(); mods.len()],
            fixed: vec![HashSet::new(); mods.len()],
            renames: vec![HashMap::new(); mods.len()],
            keepers: HashMap::new(),
            normalized: BTreeSet::new(),
            mods,
        };
        plan.read_lists()?;
        let included = plan.included_by_own_roots();
        plan.choose_keepers(&included, stock_roots);
        let worlds = Worlds {
            included,
            stock_roots,
        };
        for (index, lists) in plan.lists.iter().enumerate() {
            for name in lists.values().flatten() {
                let Some(&keeper) = plan.keepers.get(name) else {
                    continue;
                };
                if plan.renames[index].contains_key(name) {
                    continue;
                }
                let Some(owner) = plan.owner(index, name, &worlds) else {
                    continue;
                };
                let same = plan.first_alike(owner, keeper, name, &worlds)?;
                if Some(same) != keeper {
                    plan.renames[index].insert(name.clone(), same);
                }
            }
        }
        Ok(plan)
    }

    /// The name of mod `owner`'s copy of `name` where it gives up that name.
    fn staged_name(owner: usize, name: &str) -> String {
        format!("mm-{owner:02}-inc-{name}")
    }

    /// Read the include lists of every root and `.ini`, and of any other file
    /// one of those lists.
    fn read_lists(&mut self) -> Result<(), String> {
        for (index, files) in self.mods.iter().enumerate() {
            let lists = &mut self.lists[index];
            let fixed = &mut self.fixed[index];
            let mut waiting: Vec<String> = files
                .roots
                .keys()
                .chain(files.others.keys().filter(|name| name.ends_with(".ini")))
                .cloned()
                .collect();
            for (name, bytes) in &files.archived {
                let listed = listed_names(bytes);
                fixed.extend(listed.iter().cloned());
                waiting.extend(listed.iter().cloned());
                lists.insert(name.clone(), listed);
            }
            while let Some(name) = waiting.pop() {
                let Some(path) = files.path(&name).filter(|_| !lists.contains_key(&name)) else {
                    continue;
                };
                let bytes = read(path)?;
                let is_encrypted = content_crypt::is_encrypted(&bytes);
                // One the game never reads must not stop the stack.
                let text = content_crypt::decode(bytes, None).unwrap_or_else(|error| {
                    log::warn!("{} was not searched for includes: {error}", path.display());
                    Vec::new()
                });
                let listed = listed_names(&text);
                if is_encrypted {
                    fixed.extend(listed.iter().cloned());
                }
                waiting.extend(listed.iter().cloned());
                lists.insert(name, listed);
            }
        }
        Ok(())
    }

    /// Per mod, its files that its own roots reach. A mode's INI is a root
    /// too, and so is any other INI that nothing in the mod lists, unless an
    /// earlier mod lists it: that one is a patch for the earlier mod.
    fn included_by_own_roots(&self) -> Vec<HashSet<String>> {
        let mut named_earlier: HashSet<&String> = HashSet::new();
        let mut all = Vec::with_capacity(self.mods.len());
        for (files, lists) in self.mods.iter().zip(&self.lists) {
            let listed: HashSet<&String> = lists.values().flatten().collect();
            let mut waiting: Vec<&String> = lists
                .keys()
                .filter(|name| {
                    files.roots.contains_key(*name)
                        || files.archived.contains_key(*name)
                        || !listed.contains(name) && !named_earlier.contains(name)
                })
                .collect();
            let mut included = HashSet::new();
            let mut named = HashSet::new();
            while let Some(name) = waiting.pop() {
                for child in lists.get(name).into_iter().flatten() {
                    named.insert(child);
                    if files.others.contains_key(child) && included.insert(child.clone()) {
                        waiting.push(child);
                    }
                }
            }
            named_earlier.extend(named);
            all.push(included);
        }
        all
    }

    fn choose_keepers(&mut self, included: &[HashSet<String>], stock_roots: &HashSet<String>) {
        let listed: BTreeSet<&String> = self
            .lists
            .iter()
            .flat_map(|lists| lists.values().flatten())
            .chain(stock_roots)
            .collect();
        for name in listed {
            let owners: Vec<usize> = (0..self.mods.len())
                .filter(|&index| self.mods[index].others.contains_key(name))
                .collect();
            let is_root = self.mods.iter().any(|files| files.roots.contains_key(name));
            let stays_stock = stock_roots.contains(name);
            if owners.is_empty() || owners.len() < 2 && !is_root && !stays_stock {
                continue;
            }
            let unseen = owners
                .iter()
                .copied()
                .rev()
                .find(|&index| self.mods[index].is_client || self.fixed[index].contains(name))
                .map(|index| self.patch_after(index, name, included).unwrap_or(index));
            let keeper = unseen.or(owners.last().copied());
            self.keepers
                .insert(name.clone(), keeper.filter(|_| !is_root && !stays_stock));
        }
    }

    /// The mod whose copy `name` means in a list of mod `index`.
    fn owner(&self, index: usize, name: &String, worlds: &Worlds<'_>) -> Option<usize> {
        let ships = |index: &usize| self.mods[*index].others.contains_key(name);
        if worlds.stock_roots.contains(name) {
            // Another mod's list means the original game's file.
            return Some(index).filter(ships);
        }
        let own = (0..=index)
            .rev()
            .find(|earlier| ships(earlier) || self.mods[*earlier].roots.contains_key(name))
            .filter(ships)?;
        let patch = self.patch_after(index, name, &worlds.included);
        Some(patch.unwrap_or(own))
    }

    /// The copy that stands for every one that says the same as mod
    /// `owner`'s: the one that keeps the name, else the first mod's. A mod
    /// between with another copy keeps them apart, or its copy would come last.
    fn first_alike(
        &self,
        owner: usize,
        keeper: Option<usize>,
        name: &String,
        worlds: &Worlds<'_>,
    ) -> Result<usize, String> {
        let ships = |index: &usize| self.mods[*index].others.contains_key(name);
        'others: for other in keeper.into_iter().chain((0..owner).filter(ships)) {
            for index in (owner.min(other)..=owner.max(other)).filter(ships) {
                if !self.alike(owner, index, name, worlds, &mut HashSet::new())? {
                    continue 'others;
                }
            }
            return Ok(other);
        }
        Ok(owner)
    }

    /// Whether two mods' copies of a file hold the same bytes and their lists
    /// mean files that are alike as well.
    fn alike(
        &self,
        one: usize,
        two: usize,
        name: &String,
        worlds: &Worlds<'_>,
        compared: &mut HashSet<(usize, usize, String)>,
    ) -> Result<bool, String> {
        // Files that list each other are alike unless something else differs.
        if one == two || !compared.insert((one, two, name.clone())) {
            return Ok(true);
        }
        let text = |index: usize| read(&self.mods[index].others[name].path);
        if text(one)? != text(two)? {
            return Ok(false);
        }
        for child in self.lists[one].get(name).into_iter().flatten() {
            let meant = |index: usize| {
                self.owner(index, child, worlds)
                    .or_else(|| self.plain_owner(child))
            };
            let alike = match (meant(one), meant(two)) {
                (Some(one), Some(two)) => self.alike(one, two, child, worlds, compared)?,
                (one, two) => one == two,
            };
            if !alike {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The staged name of the copy of `name` that `root`, a core root of mod
    /// `index`, reaches, where that copy is staged under another name.
    pub fn renamed_below(&self, index: usize, root: &str, name: &str) -> Option<String> {
        let owner = *self.renames[index].get(name)?;
        let mut seen = HashSet::new();
        let mut waiting = vec![root];
        while let Some(file) = waiting.pop() {
            for child in self.lists[index].get(file).into_iter().flatten() {
                if child == name {
                    return Some(Self::staged_name(owner, name));
                }
                if seen.insert(child) {
                    waiting.push(child);
                }
            }
        }
        None
    }

    /// The last mod after `index` that ships `name` without including it.
    fn patch_after(
        &self,
        index: usize,
        name: &String,
        included: &[HashSet<String>],
    ) -> Option<usize> {
        (index + 1..self.mods.len()).rev().find(|&later| {
            let files = &self.mods[later];
            files.others.contains_key(name) && !files.is_client && !included[later].contains(name)
        })
    }

    /// Whether a list in this file of mod `index` names a renamed copy.
    pub fn renames_in(&self, index: usize, file: &str) -> bool {
        let mut listed = self.lists[index].get(file).into_iter().flatten();
        listed.any(|name| self.renames[index].contains_key(name))
    }

    /// Whether the plain name of this file of mod `index` belongs to another
    /// file, so that this one is not staged under it.
    pub fn gives_up_name(&self, index: usize, name: &str) -> bool {
        self.keepers
            .get(name)
            .is_some_and(|keeper| *keeper != Some(index))
    }

    /// `bytes`, an INI of mod `index`, with its lists naming the staged files.
    pub fn rewrite(&self, index: usize, bytes: Vec<u8>) -> Vec<u8> {
        let renames = &self.renames[index];
        if renames.is_empty() {
            return bytes;
        }
        let mut out = Vec::with_capacity(bytes.len());
        for line in lines(&bytes) {
            let renamed = line.included.as_ref().and_then(|range| {
                let name = std::str::from_utf8(&line.text[range.clone()]).ok()?;
                let name = name.to_ascii_lowercase();
                Some((range, Self::staged_name(*renames.get(&name)?, &name)))
            });
            match renamed {
                Some((range, staged)) => {
                    out.extend_from_slice(&line.text[..range.start]);
                    out.extend_from_slice(staged.as_bytes());
                    out.extend_from_slice(&line.text[range.end..]);
                }
                None => out.extend_from_slice(line.text),
            }
        }
        out
    }

    /// Mod `index`'s root `bytes` now loads under `[$Include]`: so must the
    /// `[#include]` files it reaches.
    pub fn normalize_below(&mut self, index: usize, bytes: &[u8]) -> Result<(), String> {
        let mut waiting: VecDeque<(usize, String)> = listed_names(bytes)
            .into_iter()
            .map(|name| (index, name))
            .collect();
        while let Some((reader, name)) = waiting.pop_front() {
            let Some(owner) = self.staged_owner(reader, &name) else {
                continue;
            };
            let bytes = read(&self.mods[owner].others[&name].path)?;
            if uses_ares_includes(&bytes) && self.normalized.insert((owner, name)) {
                waiting.extend(listed_names(&bytes).into_iter().map(|name| (owner, name)));
            }
        }
        Ok(())
    }

    /// The mod whose file mod `reader` gets for `name` once all is staged.
    fn staged_owner(&self, reader: usize, name: &str) -> Option<usize> {
        let renamed = self.renames[reader].get(name).copied();
        renamed.or_else(|| self.plain_owner(name))
    }

    /// The mod whose file has the plain `name` in the stage.
    fn plain_owner(&self, name: &str) -> Option<usize> {
        match self.keepers.get(name) {
            Some(keeper) => *keeper,
            None => (0..self.mods.len())
                .rev()
                .find(|&index| self.mods[index].others.contains_key(name)),
        }
    }

    /// Every file that is staged under another name or with other text. All
    /// other files stay as the general overlay stages them.
    pub fn staged(&self) -> Result<Vec<StagedInclude>, String> {
        let mut out = Vec::new();
        for (index, files) in self.mods.iter().enumerate() {
            for (key, file) in &files.others {
                let copied = self
                    .renames
                    .iter()
                    .any(|renames| renames.get(key) == Some(&index));
                let copy = copied.then(|| Self::staged_name(index, key));
                let normalize = self.normalized.contains(&(index, key.clone()));
                if !normalize && !self.renames_in(index, key) {
                    out.extend(copy.map(|name| StagedInclude::Link {
                        source: file.path.clone(),
                        name,
                    }));
                    continue;
                }
                let plain = (self.plain_owner(key) == Some(index)).then(|| file.name.clone());
                let names: Vec<String> = copy.into_iter().chain(plain).collect();
                if names.is_empty() {
                    continue;
                }
                let mut bytes = self.rewrite(index, read(&file.path)?);
                if normalize {
                    bytes = normalize_ares_includes_to_phobos(&bytes);
                }
                out.extend(names.into_iter().map(|name| StagedInclude::Bytes {
                    name,
                    bytes: bytes.clone(),
                }));
            }
        }
        Ok(out)
    }
}

/// What decides whose copy a list means.
struct Worlds<'a> {
    /// Per mod, its files that its own roots reach.
    included: Vec<HashSet<String>>,
    stock_roots: &'a HashSet<String>,
}

impl ModFiles {
    fn path(&self, name: &str) -> Option<&Path> {
        self.roots
            .get(name)
            .or_else(|| self.others.get(name).map(|file| &file.path))
            .map(PathBuf::as_path)
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    file_system::read(path).map_err(|error| format!("Could not read {}: {error}", path.display()))
}

struct Line<'a> {
    text: &'a [u8],
    /// Where the file name stands, in a line of `[$Include]` or `[#include]`.
    included: Option<std::ops::Range<usize>>,
    ares: bool,
}

/// The document's physical lines, each with its line end.
fn lines(bytes: &[u8]) -> impl Iterator<Item = Line<'_>> {
    let mut section = None;
    bytes
        .split_inclusive(|&byte| byte == b'\n')
        .enumerate()
        .map(move |(index, text)| {
            let unmarked = match index {
                0 => text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text),
                _ => text,
            };
            let mut included = None;
            if let Some(name) = ini_header(unmarked) {
                section = if name.eq_ignore_ascii_case(b"#include") {
                    Some(true)
                } else if name.eq_ignore_ascii_case(b"$Include") {
                    Some(false)
                } else {
                    None
                };
            } else if section.is_some() {
                included = value_range(text);
            }
            Line {
                text,
                included,
                ares: section == Some(true),
            }
        })
}

/// The trimmed value of a `key=value ; note` line.
fn value_range(line: &[u8]) -> Option<std::ops::Range<usize>> {
    let end = line
        .iter()
        .position(|&byte| byte == b';')
        .unwrap_or(line.len());
    let start = line[..end].iter().position(|&byte| byte == b'=')? + 1;
    let value = &line[start..end];
    let start = start + (value.len() - value.trim_ascii_start().len());
    let end = start + value.trim_ascii().len();
    (start < end).then_some(start..end)
}

/// The names the document's include list gives, in lowercase. Only names of
/// loose files count: the game looks up no folders. As for the game,
/// `[$Include]` makes `[#include]` inert. A last line without a line end
/// counts, though some games skip it: a name too many does no harm.
pub(super) fn listed_names(bytes: &[u8]) -> Vec<String> {
    let only_ares = uses_ares_includes(bytes);
    lines(bytes)
        .filter(|line| line.ares == only_ares)
        .filter_map(|line| std::str::from_utf8(&line.text[line.included?]).ok())
        .filter(|name| name.is_ascii() && !name.contains(['/', '\\']))
        .map(str::to_ascii_lowercase)
        .collect()
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use std::path::Path;

    use crate::app::mods::ActiveMod;
    use crate::app::multi_mod::compose_in;
    use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};

    /// A Mods folder with these files, and the named mods of it as one stack.
    fn stack(mods: &[&str], files: &[(&str, &str)]) -> (tempfile::TempDir, ActiveMod) {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mods: Vec<String> = mods.iter().map(|name| (*name).to_owned()).collect();
        let stack = compose_in(folder.path(), &mods, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        for (name, text) in files {
            let kept = std::fs::read_to_string(folder.path().join(name)).unwrap();
            assert_eq!(kept, *text, "{name} is the player's own");
        }
        (folder, stack)
    }

    /// `[Test]` of the stack's root `name` as the game loads it, where the
    /// original game's `rulesmd.ini` is `stock`.
    fn loaded(stack: &ActiveMod, name: &str, stock: &str) -> Vec<(String, String)> {
        let game = tempfile::tempdir().unwrap();
        std::fs::write(game.path().join("rulesmd.ini"), stock).unwrap();
        for file in std::fs::read_dir(&*stack.dir).unwrap() {
            let file = file.unwrap();
            if file.file_type().unwrap().is_file() {
                std::fs::copy(file.path(), game.path().join(file.file_name())).unwrap();
            }
        }
        let assets = AssetManager::from_loose_root_for_test(game.path());
        let selected = crate::rules::retail_sources::select_ini(&assets, name).unwrap();
        let section = selected.ini.section("Test").unwrap();
        let mut entries: Vec<(String, String)> = section
            .keys()
            .map(|key| (key.to_owned(), section.raw_value(key).unwrap().to_owned()))
            .collect();
        entries.sort();
        entries
    }

    fn entries(text: &str) -> Vec<(String, String)> {
        text.split_whitespace()
            .map(|entry| entry.split_once('=').unwrap())
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    }

    fn has(stack: &ActiveMod, name: &str) -> bool {
        Path::new(&*stack.dir).join(name).exists()
    }

    #[test]
    fn each_mods_own_file_of_one_name_loads_in_its_turn() {
        let files = [
            ("A/rulesmd.ini", "[$Include]\n1=units.ini\n[Test]\nRoot=a\n"),
            (
                "A/units.ini",
                "[$Include]\n1=Tanks.ini\n[Test]\nA=units\nBoth=a\n",
            ),
            ("A/tanks.ini", "[Test]\nATank=yes\nTank=a\n"),
            // Read the Ares way, with a note and a file in another case.
            (
                "B/rulesmd.ini",
                "[#include]\n1=UNITS.INI ; ours\n[Test]\nRoot=b\n",
            ),
            (
                "B/Units.ini",
                "[#include]\n1=tanks.ini\n[Test]\nB=units\nBoth=b\n",
            ),
            ("B/tanks.ini", "[Test]\nBTank=yes\nTank=b\n"),
        ];
        let (_mods, ab) = stack(&["A", "B"], &files);
        assert_eq!(
            loaded(&ab, "mm-rules.ini", "[Test]\nStock=1\n"),
            entries("A=units ATank=yes B=units BTank=yes Both=b Root=b Stock=1 Tank=b")
        );
        let (_mods, ba) = stack(&["B", "A"], &files);
        assert_eq!(
            loaded(&ba, "mm-rules.ini", "[Test]\nStock=1\n"),
            entries("A=units ATank=yes B=units BTank=yes Both=a Root=a Stock=1 Tank=a")
        );
    }

    #[test]
    fn a_file_shared_by_different_roots_stays_each_mods_own() {
        let (_mods, stack) = stack(
            &["Rules", "Art"],
            &[
                ("Rules/rulesmd.ini", "[$Include]\n1=shared.ini\n"),
                ("Rules/shared.ini", "[Test]\nFrom=rules\n"),
                ("Art/artmd.ini", "[$Include]\n1=shared.ini\n"),
                ("Art/shared.ini", "[Test]\nFrom=art\n"),
                // A mode's INI is a root as well.
                ("Rules/mymode.ini", "[$Include]\n1=shared.ini\n"),
            ],
        );
        assert_eq!(loaded(&stack, "rulesmd.ini", ""), entries("From=rules"));
        assert_eq!(loaded(&stack, "artmd.ini", ""), entries("From=art"));
        assert_eq!(loaded(&stack, "mymode.ini", ""), entries("From=rules"));
    }

    #[test]
    fn a_patch_replaces_the_file_of_the_mod_before_it() {
        let files = [
            ("Base/rulesmd.ini", "[$Include]\n1=units.ini\n2=tanks.ini\n"),
            ("Base/units.ini", "[Test]\nUnits=base\nBase=yes\n"),
            ("Base/tanks.ini", "[Test]\nTanks=base\n"),
            // Includes neither from a root: one of its files lists the other.
            (
                "Patch/units.ini",
                "[$Include]\n1=tanks.ini\n[Test]\nUnits=patch\n",
            ),
            ("Patch/tanks.ini", "[Test]\nTanks=patch\n"),
            // Without a game file it would be a pack of map additions.
            ("Patch/tank.shp", ""),
            ("Other/rulesmd.ini", "[$Include]\n1=units.ini\n"),
            ("Other/units.ini", "[Test]\nOther=yes\n"),
        ];
        let (_mods, two) = stack(&["Base", "Patch"], &files);
        assert_eq!(
            loaded(&two, "rulesmd.ini", ""),
            entries("Tanks=patch Units=patch")
        );
        let (_mods, three) = stack(&["Base", "Patch", "Other"], &files);
        assert_eq!(
            loaded(&three, "mm-rules.ini", "[Test]\nStock=1\n"),
            entries("Other=yes Stock=1 Tanks=patch Units=patch")
        );
    }

    #[test]
    fn map_additions_replace_no_included_file() {
        let (_mods, stack) = stack(
            &["Base", "Additions"],
            &[
                ("Base/rulesmd.ini", "[$Include]\n1=vehicle.ini\n"),
                ("Base/vehicle.ini", "[Test]\nFrom=base\n"),
                ("Additions/vehicle.ini", "[Test]\nFrom=additions\n"),
            ],
        );
        assert_eq!(loaded(&stack, "rulesmd.ini", ""), entries("From=base"));
    }

    #[test]
    fn equal_copies_load_once_so_changes_to_them_stay() {
        let common = "[$Include]\n1=more.ini\n[Test]\nCost=100\n";
        let files = |more: &'static str| {
            [
                ("A/rulesmd.ini", "[$Include]\n1=common.ini\n2=a.ini\n"),
                ("A/common.ini", common),
                ("A/more.ini", "[Test]\nMore=1\n"),
                ("A/a.ini", "[Test]\nCost=150\n"),
                ("B/rulesmd.ini", "[$Include]\n1=common.ini\n"),
                ("B/common.ini", common),
                ("B/more.ini", more),
            ]
        };
        let (_mods, same) = stack(&["A", "B"], &files("[Test]\nMore=1\n"));
        assert_eq!(
            loaded(&same, "mm-rules.ini", "[Test]\nStock=1\n"),
            entries("Cost=150 More=1 Stock=1")
        );
        // Of the same text, but with another file below it.
        let (_mods, other) = stack(&["A", "B"], &files("[Test]\nMore=2\n"));
        assert_eq!(
            loaded(&other, "mm-rules.ini", "[Test]\nStock=1\n"),
            entries("Cost=100 More=2 Stock=1")
        );
    }

    #[test]
    fn a_mod_with_its_rules_in_an_archive_is_no_patch() {
        let (mods, _) = stack(
            &["Loose", "Packed"],
            &[
                ("Loose/rulesmd.ini", "[$Include]\n1=units.ini\n"),
                ("Loose/units.ini", "[Test]\nFrom=loose\n"),
                ("Packed/units.ini", "[Test]\nFrom=packed\n"),
            ],
        );
        let rules = b"[$Include]\n1=units.ini\n";
        std::fs::write(
            mods.path().join("Packed/expandmd99.mix"),
            crate::assets::mix_archive::test_support::make_new_format_mix_bytes(&[(
                "rulesmd.ini",
                rules,
            )]),
        )
        .unwrap();
        let both = ["Loose".to_owned(), "Packed".to_owned()];
        let compose = || compose_in(mods.path(), &both, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let stack = compose();
        assert_eq!(loaded(&stack, "rulesmd.ini", ""), entries("From=loose"));
        let plain = std::fs::read_to_string(Path::new(&*stack.dir).join("units.ini")).unwrap();
        assert_eq!(plain, "[Test]\nFrom=packed\n");

        // One whose archived INIs do not list the file is a patch.
        std::fs::write(
            mods.path().join("Packed/expandmd99.mix"),
            crate::assets::mix_archive::test_support::make_new_format_mix_bytes(&[(
                "evamd.ini",
                b"[Test]\nEva=1\n",
            )]),
        )
        .unwrap();
        assert_eq!(
            loaded(&compose(), "rulesmd.ini", ""),
            entries("From=packed")
        );
    }

    #[test]
    fn an_encrypted_mods_lists_are_read_but_stay_as_they_are() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let mods = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = mods.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        let compose = || {
            let both = ["Base".to_owned(), "Sealed".to_owned()];
            compose_in(mods.path(), &both, MediaArchiveMode::STOCK_DIGITAL).unwrap()
        };
        write("Base/rulesmd.ini", b"[$Include]\n1=units.ini\n");
        write("Base/units.ini", b"[Test]\nFrom=base\n");
        let units = seal(b"[Test]\nFrom=sealed\n", 64, 7);
        write("Sealed/units.ini", &units);
        write("Sealed/tank.shp", b"");
        // A patch, as it would be if it were not encrypted.
        let patched = compose();
        assert_eq!(loaded(&patched, "rulesmd.ini", ""), entries("From=sealed"));

        let art = seal(b"[$Include]\n1=units.ini\n", 64, 9);
        write("Sealed/artmd.ini", &art);
        let both = compose();
        assert_eq!(loaded(&both, "rulesmd.ini", ""), entries("From=base"));
        assert_eq!(loaded(&both, "artmd.ini", ""), entries("From=sealed"));
        // Nothing decrypted reaches the disk.
        assert_eq!(std::fs::read(both.dir.join("artmd.ini")).unwrap(), art);
        assert_eq!(std::fs::read(both.dir.join("units.ini")).unwrap(), units);
    }

    #[test]
    fn equal_copies_around_another_one_load_in_turn() {
        let root = "[$Include]\n1=units.ini\n";
        let (_mods, stack) = stack(
            &["A", "B", "C"],
            &[
                ("A/rulesmd.ini", root),
                ("A/units.ini", "[Test]\nCost=200\n"),
                ("B/rulesmd.ini", root),
                ("B/units.ini", "[Test]\nCost=100\nB=1\n"),
                ("C/rulesmd.ini", root),
                ("C/units.ini", "[Test]\nCost=200\n"),
            ],
        );
        assert_eq!(
            loaded(&stack, "mm-rules.ini", "[Test]\nStock=1\n"),
            entries("B=1 Cost=200 Stock=1")
        );
    }

    #[test]
    fn lists_are_read_as_the_game_reads_them() {
        let names = |text: &str| super::listed_names(text.as_bytes());
        assert_eq!(names("[$Include] // ours\n1=A.ini"), ["a.ini"]);
        assert_eq!(names("[#include]\n1=A.ini\n2=b.ini"), ["a.ini", "b.ini"]);
        let both = "[#include]\n1=a.ini\n[$Include]\n1=b.ini ; ours\n2=c/d.ini\n";
        assert_eq!(names(both), ["b.ini"]);
        let normalized = super::normalize_ares_includes_to_phobos(b"[#include]\n1=A.ini");
        assert_eq!(normalized, b"[$Include]\n1=A.ini\n");
    }

    #[test]
    fn a_missing_file_is_the_nearest_earlier_mods() {
        let (_mods, stack) = stack(
            &["Library", "User", "Late"],
            &[
                ("Library/rulesmd.ini", "[$Include]\n1=common.ini\n"),
                ("Library/common.ini", "[Test]\nCommon=library\n"),
                ("User/artmd.ini", "[$Include]\n1=common.ini\n"),
                ("Late/aimd.ini", "[$Include]\n1=common.ini\n"),
                ("Late/common.ini", "[Test]\nCommon=late\n"),
            ],
        );
        for (root, common) in [
            ("rulesmd.ini", "library"),
            ("artmd.ini", "library"),
            ("aimd.ini", "late"),
        ] {
            let expected = entries(&format!("Common={common}"));
            assert_eq!(loaded(&stack, root, ""), expected, "{root}");
        }
    }

    #[test]
    fn full_copies_beside_other_roots_load_below_every_mods_changes() {
        let files = [
            ("A/mod.ini", "[Mod]\nName=A\n[Files]\nRules=a.ini\n"),
            ("A/a.ini", "[$Include]\n1=rulesmd.ini\n2=a-new.ini\n"),
            ("A/a-new.ini", "[Test]\nA=1\nCost=150\n"),
            ("A/rulesmd.ini", "[Test]\nStock=a\nOnlyA=1\nCost=100\n"),
            ("B/mod.ini", "[Mod]\nName=B\n[Files]\nRules=b.ini\n"),
            ("B/b.ini", "[$Include]\n1=rulesmd.ini\n2=b-new.ini\n"),
            ("B/b-new.ini", "[Test]\nB=1\n"),
            ("B/rulesmd.ini", "[Test]\nStock=b\nOnlyB=1\nCost=100\n"),
            // Its list means the original game's file.
            ("C/mod.ini", "[Mod]\nName=C\n[Files]\nRules=c.ini\n"),
            ("C/c.ini", "[$Include]\n1=rulesmd.ini\n[Test]\nC=1\n"),
        ];
        let (_mods, abc) = stack(&["A", "B", "C"], &files);
        assert_eq!(
            loaded(&abc, "mm-rules.ini", "[Test]\nStock=game\nGame=1\n"),
            entries("A=1 B=1 C=1 Cost=150 Game=1 OnlyA=1 OnlyB=1 Stock=b")
        );
    }

    #[test]
    fn a_clients_files_keep_their_names_for_its_archives() {
        let files = [
            ("Client/Resources/ClientDefinitions.ini", "[Settings]\n"),
            ("Client/INI/MPMaps.ini", "[MultiMaps]\n"),
            ("Client/units.ini", "[Test]\nFrom=client\n"),
            ("Client/unit.shp", ""),
            ("Addon/rulesmd.ini", "[$Include]\n1=units.ini\n"),
            ("Addon/units.ini", "[Test]\nFrom=addon\n"),
            ("Patch/units.ini", "[Test]\nFrom=patch\n"),
            ("Patch/unit.shp", ""),
        ];
        let units = |stack: &ActiveMod| {
            std::fs::read_to_string(Path::new(&*stack.dir).join("units.ini")).unwrap()
        };
        for order in [["Client", "Addon"], ["Addon", "Client"]] {
            let (_mods, stack) = stack(&order, &files);
            assert_eq!(units(&stack), "[Test]\nFrom=client\n", "{order:?}");
            assert_eq!(loaded(&stack, "rulesmd.ini", ""), entries("From=addon"));
        }
        let (_mods, patched) = stack(&["Client", "Patch"], &files);
        assert_eq!(units(&patched), "[Test]\nFrom=patch\n");
    }

    #[test]
    fn files_no_list_names_stay_an_ordinary_overlay() {
        let (_mods, stack) = stack(
            &["A", "B"],
            &[
                ("A/rulesmd.ini", "[$Include]\n1=a-units.ini\n"),
                ("A/a-units.ini", "[Test]\nA=1\n"),
                ("A/notes.ini", "[Test]\nFrom=a\n"),
                ("B/notes.ini", "[Test]\nFrom=b\n"),
                ("B/note.shp", ""),
            ],
        );
        assert_eq!(loaded(&stack, "notes.ini", ""), entries("From=b"));
        assert!(has(&stack, "a-units.ini"));
        assert!(!has(&stack, "mm-00-inc-notes.ini"));
        assert!(!has(&stack, "mm-00-inc-a-units.ini"));
    }
}
