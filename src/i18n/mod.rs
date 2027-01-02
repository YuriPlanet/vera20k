//! VERA's interface text in the player's language.
//!
//! Every text VERA draws itself comes from a language file,
//! `vera20k.<tag>.ini`, where `<tag>` is a BCP 47 language tag such as `en`,
//! `zh-CN` or `pt-BR`. VERA ships the files beside this module (build.rs lists
//! them, so shipping a language is adding its file). They are compiled in,
//! except in the installers' builds: those compile in only English, and each
//! installer puts the rest in a folder of its own ([`installed_language_dir`]),
//! so a language can be removed after the build by deleting its files. A file
//! of that name in the settings folder adds a language, or replaces a shipped
//! one while it is being written. `vera20k --check-language <file>` lists what
//! a file leaves untranslated ([`check`]).
//!
//! The format, UTF-8:
//!
//! ```ini
//! [Language]
//! ; How the Language list shows it.
//! Name=Deutsch
//!
//! [Strings]
//! VERA:ChooseMap=Karte wählen
//! VERA:LobbyInGameRooms[one]={count} in einem Raum
//! VERA:LobbyInGameRooms[other]={count} in Räumen
//! ; One of the game's own labels.
//! GUI:Ok=OK
//! ```
//!
//! A line starting with `;` is a comment; a `;` after a text is part of it.
//! `\n` in a text is a line break, and `{name}` marks a value VERA fills in,
//! in whatever order the sentence needs.
//! A text with a count gives one line per CLDR plural form the language uses
//! (`zero`, `one`, `two`, `few`, `many`, `other`); `{count}` is the count.
//!
//! A language whose texts mostly start with a right-to-left letter (Arabic,
//! Hebrew) reads right to left ([`interface_language`]): there a text holding
//! such a letter reads from the right even when it starts with a name or a
//! number. VERA keeps gamemd's layouts unmirrored, so text stays on its
//! box's side.
//!
//! English holds every VERA label and answers any label the chosen language
//! lacks. A label that is not VERA's own (`GUI:Ok`, `NAME:MTNK`) translates
//! the game's string table: the chosen language's text replaces the game
//! files' ([`apply`]), for players whose game files are in another language.
//! A player whose game files are already in the chosen language keeps their
//! own text, and a game in Traditional Chinese answers 简体中文 converted to
//! Simplified ([`installed_text`]). A game label the English file gives too
//! is VERA's own wording of that text, and replaces the game's in every
//! language.
//!
//! A language can also bring its movie subtitles and the names drawn on its
//! cameos, in files beside its text: `vera20k.<tag>.subtitles.txt`, in the
//! game's `subtitlemd.txt` format ([`subtitle_file`]), and
//! `vera20k.<tag>.cameos` ([`cameo_labels`]). Each is optional and only
//! changes what the screen shows.
//!
//! Until the player picks a language (`[VERA] Language=`), VERA follows the
//! system's preferred languages. The pseudo-language [`PSEUDO_LANGUAGE`]
//! rewrites and lengthens every text, VERA's and the game's, so a screen
//! shows any text that does not come from a language file or does not fit;
//! `VERA20K_TEXT_AUDIT` logs both (the renderer's `text_audit`).
//!
//! Options' Developer page arms a hotkey ([`set_show_string_keys`]) that shows
//! every label as its own string-table key ([`toggle_string_keys`]), so a
//! screen can name the key it draws, whether the text comes from the game's
//! table or from a language file; the texts show until the hotkey asks for
//! keys. While that box is ticked, a language file added or rewritten in the
//! settings folder — or in a checkout's `src/i18n`, which then replaces the
//! shipped files by tag — is loaded again within a second
//! ([`LanguageFileWatch::poll`]), so its texts follow without a restart.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::{self, Display, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use crate::util::time::{Duration, Instant};

use icu_locale_core::LanguageIdentifier;
use icu_plurals::{PluralCategory, PluralOperands, PluralRules};

use crate::assets::csf_file::CsfFile;

pub mod cameo_labels;
mod chinese;
mod installed_text;

use cameo_labels::CameoLabel;
use installed_text::InstalledText;

mod shipped {
    use std::borrow::Cow;

    include!(concat!(env!("OUT_DIR"), "/shipped_languages.rs"));

    /// Only the immutable bytes built into the library use this codec.
    /// External settings and translator overrides are always ordinary files.
    pub(super) fn bytes(data: &[u8]) -> Cow<'_, [u8]> {
        #[cfg(feature = "packed-languages")]
        return Cow::Owned(zstd::decode_all(data).expect("verified language resource"));
        #[cfg(not(feature = "packed-languages"))]
        Cow::Borrowed(data)
    }

    /// Release the temporary UTF-8 buffer as soon as its catalog is parsed.
    pub(super) fn text(data: &[u8]) -> Cow<'_, str> {
        match bytes(data) {
            Cow::Borrowed(raw) => Cow::Borrowed(std::str::from_utf8(raw).expect("verified UTF-8")),
            Cow::Owned(raw) => Cow::Owned(String::from_utf8(raw).expect("verified UTF-8")),
        }
    }
}

pub const DEFAULT_LANGUAGE: &str = "en";

/// The pseudo-language: every text with its letters swapped for accented
/// look-alikes, lengthened and bracketed. A screen in it shows untranslated
/// text as plain English and clipped text as a missing `]`.
pub const PSEUDO_LANGUAGE: &str = "qps-ploc";

/// The plural forms a language file can give, in CLDR order.
const FORMS: [(PluralCategory, &str); 6] = [
    (PluralCategory::Zero, "zero"),
    (PluralCategory::One, "one"),
    (PluralCategory::Two, "two"),
    (PluralCategory::Few, "few"),
    (PluralCategory::Many, "many"),
    (PluralCategory::Other, "other"),
];

fn form_name(category: PluralCategory) -> &'static str {
    FORMS
        .iter()
        .find(|(form, _)| *form == category)
        .map_or("other", |(_, name)| name)
}

/// Right-to-left letters: Hebrew, Arabic, Syriac, Thaana, N'Ko, Samaritan,
/// Mandaic and their presentation forms.
pub fn is_right_to_left_letter(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// The characters GAME.FNT draws on its full-cell grid and Noto Sans CJK on
/// its ideographic em: CJK ideographs, kana, Hangul, Bopomofo, CJK symbols and
/// punctuation, and the fullwidth and halfwidth forms.
pub fn is_cjk_sized(cp: u32) -> bool {
    matches!(
        cp,
        0x1100..=0x11FF
            | 0x2E80..=0x2FDF
            | 0x2FF0..=0x31FF
            | 0x3200..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7FF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFFEF
            | 0x20000..=0x3FFFF
    )
}

/// Whether more of `texts` start with a right-to-left letter than with a
/// left-to-right one, the `{values}` VERA fills in aside.
fn reads_right_to_left<'a>(texts: impl IntoIterator<Item = &'a str>) -> bool {
    let first_letter = |text: &str| {
        let mut in_value = false;
        text.chars().find(|&c| {
            match c {
                '{' => in_value = true,
                '}' => in_value = false,
                _ => {}
            }
            !in_value && c.is_alphabetic()
        })
    };
    let balance: i64 = texts
        .into_iter()
        .filter_map(first_letter)
        .map(|c| if is_right_to_left_letter(c) { 1 } else { -1 })
        .sum();
    balance > 0
}

/// One language: its file's texts.
struct Language {
    tag: String,
    name: String,
    /// Upper-case label, or `LABEL[form]` for a plural form, to text.
    strings: HashMap<String, String>,
    /// Its texts read right to left ([`reads_right_to_left`]).
    right_to_left: bool,
    /// Its movie subtitles, a `subtitlemd.txt` of its own.
    subtitles: Option<Arc<[u8]>>,
    /// The names it draws on cameos, by lower-case file name.
    cameo_labels: HashMap<String, Arc<CameoLabel>>,
}

impl Language {
    fn from_file(tag: &str, text: &str) -> Self {
        let contents = parse(text);
        let strings: HashMap<String, String> = contents
            .entries
            .into_iter()
            .map(|entry| (entry.key(), entry.text))
            .collect();
        Self {
            tag: tag.to_owned(),
            name: contents.name.unwrap_or_else(|| tag.to_owned()),
            right_to_left: reads_right_to_left(strings.values().map(String::as_str)),
            strings,
            subtitles: None,
            cameo_labels: HashMap::new(),
        }
    }

    /// With the files beside its text: from the first of `dirs` that has
    /// each, else those compiled into VERA.
    fn with_companions(mut self, dirs: &[&Path]) -> Self {
        self.subtitles = companion(&self.tag, "subtitles.txt", dirs, shipped::SUBTITLES);
        if let Some(file) = companion(&self.tag, "cameos", dirs, shipped::CAMEO_LABELS) {
            match cameo_labels::parse(&file) {
                Some(labels) => self.cameo_labels = labels,
                None => log::warn!("vera20k.{}.cameos is damaged; skipped", self.tag),
            }
        }
        self
    }

    /// The pseudo-language, made from English.
    fn pseudo(english: &Language) -> Self {
        Self {
            tag: PSEUDO_LANGUAGE.to_owned(),
            name: pseudo("Pseudo"),
            strings: english
                .strings
                .iter()
                .map(|(key, text)| (key.clone(), pseudo(text)))
                .collect(),
            right_to_left: false,
            subtitles: None,
            cameo_labels: HashMap::new(),
        }
    }

    fn is_pseudo(&self) -> bool {
        self.tag == PSEUDO_LANGUAGE
    }

    /// The text for `key` with `count`: the count's form, then `other`, then
    /// the plain label.
    fn plural(&self, key: &str, count: PluralOperands) -> Option<&str> {
        // The pseudo-language counts as English does. The rules are made per
        // count: ICU4X's are not shareable between threads.
        let tag = if self.is_pseudo() {
            DEFAULT_LANGUAGE
        } else {
            &self.tag
        };
        let category = plural_rules(tag).category_for(count);
        [category, PluralCategory::Other]
            .into_iter()
            .find_map(|form| self.strings.get(&format!("{key}[{}]", form_name(form))))
            .or_else(|| self.strings.get(key))
            .map(String::as_str)
    }
}

/// `vera20k.<tag>.<suffix>` from the first of `dirs` that has it, else the
/// copy compiled into VERA.
fn companion(
    tag: &str,
    suffix: &str,
    dirs: &[&Path],
    shipped: &[(&str, &[u8])],
) -> Option<Arc<[u8]>> {
    let file = format!("vera20k.{tag}.{suffix}");
    dirs.iter()
        .find_map(|dir| std::fs::read(dir.join(&file)).ok())
        .map(Arc::from)
        .or_else(|| {
            shipped
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(tag))
                .map(|(_, file)| Arc::from(shipped::bytes(file).as_ref()))
        })
}

fn plural_rules(tag: &str) -> PluralRules {
    let id = LanguageIdentifier::try_from_str(tag).unwrap_or(LanguageIdentifier::UNKNOWN);
    PluralRules::try_new_cardinal((&id).into())
        .or_else(|_| PluralRules::try_new_cardinal((&LanguageIdentifier::UNKNOWN).into()))
        .expect("compiled plural rules hold the root locale")
}

/// The languages and the one in use, plus any mod `strings.ini` overrides.
/// English is always first.
struct Catalog {
    languages: Vec<Arc<Language>>,
    selected: Arc<Language>,
    mod_strings: ModStrings,
}

impl Catalog {
    fn new(languages: Vec<Arc<Language>>) -> Self {
        let selected = languages[0].clone();
        Self {
            languages,
            selected,
            mod_strings: ModStrings::default(),
        }
    }

    fn english(&self) -> &Language {
        &self.languages[0]
    }

    fn find(&self, tag: &str) -> Option<&Arc<Language>> {
        let tag = tag.trim();
        self.languages
            .iter()
            .find(|language| language.tag.eq_ignore_ascii_case(tag))
    }

    fn text(&self, key: &str) -> Option<&str> {
        let key = key.to_ascii_uppercase();
        [&*self.selected, self.english()]
            .into_iter()
            .find_map(|language| language.strings.get(&key))
            .map(String::as_str)
    }

    fn plural(&self, key: &str, count: PluralOperands) -> Option<&str> {
        let key = key.to_ascii_uppercase();
        self.selected
            .plural(&key, count)
            .or_else(|| self.english().plural(&key, count))
    }
}

/// The languages in use. Process-global because its readers are the free
/// functions [`tr`], [`label`], [`find`] and their kin, called from some 340
/// places in the shell, loading, match and render code, none of which has an
/// owner of the text in reach; a `static` must be `Sync`, so it sits behind a
/// lock. In the game only the main thread reads or replaces it; parallel tests
/// share it. The simulation never reads it.
static CATALOG: LazyLock<RwLock<Catalog>> =
    LazyLock::new(|| RwLock::new(Catalog::new(languages(None))));

/// Bumped at each change of the catalog ([`init`], [`select`], a reload of
/// the language files), so the fonts read the language in use again
/// ([`interface_language`]). Beside [`CATALOG`] for its reason, and an
/// atomic so a text engine can compare it without taking the lock.
static CATALOG_REVISION: AtomicU64 = AtomicU64::new(0);

/// Put `next` in use ([`CATALOG_REVISION`]).
fn install_catalog(next: Catalog) {
    let mut catalog = CATALOG.write().unwrap_or_else(PoisonError::into_inner);
    *catalog = next;
    CATALOG_REVISION.fetch_add(1, Ordering::Relaxed);
}

/// Whether every label displays its own string-table key instead of its text
/// (Options' Developer page), VERA's own `VERA:` labels included.
///
/// This and [`STRING_KEYS_VALUES`] copy the Options profile's String Keys
/// box (`set_show_string_keys` at startup and on each tick) into globals
/// because [`tr`], [`label`] and [`apply`] answer from them, and those free
/// functions are called with no Options in reach, beside [`CATALOG`].
static SHOW_STRING_KEYS: AtomicBool = AtomicBool::new(false);
/// Set by the every-screen hotkey: while the box is ticked, show the texts
/// again without unticking it, so the two views compare in place.
static STRING_KEYS_VALUES: AtomicBool = AtomicBool::new(false);

/// Whether labels currently show their keys: the Developer box is ticked and
/// the hotkey has not flipped this view back to the texts.
pub fn show_string_keys() -> bool {
    string_keys_enabled() && !STRING_KEYS_VALUES.load(Ordering::Relaxed)
}

/// Whether the Developer page's String Keys box is ticked. The hotkey only
/// works while it is.
pub fn string_keys_enabled() -> bool {
    SHOW_STRING_KEYS.load(Ordering::Relaxed)
}

/// Turn the Developer page's String Keys box on or off. Turning it on only
/// arms the hotkey: the texts stay until [`toggle_string_keys`] asks for the
/// keys, so a cold start never opens in keys. The caller re-applies the loaded
/// string table ([`apply`]) and lets the next frame read it.
pub fn set_show_string_keys(enabled: bool) {
    SHOW_STRING_KEYS.store(enabled, Ordering::Relaxed);
    STRING_KEYS_VALUES.store(true, Ordering::Relaxed);
}

/// The every-screen hotkey: flip between keys and texts while the box is
/// ticked, and do nothing while it is not. True when labels now show keys.
pub fn toggle_string_keys() -> bool {
    if !string_keys_enabled() {
        return false;
    }
    // After the flip: values show iff they did not before.
    STRING_KEYS_VALUES.fetch_xor(true, Ordering::Relaxed)
}

/// How often [`LanguageFileWatch::poll`] looks at the settings folder.
const LANGUAGE_FILE_POLL: Duration = Duration::from_secs(1);

/// The settings folder's language files as the last poll saw them: name,
/// size and modified time, sorted by name. The app's frontend owns one and
/// lends it to each poll.
#[derive(Default)]
pub struct LanguageFileWatch {
    stamped: Vec<(String, u64, u128)>,
    last_poll: Option<Instant>,
}

impl LanguageFileWatch {
    /// While the Developer page's String Keys box is ticked, notice a
    /// language file added, removed or rewritten in `settings_dir` — or in
    /// the checkout's `src/i18n` when the game runs from one — and load the
    /// languages again, keeping the selected tag where it still exists.
    /// Checked at most once a second. The first poll of a watch reloads too,
    /// so a checkout's files answer as soon as the box is ticked. True when
    /// the catalog was rebuilt, so the caller re-applies it to the loaded
    /// string table.
    pub fn poll(&mut self, settings_dir: Option<&Path>) -> bool {
        let now = Instant::now();
        if self
            .last_poll
            .is_some_and(|last| now.saturating_duration_since(last) < LANGUAGE_FILE_POLL)
        {
            return false;
        }
        let first = self.last_poll.is_none();
        self.last_poll = Some(now);
        let source_dir = source_language_dir();
        let stamped = language_file_stamp(settings_dir, source_dir.as_deref());
        if !first && stamped == self.stamped {
            return false;
        }
        self.stamped = stamped;
        reload_languages(settings_dir, source_dir.as_deref());
        true
    }
}

/// The checkout's language files, `src/i18n` beside the working directory,
/// when the game runs from one. Their tags replace the shipped files while
/// the Developer page's String Keys box is ticked, so a translation edit
/// answers without a rebuild.
fn source_language_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::current_dir().ok()?.join("src").join("i18n");
    dir.is_dir().then_some(dir)
}

/// Each directory's `vera20k.<tag>.ini` files, as path, size and modified
/// time. A file added, removed or rewritten changes the stamp.
fn language_file_stamp(
    settings_dir: Option<&Path>,
    source_dir: Option<&Path>,
) -> Vec<(String, u64, u128)> {
    let mut files: Vec<(String, u64, u128)> = settings_dir
        .into_iter()
        .chain(source_dir)
        .flat_map(|dir| {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let entry = entry.ok()?;
                    file_tag(&entry.file_name().into_string().ok()?)?;
                    let metadata = entry.metadata().ok()?;
                    let modified = metadata
                        .modified()
                        .ok()?
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?;
                    Some((
                        entry.path().to_string_lossy().into_owned(),
                        metadata.len(),
                        modified.as_nanos(),
                    ))
                })
        })
        .collect();
    files.sort();
    files
}

/// Load the shipped, settings-folder and checkout languages again, keeping
/// the selected tag when its file still exists. A checkout file replaces the
/// language of the same tag, as a settings-folder file does.
fn reload_languages(settings_dir: Option<&Path>, source_dir: Option<&Path>) {
    let selected = catalog().selected.tag.clone();
    let mut next = Catalog::new(languages_with_source(settings_dir, source_dir));
    let kept = next.find(&selected).cloned();
    next.selected = match kept {
        Some(language) => language,
        None => next.languages[0].clone(),
    };
    let tag = next.selected.tag.clone();
    {
        let mut current = CATALOG.write().unwrap_or_else(PoisonError::into_inner);
        next.mod_strings = std::mem::take(&mut current.mod_strings);
        *current = next;
        CATALOG_REVISION.fetch_add(1, Ordering::Relaxed);
    }
    log::info!("Interface language reloaded: {tag}");
}

/// The shipped and settings-folder languages, then the checkout's files by
/// tag: a file there replaces the loaded language it names.
fn languages_with_source(
    settings_dir: Option<&Path>,
    source_dir: Option<&Path>,
) -> Vec<Arc<Language>> {
    let mut languages = languages(settings_dir);
    let Some(source_dir) = source_dir else {
        return languages;
    };
    for (tag, path) in settings_files(source_dir) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let language = Arc::new(Language::from_file(&tag, &text).with_companions(&[source_dir]));
        if place_language(&mut languages, language) {
            log::info!("vera20k.{tag}.ini in the checkout replaces the loaded one");
        }
    }
    languages
}

fn catalog() -> std::sync::RwLockReadGuard<'static, Catalog> {
    CATALOG.read().unwrap_or_else(PoisonError::into_inner)
}

/// The languages compiled in, those an installer put with the game, those in
/// `settings_dir`, and the pseudo-language.
fn languages(settings_dir: Option<&Path>) -> Vec<Arc<Language>> {
    languages_from(installed_language_dir().as_deref(), settings_dir)
}

/// The folder of languages and fonts an installer put with the running game.
pub fn installed_language_dir() -> Option<PathBuf> {
    crate::util::platform_dir::packaged_resource_dir(
        std::env::current_exe().ok()?.parent()?,
        "languages",
    )
}

/// [`languages`], from `installed_dir` and `settings_dir`. A file in a later
/// place replaces the language of its tag, and keeps that language's other
/// files unless its own folder has them.
fn languages_from(installed_dir: Option<&Path>, settings_dir: Option<&Path>) -> Vec<Arc<Language>> {
    let companion_dirs: Vec<&Path> = settings_dir.into_iter().chain(installed_dir).collect();
    let load = |tag: &str, text: &str| {
        Arc::new(Language::from_file(tag, text).with_companions(&companion_dirs))
    };
    let mut languages: Vec<Arc<Language>> = shipped::FILES
        .iter()
        .map(|(tag, text)| load(tag, &shipped::text(text)))
        .collect();
    if let Some(dir) = installed_dir {
        for (tag, path) in settings_files(dir) {
            if let Some(text) = read_language_file(&path) {
                place_language(&mut languages, load(&tag, &text));
            }
        }
    }
    if let Some(dir) = settings_dir {
        for (tag, path) in settings_files(dir) {
            let Some(text) = read_language_file(&path) else {
                continue;
            };
            // The log tells a translator what the file still lacks.
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            let report = check(name.as_deref().unwrap_or_default(), &text);
            if !report.complete() {
                log::info!("{report}");
            }
            let language = load(&tag, &text);
            if place_language(&mut languages, language.clone()) {
                log::info!("vera20k.{tag}.ini in the settings folder replaces the shipped one");
            } else {
                log::info!(
                    "Language {tag} ({}) from the settings folder",
                    language.name
                );
            }
        }
    }
    let pseudo = Language::pseudo(&languages[0]);
    languages.push(Arc::new(pseudo));
    languages
}

/// A language file's text, or `None` and a warning in the log.
fn read_language_file(path: &Path) -> Option<String> {
    match std::fs::read(path).map(String::from_utf8) {
        Ok(Ok(text)) => Some(text),
        Ok(Err(_)) => {
            log::warn!("{} is not UTF-8 text; skipped", path.display());
            None
        }
        Err(error) => {
            log::warn!("Could not read {}: {error}", path.display());
            None
        }
    }
}

/// Add `language`, in the place of the one of its tag when there is one, and
/// say whether there was.
fn place_language(languages: &mut Vec<Arc<Language>>, language: Arc<Language>) -> bool {
    match languages
        .iter()
        .position(|known| known.tag.eq_ignore_ascii_case(&language.tag))
    {
        Some(index) => {
            languages[index] = language;
            true
        }
        None => {
            languages.push(language);
            false
        }
    }
}

/// `vera20k.<tag>.ini` files in `dir`, by tag.
fn settings_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let tag = file_tag(&name)?;
            if tag.eq_ignore_ascii_case(PSEUDO_LANGUAGE) {
                return None;
            }
            LanguageIdentifier::try_from_str(tag).ok()?;
            Some((tag.to_owned(), entry.path()))
        })
        .collect();
    files.sort();
    files
}

/// The tag in a language file's name, `vera20k.<tag>.ini`.
fn file_tag(name: &str) -> Option<&str> {
    let (prefix, rest) = name.split_at_checked("vera20k.".len())?;
    let (tag, suffix) = rest.split_at_checked(rest.len().checked_sub(".ini".len())?)?;
    (prefix.eq_ignore_ascii_case("vera20k.")
        && suffix.eq_ignore_ascii_case(".ini")
        && !tag.is_empty())
    .then_some(tag)
}

/// Load the shipped languages and those in `settings_dir`, and use `chosen`
/// (`[VERA] Language=`), or the best match for the system's preferred
/// languages when the player has not chosen one or it is gone. Returns the
/// tag in use.
pub fn init(settings_dir: Option<&Path>, chosen: Option<&str>) -> String {
    let mut catalog = Catalog::new(languages(settings_dir));
    let chosen_language = chosen.and_then(|tag| {
        let found = catalog.find(tag).cloned();
        if found.is_none() {
            log::warn!("[VERA] Language={tag} has no language file; following the system");
        }
        found
    });
    catalog.selected = chosen_language.unwrap_or_else(|| {
        let tags: Vec<&str> = catalog
            .languages
            .iter()
            .filter(|language| !language.is_pseudo())
            .map(|language| language.tag.as_str())
            .collect();
        let preferred: Vec<String> = sys_locale::get_locales().collect();
        let index = best_match(&tags, preferred.iter().map(String::as_str)).unwrap_or(0);
        catalog.languages[index].clone()
    });
    let tag = catalog.selected.tag.clone();
    log::info!("Interface language: {tag} ({})", catalog.selected.name);
    install_catalog(catalog);
    tag
}

/// Use `tag`'s language from now on. False when there is no such language.
/// The caller re-applies it to the loaded string table ([`apply`]).
pub fn select(tag: &str) -> bool {
    let language = {
        let mut catalog = CATALOG.write().unwrap_or_else(PoisonError::into_inner);
        let Some(language) = catalog.find(tag).cloned() else {
            return false;
        };
        catalog.selected = language.clone();
        CATALOG_REVISION.fetch_add(1, Ordering::Relaxed);
        language
    };
    // Logged after the lock is released: a panic while logging reports
    // itself in the language in use, which reads the catalog.
    log::info!("Interface language: {} ({})", language.tag, language.name);
    true
}

/// The language in use's tag, such as `en` or `zh-CN`.
pub fn selected_language() -> String {
    catalog().selected.tag.clone()
}

/// The language in use's own movie subtitles, when it has them, in the
/// game's `subtitlemd.txt` format.
pub fn subtitle_file() -> Option<Arc<[u8]>> {
    catalog().selected.subtitles.clone()
}

/// VERA's proofread English movie subtitles for this launch's edition, in the
/// game's `subtitlemd.txt` format. English retail ships a mark-only file, so
/// these give English installs their cinematic dialogue. Unlike
/// [`subtitle_file`] they are not tied to the interface language: they are the
/// last fallback in `movie_subtitles`, after the installation and the mod.
/// RA2 Mode reads the 75-movie `subtitle.txt` table and other launches the
/// 55-movie `subtitlemd.txt`; many movies share a name but not their lines,
/// so each edition reads its own table and they are never merged.
pub fn builtin_english_subtitles() -> &'static [u8] {
    if crate::util::ra2_launch::enabled() {
        shipped::BUILTIN_SUBTITLES_RA2
    } else {
        shipped::BUILTIN_SUBTITLES_MD
    }
}

/// The name the language in use draws on cameo file `file` (`GTNKICON.SHP`),
/// when it has one.
pub fn cameo_label(file: &str) -> Option<Arc<CameoLabel>> {
    catalog()
        .selected
        .cameo_labels
        .get(&file.to_ascii_lowercase())
        .cloned()
}

/// The catalog's revision: it changes whenever [`interface_language`] may.
pub fn catalog_revision() -> u64 {
    CATALOG_REVISION.load(Ordering::Relaxed)
}

/// The language in use as the fonts draw it, with the [`catalog_revision`]
/// it belongs to: its tag, for region-specific CJK letter forms, and whether
/// it reads right to left: most of its file's texts start with a
/// right-to-left letter. A text holding one then reads from the right
/// whatever it starts with, as a sentence that opens with a name does; text
/// without one, such as the game's English, keeps its own order.
pub fn interface_language() -> (u64, String, bool) {
    let catalog = catalog();
    (
        CATALOG_REVISION.load(Ordering::Relaxed),
        catalog.selected.tag.clone(),
        catalog.selected.right_to_left,
    )
}

/// A language the player can choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageChoice {
    pub tag: String,
    /// The language's name in itself, such as `简体中文`.
    pub name: String,
}

/// Each shipped language's text for every label `wanted` picks, then the
/// pseudo-language's, as (tag, label, text): for tests that check a text
/// fits where it is drawn in every language.
#[cfg(any(test, feature = "test-support"))]
pub fn shipped_texts(wanted: impl Fn(&str) -> bool) -> Vec<(String, String, String)> {
    let languages: Vec<Language> = shipped::FILES
        .iter()
        .map(|(tag, text)| Language::from_file(tag, &shipped::text(text)))
        .collect();
    let pseudo = Language::pseudo(&languages[0]);
    languages
        .iter()
        .chain([&pseudo])
        .flat_map(|language| {
            language
                .strings
                .iter()
                .filter(|(label, _)| wanted(label))
                .map(|(label, text)| (language.tag.clone(), label.clone(), text.clone()))
        })
        .collect()
}

/// The languages the player can choose, English first and the rest by tag;
/// the pseudo-language only while it is in use, so its name shows.
pub fn choices() -> Vec<LanguageChoice> {
    let catalog = catalog();
    let mut choices: Vec<LanguageChoice> = catalog
        .languages
        .iter()
        .filter(|language| !language.is_pseudo() || catalog.selected.is_pseudo())
        .map(|language| LanguageChoice {
            tag: language.tag.clone(),
            name: language.name.clone(),
        })
        .collect();
    choices[1..].sort_by(|a, b| a.tag.to_ascii_lowercase().cmp(&b.tag.to_ascii_lowercase()));
    choices
}

/// The index in `available` of the best language for `preferred` (most
/// preferred first): the first preference any language shares a language
/// with, and among those the one that also shares its script, then region.
pub fn best_match<'a>(
    available: &[&str],
    preferred: impl Iterator<Item = &'a str>,
) -> Option<usize> {
    let available: Vec<Option<Subtags>> = available.iter().map(|tag| Subtags::of(tag)).collect();
    preferred.filter_map(Subtags::of).find_map(|wanted| {
        available
            .iter()
            .enumerate()
            .filter_map(|(index, have)| Some((index, have.as_ref()?.closeness(&wanted)?)))
            .max_by_key(|&(index, closeness)| (closeness, std::cmp::Reverse(index)))
            .map(|(index, _)| index)
    })
}

/// A tag's language, script and region, with the script Chinese implies.
struct Subtags {
    language: String,
    script: Option<String>,
    region: Option<String>,
}

impl Subtags {
    fn of(tag: &str) -> Option<Self> {
        // POSIX names such as zh_CN.UTF-8 reach here from some systems.
        let tag = tag.split(['.', '@']).next()?.replace('_', "-");
        let id = LanguageIdentifier::try_from_str(&tag).ok()?;
        let language = id.language.as_str().to_owned();
        let region = id.region.map(|region| region.as_str().to_owned());
        let script = id
            .script
            .map(|script| script.as_str().to_owned())
            .or_else(|| {
                (language == "zh").then(|| {
                    match region.as_deref() {
                        Some("TW" | "HK" | "MO") => "Hant",
                        _ => "Hans",
                    }
                    .to_owned()
                })
            });
        (language != "und").then_some(Self {
            language,
            script,
            region,
        })
    }

    /// How close `self`, an available language, is to `wanted`: `None`
    /// across languages; otherwise more for the same script, then region.
    fn closeness(&self, wanted: &Subtags) -> Option<u8> {
        (self.language == wanted.language).then(|| {
            let script =
                self.script.is_none() || wanted.script.is_none() || self.script == wanted.script;
            u8::from(script) * 2 + u8::from(self.region.is_some() && self.region == wanted.region)
        })
    }
}

/// The labels a mod's `strings.ini` and
/// `strings.<tag>.ini` give (docs/en/modding.md, "Changing the game's
/// text"). They are read with the string table ([`load_mod_strings`]) and
/// answer ahead of the language files and the game's table, for one label at
/// a time.
#[derive(Default)]
struct ModStrings {
    /// `strings.ini`: upper-case label to text, in every language.
    all: HashMap<String, String>,
    /// `strings.<tag>.ini`, by tag: only while that language is in use.
    by_tag: Vec<(String, HashMap<String, String>)>,
}

impl ModStrings {
    /// Read `strings.ini` and `strings.<tag>.ini` for each of `tags` through
    /// `read`, which looks a file up by name as the game's files are.
    fn read<'a>(
        tags: impl IntoIterator<Item = &'a str>,
        read: impl Fn(&str) -> Option<Vec<u8>>,
    ) -> Self {
        let labels = |name: &str| -> Option<HashMap<String, String>> {
            let bytes = read(name)?;
            let text = String::from_utf8(bytes).unwrap_or_else(|error| {
                log::warn!("{name} is not UTF-8 text; its other letters are replaced");
                String::from_utf8_lossy(error.as_bytes()).into_owned()
            });
            let contents = parse(&text);
            for problem in &contents.problems {
                log::warn!("{name}: {problem}");
            }
            let labels: HashMap<String, String> = contents
                .entries
                .into_iter()
                .filter_map(|entry| {
                    if entry.form.is_some() {
                        log::warn!(
                            "{name}: line {}: plural forms are not read here; give one text",
                            entry.line
                        );
                        return None;
                    }
                    // A mod cannot relabel the controls that give it network
                    // access or replace the room's local invitation notices.
                    let key = entry.key();
                    if matches!(
                        key.as_str(),
                        "VERA:COPYADDRESS"
                            | "VERA:COPYADDRESSTOOLTIP"
                            | "VERA:CONNECTUSINGTRANSPORT"
                            | "VERA:CONNECTUSINGTRANSPORTTOOLTIP"
                            | "VERA:LANMODOFFER"
                            | "VERA:LANMODPREPARING"
                            | "VERA:LANMODREADY"
                            | "VERA:LANMODFAILED"
                            | "VERA:LANMODINUSE"
                    ) {
                        return None;
                    }
                    Some((key, entry.text))
                })
                .collect();
            log::info!("{name}: {} labels", labels.len());
            Some(labels)
        };
        Self {
            all: labels(MOD_STRINGS_FILE).unwrap_or_default(),
            by_tag: tags
                .into_iter()
                .filter_map(|tag| {
                    let labels = labels(&format!("strings.{tag}.ini"))?;
                    Some((tag.to_owned(), labels))
                })
                .collect(),
        }
    }

    /// The labels for language `tag`: `strings.ini`'s, then its own file's,
    /// which win where both give a label.
    fn for_language<'a>(&'a self, tag: &str) -> impl Iterator<Item = (&'a String, &'a String)> {
        let own = self
            .by_tag
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(tag))
            .map(|(_, labels)| labels);
        self.all.iter().chain(own.into_iter().flatten())
    }

    /// The text for upper-case `key` in language `tag`, when a file gives one.
    fn text(&self, tag: &str, key: &str) -> Option<&str> {
        self.by_tag
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(tag))
            .and_then(|(_, labels)| labels.get(key))
            .or_else(|| self.all.get(key))
            .map(String::as_str)
    }
}

/// The file a mod's text for every language comes from.
const MOD_STRINGS_FILE: &str = "strings.ini";

/// Whether `name`, a file in a mod's folder itself, is one of its
/// text files: `strings.ini` or `strings.<tag>.ini`. They change only what
/// one player sees, so players need not share them (`app::mod_files`).
pub fn is_mod_strings_file(name: &str) -> bool {
    crate::util::mod_package::is_mod_strings_file(name)
}

/// Read the mods' text, `strings.ini` and `strings.<tag>.ini` for each
/// language the player can choose, through `read`: the game's file lookup,
/// so the game folder's and the selected mod's files answer as any game file
/// does, a mod's file replacing the game folder's. Stored on [`CATALOG`] so
/// [`apply`] re-applies them after a language change without the game's files
/// in reach, and [`tr`] answers from them. The string table loader calls this
/// before [`apply`].
pub fn load_mod_strings(read: impl Fn(&str) -> Option<Vec<u8>>) {
    let tags: Vec<String> = catalog()
        .languages
        .iter()
        .filter(|language| !language.is_pseudo())
        .map(|language| language.tag.clone())
        .collect();
    let next = ModStrings::read(tags.iter().map(String::as_str), read);
    CATALOG
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .mod_strings = next;
}

/// Put the language in use over a loaded string table: its texts answer
/// ahead of the game's, and English answers labels neither has. Where the
/// table is in the language in use, or converts to it, the table answers for
/// its own labels instead of the language file's translations of them
/// ([`installed_text`]). Called by the one CSF loader and after a language
/// change.
pub fn apply(csf: &mut CsfFile) {
    apply_catalog(&catalog(), csf, show_string_keys());
}

fn apply_catalog(catalog: &Catalog, csf: &mut CsfFile, show_keys: bool) {
    csf.clear_localization();
    let single = |(key, _): &(&String, &String)| !key.ends_with(']');
    for (key, text) in catalog.english().strings.iter().filter(single) {
        csf.set_fallback(key, text);
    }
    if catalog.selected.is_pseudo() {
        let game: Vec<(String, String)> = csf
            .entries()
            .map(|(key, text)| (key.to_owned(), pseudo(text)))
            .collect();
        for (key, text) in game {
            csf.set_override(&key, &text);
        }
    }
    // The game's own text, where it is in the chosen language or converts to
    // it, answers for its labels ahead of the file's translations of them.
    let texts: Vec<&str> = csf.entries().map(|(_, text)| text).collect();
    let installed = installed_text::use_for(
        &catalog.selected.tag,
        installed_text::table_language(texts.iter().copied(), csf.language),
    );
    let table_labels: HashSet<String> = match installed {
        InstalledText::Unused => HashSet::new(),
        InstalledText::AsIs | InstalledText::ToSimplified => {
            csf.entries().map(|(key, _)| key.to_owned()).collect()
        }
    };
    if installed != InstalledText::Unused {
        log::info!(
            "The game's own text answers for {} ({installed:?})",
            catalog.selected.tag
        );
    }
    if installed == InstalledText::ToSimplified {
        let converted: Vec<(String, String)> = csf
            .entries()
            .filter_map(|(key, text)| match chinese::to_simplified(text) {
                Cow::Owned(simplified) => Some((key.to_owned(), simplified)),
                Cow::Borrowed(_) => None,
            })
            .collect();
        for (key, text) in converted {
            csf.set_override(&key, &text);
        }
    }
    for (key, text) in catalog.selected.strings.iter().filter(single) {
        let game_answers = !key.starts_with("VERA:")
            && !catalog.english().strings.contains_key(key)
            && table_labels.contains(key);
        if !game_answers {
            csf.set_override(key, text);
        }
    }
    // The mods' text over both, `strings.ini` then the language's
    // own `strings.<tag>.ini` ([`ModStrings`]); the pseudo-language rewrites
    // it as it does the game's.
    for (key, text) in catalog.mod_strings.for_language(&catalog.selected.tag) {
        if catalog.selected.is_pseudo() {
            csf.set_override(key, &pseudo(text));
        } else {
            csf.set_override(key, text);
        }
    }
    if show_keys {
        // Every label reads as its own key. The catalog's labels are in the
        // table as VERA's overrides and fallbacks, so they need their own key
        // overrides too; plural forms (`LABEL[one]`) are not labels a screen
        // asks for.
        let catalog_keys = catalog
            .english()
            .strings
            .keys()
            .chain(catalog.selected.strings.keys())
            .chain(
                catalog
                    .mod_strings
                    .for_language(&catalog.selected.tag)
                    .map(|(key, _)| key),
            )
            .filter(|key| !key.ends_with(']'));
        let keys: Vec<String> = csf
            .entries()
            .map(|(key, _)| key)
            .chain(catalog_keys.map(String::as_str))
            .map(str::to_ascii_uppercase)
            .collect();
        for key in keys {
            csf.set_override(&key, &key);
        }
    }
}

/// The text of a label a screen names: VERA's own (`VERA:`) from its
/// language files, which answer whether or not the game's string table has
/// loaded, and the game's from that table (`csf`), or `fallback` while none
/// has.
pub fn label(csf: Option<&CsfFile>, key: &str, fallback: &str) -> String {
    if show_string_keys() {
        return key.to_ascii_uppercase();
    }
    if key.starts_with("VERA:") {
        return tr(key);
    }
    csf.map_or_else(|| fallback.to_owned(), |csf| csf.text(key).into_owned())
}

/// VERA's text for `key` in the language in use, or the key itself while the
/// Developer page shows string keys.
pub fn tr(key: &str) -> String {
    if show_string_keys() {
        return key.to_ascii_uppercase();
    }
    lookup_text(key).unwrap_or_else(|| missing(key))
}

/// The text for `key` in the language in use: a mod's ([`ModStrings`]),
/// then the language files'.
fn lookup_text(key: &str) -> Option<String> {
    catalog_text(&catalog(), key)
}

fn catalog_text(catalog: &Catalog, key: &str) -> Option<String> {
    let selected = &catalog.selected;
    if let Some(text) = catalog
        .mod_strings
        .text(&selected.tag, &key.to_ascii_uppercase())
    {
        return Some(if selected.is_pseudo() {
            pseudo(text)
        } else {
            text.to_owned()
        });
    }
    catalog.text(key).map(str::to_owned)
}

/// [`tr`] with each `{name}` filled in.
pub fn tr_fill(key: &str, values: &[(&str, &dyn Display)]) -> String {
    fill(&tr(key), values)
}

/// The text for `key` in the plural form `count` takes in the language in
/// use, with `{count}` and each `{name}` filled in; the key itself while the
/// Developer page shows string keys.
pub fn tr_count<N>(key: &str, count: N, values: &[(&str, &dyn Display)]) -> String
where
    N: Into<PluralOperands> + Display + Copy,
{
    if show_string_keys() {
        return key.to_ascii_uppercase();
    }
    let text = catalog_plural(&catalog(), key, count.into()).unwrap_or_else(|| missing(key));
    let mut all: Vec<(&str, &dyn Display)> = vec![("count", &count)];
    all.extend_from_slice(values);
    fill(&text, &all)
}

fn catalog_plural(catalog: &Catalog, key: &str, count: PluralOperands) -> Option<String> {
    let selected = &catalog.selected;
    if let Some(text) = catalog
        .mod_strings
        .text(&selected.tag, &key.to_ascii_uppercase())
    {
        return Some(if selected.is_pseudo() {
            pseudo(text)
        } else {
            text.to_owned()
        });
    }
    catalog.plural(key, count).map(str::to_owned)
}

/// [`tr`]'s text before any value is filled in, or `None` when no language
/// file has `key`: for keys that come from outside VERA, such as the lobby's
/// lines, whose sender's own text stands in for an unknown key.
pub fn find(key: &str) -> Option<String> {
    lookup_text(key)
}

/// A translation of an author's external text is valid only while the
/// original still matches. A revised description should speak for itself.
pub fn translate_if_unchanged(key: &str, original: &str) -> Option<String> {
    translated_original(&catalog(), key, original, show_string_keys())
}

fn translated_original(
    catalog: &Catalog,
    key: &str,
    original: &str,
    show_keys: bool,
) -> Option<String> {
    if catalog.english().strings.get(&key.to_ascii_uppercase())? != original {
        return None;
    }
    if show_keys {
        return Some(key.to_ascii_uppercase());
    }
    catalog_text(catalog, key)
}

/// [`tr_count`]'s form for `count` before any value is filled in, or `None`
/// as for [`find`].
pub fn find_count(key: &str, count: PluralOperands) -> Option<String> {
    catalog_plural(&catalog(), key, count)
}

fn missing(key: &str) -> String {
    format!("MISSING:'{key}'")
}

/// Replace each `{name}` in a localized text with its value, in one pass, so
/// a value is never read for names itself: a player called `{count}` stays
/// `{count}`. A `{name}` with no value stays as it is.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    filled(text, values).0
}

/// [`fill`], or `None` when `text` names a value `values` lacks: for text
/// whose values come from outside VERA, such as the lobby's lines, whose
/// sender's own text stands in for a line this game cannot fill.
pub fn fill_all(text: &str, values: &[(&str, &dyn Display)]) -> Option<String> {
    let (out, complete) = filled(text, values);
    complete.then_some(out)
}

/// [`fill`]'s text, and whether every `{name}` in `text` had a value.
fn filled(text: &str, values: &[(&str, &dyn Display)]) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut complete = true;
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name = after.find('}').map(|close| (close, &after[..close]));
        let value = name.and_then(|(close, name)| {
            let value = values.iter().find(|(key, _)| *key == name)?.1;
            Some((close, value))
        });
        match value {
            Some((close, value)) => {
                let _ = write!(out, "{value}");
                rest = &after[close + 1..];
            }
            None => {
                complete &= name.is_none();
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, complete)
}

/// `text` in the pseudo-language: letters swapped for accented look-alikes,
/// lengthened by a run of tildes and bracketed, with `{name}` values,
/// `%`-formats and line breaks kept as they are. A blank text stays blank,
/// and a single letter, such as a team's, is not lengthened.
pub fn pseudo(text: &str) -> String {
    if text.trim().is_empty() {
        return text.to_owned();
    }
    const LOWER: [char; 26] = [
        'å', 'ƀ', 'ç', 'ð', 'é', 'ƒ', 'ĝ', 'ĥ', 'î', 'ĵ', 'ķ', 'ļ', 'ɱ', 'ñ', 'ö', 'þ', 'ǫ', 'ŕ',
        'š', 'ţ', 'û', 'ṽ', 'ŵ', 'ẋ', 'ý', 'ž',
    ];
    const UPPER: [char; 26] = [
        'Å', 'Ɓ', 'Ç', 'Ð', 'É', 'Ƒ', 'Ĝ', 'Ĥ', 'Î', 'Ĵ', 'Ķ', 'Ļ', 'Ṁ', 'Ñ', 'Ö', 'Þ', 'Ǫ', 'Ŕ',
        'Š', 'Ţ', 'Û', 'Ṽ', 'Ŵ', 'Ẋ', 'Ý', 'Ž',
    ];
    let mut out = String::with_capacity(text.len() * 2 + 2);
    out.push('[');
    let mut letters = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                out.push(c);
                for c in chars.by_ref() {
                    out.push(c);
                    if c == '}' {
                        break;
                    }
                }
            }
            '%' => {
                // printf conversions, as the game's texts use them: %s, %d,
                // %-12s, %.2f, %ls, %%.
                out.push(c);
                while let Some(&c) = chars.peek() {
                    out.push(c);
                    chars.next();
                    if !(c.is_ascii_digit() || "-+ #.lhz$".contains(c)) {
                        break;
                    }
                }
            }
            'a'..='z' => {
                out.push(LOWER[(c as u8 - b'a') as usize]);
                letters += 1;
            }
            'A'..='Z' => {
                out.push(UPPER[(c as u8 - b'A') as usize]);
                letters += 1;
            }
            _ => out.push(c),
        }
    }
    // About a third longer, as German or Russian often runs; half again for
    // short texts, which grow most in translation.
    let extra = if letters <= 1 {
        0
    } else if letters <= 10 {
        letters.div_ceil(2)
    } else {
        letters.div_ceil(3)
    };
    if extra > 0 {
        out.push(' ');
        for index in 0..extra {
            out.push(if index % 6 == 5 { ' ' } else { '~' });
        }
    }
    out.push(']');
    out
}

/// A language file's lines.
struct FileContents {
    name: Option<String>,
    entries: Vec<Entry>,
    problems: Vec<String>,
}

struct Entry {
    line: usize,
    label: String,
    form: Option<PluralCategory>,
    text: String,
}

impl Entry {
    fn key(&self) -> String {
        let mut key = self.label.to_ascii_uppercase();
        if let Some(form) = self.form {
            let _ = write!(key, "[{}]", form_name(form));
        }
        key
    }
}

fn parse(text: &str) -> FileContents {
    #[derive(PartialEq)]
    enum Section {
        None,
        Language,
        Strings,
        Unknown,
    }
    let mut contents = FileContents {
        name: None,
        entries: Vec::new(),
        problems: Vec::new(),
    };
    let mut section = Section::None;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = match name.trim() {
                name if name.eq_ignore_ascii_case("Language") => Section::Language,
                name if name.eq_ignore_ascii_case("Strings") => Section::Strings,
                name => {
                    contents
                        .problems
                        .push(format!("line {number}: unknown section [{name}]"));
                    Section::Unknown
                }
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            contents
                .problems
                .push(format!("line {number}: not Label=Text: {line}"));
            continue;
        };
        let (key, text) = (key.trim(), value.trim().replace("\\n", "\n"));
        match section {
            Section::Language if key.eq_ignore_ascii_case("Name") => contents.name = Some(text),
            Section::Language => contents.problems.push(format!(
                "line {number}: [Language] has only Name=, not {key}="
            )),
            Section::Strings => {
                let (label, form) = match key.strip_suffix(']').and_then(|key| key.split_once('['))
                {
                    Some((label, form)) => {
                        let Some(&(category, _)) = FORMS
                            .iter()
                            .find(|(_, name)| name.eq_ignore_ascii_case(form.trim()))
                        else {
                            contents.problems.push(format!(
                                "line {number}: [{form}] is not a plural form; use zero, one, two, few, many or other"
                            ));
                            continue;
                        };
                        (label.trim(), Some(category))
                    }
                    None => (key, None),
                };
                if label.is_empty() {
                    contents
                        .problems
                        .push(format!("line {number}: a text without a label"));
                    continue;
                }
                contents.entries.push(Entry {
                    line: number,
                    label: label.to_owned(),
                    form,
                    text,
                });
            }
            Section::None => contents
                .problems
                .push(format!("line {number}: a text before [Strings]")),
            Section::Unknown => {}
        }
    }
    contents
}

/// The `{name}` values a text fills in.
fn placeholders(text: &str) -> BTreeSet<&str> {
    text.split('{')
        .skip(1)
        .filter_map(|part| part.split_once('}').map(|(name, _)| name))
        .filter(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .collect()
}

/// What a language file leaves untranslated or gets wrong, against the
/// English VERA ships ([`check`]).
pub struct CheckReport {
    file: String,
    tag: Option<String>,
    name: Option<String>,
    forms: Vec<&'static str>,
    right_to_left: bool,
    labels: usize,
    untranslated: Vec<(String, String)>,
    missing_forms: Vec<String>,
    placeholders: Vec<String>,
    unknown: Vec<String>,
    game_labels: usize,
    problems: Vec<String>,
}

impl CheckReport {
    /// Nothing untranslated and nothing wrong.
    pub fn complete(&self) -> bool {
        self.tag.is_some()
            && self.untranslated.is_empty()
            && self.missing_forms.is_empty()
            && self.placeholders.is_empty()
            && self.unknown.is_empty()
            && self.problems.is_empty()
    }
}

impl Display for CheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(tag) = &self.tag else {
            return writeln!(
                f,
                "{}: name a language file vera20k.<tag>.ini, with a language tag such as de, pt-BR or zh-CN",
                self.file
            );
        };
        writeln!(
            f,
            "{}: {} ({tag}), plural forms {}{}",
            self.file,
            self.name.as_deref().unwrap_or("no [Language] Name="),
            self.forms.join(", "),
            if self.right_to_left {
                ", reads right to left"
            } else {
                ""
            }
        )?;
        let translated = self.labels - self.untranslated.len();
        writeln!(f, "{translated} of {} VERA texts translated", self.labels)?;
        if self.game_labels > 0 {
            writeln!(f, "{} of the game's own texts translated", self.game_labels)?;
        }
        let mut list = |heading: &str, lines: &mut dyn Iterator<Item = String>| -> fmt::Result {
            let lines: Vec<String> = lines.collect();
            if !lines.is_empty() {
                writeln!(f, "\n{heading} ({}):", lines.len())?;
                for line in lines {
                    writeln!(f, "  {line}")?;
                }
            }
            Ok(())
        };
        list(
            "Untranslated, with the English",
            &mut self
                .untranslated
                .iter()
                .map(|(label, english)| format!("{label}={}", english.replace('\n', "\\n"))),
        )?;
        list(
            "Plural forms missing",
            &mut self.missing_forms.iter().cloned(),
        )?;
        list(
            "Values that differ from the English",
            &mut self.placeholders.iter().cloned(),
        )?;
        list(
            "VERA labels English does not have (misspelt, or no longer used)",
            &mut self.unknown.iter().cloned(),
        )?;
        list("Lines not understood", &mut self.problems.iter().cloned())?;
        if self.complete() {
            writeln!(f, "\nComplete.")?;
        }
        Ok(())
    }
}

/// Check the language file `file_name` holding `text` against the English
/// VERA ships: what it leaves untranslated, which plural forms its language
/// needs and it lacks, `{values}` that differ from the English, labels VERA
/// does not have and lines it cannot read.
pub fn check(file_name: &str, text: &str) -> CheckReport {
    let english = parse(&shipped::text(shipped::FILES[0].1));
    let tag = file_tag(file_name)
        .filter(|tag| LanguageIdentifier::try_from_str(tag).is_ok())
        .map(str::to_owned);
    let contents = parse(text);
    let rules = plural_rules(tag.as_deref().unwrap_or(DEFAULT_LANGUAGE));
    let forms: Vec<PluralCategory> = rules.categories().collect();
    let mut report = CheckReport {
        file: file_name.to_owned(),
        tag,
        name: contents.name.clone(),
        forms: forms.iter().map(|&form| form_name(form)).collect(),
        right_to_left: reads_right_to_left(
            contents.entries.iter().map(|entry| entry.text.as_str()),
        ),
        labels: 0,
        untranslated: Vec::new(),
        missing_forms: Vec::new(),
        placeholders: Vec::new(),
        unknown: Vec::new(),
        game_labels: 0,
        problems: contents.problems,
    };
    // Each label once, in the English file's order, with its texts.
    let mut english_labels: Vec<(String, String, Vec<&Entry>)> = Vec::new();
    for entry in &english.entries {
        let upper = entry.label.to_ascii_uppercase();
        match english_labels
            .iter_mut()
            .find(|(label, _, _)| label.to_ascii_uppercase() == upper)
        {
            Some((_, _, entries)) => entries.push(entry),
            None => english_labels.push((entry.label.clone(), upper, vec![entry])),
        }
    }
    let mut translated: HashMap<String, Vec<&Entry>> = HashMap::new();
    for entry in &contents.entries {
        translated
            .entry(entry.label.to_ascii_uppercase())
            .or_default()
            .push(entry);
    }
    report.labels = english_labels.len();
    for (label, upper, english_entries) in &english_labels {
        let Some(entries) = translated.get(upper) else {
            let english_text = english_entries
                .iter()
                .find(|entry| entry.form.is_none_or(|form| form == PluralCategory::Other))
                .map_or(String::new(), |entry| entry.text.clone());
            report.untranslated.push((label.clone(), english_text));
            continue;
        };
        let plural = english_entries.iter().any(|entry| entry.form.is_some());
        if plural {
            let plain = entries.iter().any(|entry| entry.form.is_none());
            for &form in &forms {
                let given = entries.iter().any(|entry| entry.form == Some(form));
                if !given && !(plain && forms == [PluralCategory::Other]) {
                    report
                        .missing_forms
                        .push(format!("{label}[{}]", form_name(form)));
                }
            }
        }
        let wanted: BTreeSet<&str> = english_entries
            .iter()
            .flat_map(|entry| placeholders(&entry.text))
            .filter(|name| !plural || *name != "count")
            .collect();
        for entry in entries {
            let have = placeholders(&entry.text);
            let lacking: Vec<&str> = wanted.difference(&have).copied().collect();
            let extra: Vec<&str> = have
                .iter()
                .copied()
                .filter(|name| !wanted.contains(name) && !(plural && *name == "count"))
                .collect();
            if !lacking.is_empty() || !extra.is_empty() {
                let mut line = format!("line {}: {}", entry.line, entry.key());
                for name in lacking {
                    let _ = write!(line, ", needs {{{name}}}");
                }
                for name in extra {
                    let _ = write!(line, ", English has no {{{name}}}");
                }
                report.placeholders.push(line);
            }
        }
    }
    for (upper, entries) in &translated {
        let known = english_labels.iter().any(|(_, label, _)| label == upper);
        if known {
            continue;
        }
        if upper.starts_with("VERA:") {
            report
                .unknown
                .push(format!("line {}: {}", entries[0].line, entries[0].label));
        } else {
            report.game_labels += 1;
        }
    }
    report.unknown.sort();
    report
}

#[cfg(all(test, tests_i18n))]
mod tests {
    use super::*;

    fn language(tag: &str, text: &str) -> Arc<Language> {
        Arc::new(Language::from_file(tag, text))
    }

    /// The detailed object status lines ship in English with the slots their
    /// capture-time fillers provide.
    #[test]
    fn info_status_lines_ship_with_their_slots() {
        let english = language("en", &shipped::text(shipped::FILES[0].1));
        for (key, slot) in [
            ("VERA:INFORELOAD", "{time}"),
            ("VERA:INFOBUILDINGREPAIR", "{time}"),
            ("VERA:INFOBUILDINGREPAIR", "{cost}"),
        ] {
            let text = english
                .strings
                .get(key)
                .map(String::as_str)
                .unwrap_or_else(|| panic!("{key} is missing from the English file"));
            assert!(text.contains(slot), "{key} must contain {slot}");
        }
    }

    /// The quick-team preset that takes every seat off its team says only
    /// what it does, "No teams": the old label named a mode the preset is
    /// not, and said two things at once.
    #[test]
    fn free_for_all_preset_says_no_teams() {
        let english = language("en", &shipped::text(shipped::FILES[0].1));
        assert_eq!(
            english
                .strings
                .get("VERA:FREEFORALL")
                .map(String::as_str),
            Some("No teams")
        );
    }

    /// The ordered-start action says it assigns the AI starts in order, not
    /// just that it fills seats with AI.
    #[test]
    fn ordered_ai_starts_says_assign_in_order() {
        let english = language("en", &shipped::text(shipped::FILES[0].1));
        assert_eq!(
            english
                .strings
                .get("VERA:AISTARTSINORDER")
                .map(String::as_str),
            Some("Assign AI starts in order")
        );
    }

    /// A value is never read for names: a player called `{count}` keeps the
    /// name, and a name with no value stays as it is, or leaves no text where
    /// every name needs one. A `{` with no `}` is text.
    #[test]
    fn fill_puts_each_value_in_once() {
        let values: [(&str, &dyn Display); 2] = [("name", &"{count}"), ("count", &3)];
        assert_eq!(
            fill("{name} has {count} {rest}", &values),
            "{count} has 3 {rest}"
        );
        assert_eq!(fill_all("{name} has {count} {rest}", &values), None);
        assert_eq!(
            fill_all("{name} has {count} {", &values).as_deref(),
            Some("{count} has 3 {")
        );
    }

    /// The watch sees a language file added or rewritten, and ignores files
    /// the loader would not read.
    #[test]
    fn language_file_changes_change_the_watch_stamp() {
        let dir = std::env::temp_dir().join(format!("vera-i18n-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("vera20k.xx.ini");
        std::fs::write(&file, "[Language]\nName=Test\n").unwrap();
        let before = language_file_stamp(Some(&dir), None);
        assert_eq!(before.len(), 1);
        assert!(before[0].0.ends_with("vera20k.xx.ini"));
        // A file the loader never reads does not wake the watch.
        std::fs::write(dir.join("other.ini"), "x").unwrap();
        assert_eq!(language_file_stamp(Some(&dir), None), before);
        // A rewrite does.
        std::fs::write(
            &file,
            "[Language]\nName=Test\n[Strings]\nVERA:ChooseMap=S\n",
        )
        .unwrap();
        assert_ne!(language_file_stamp(Some(&dir), None), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn plural_forms_follow_the_language_rules() {
        let english = "[Strings]\nVERA:Behind[one]={count} frame behind\nVERA:Behind[other]={count} frames behind\n";
        let catalog = Catalog::new(vec![language("en", english)]);
        let text = |count: u32| catalog.plural("VERA:BEHIND", count.into()).unwrap();
        assert_eq!(text(1), "{count} frame behind");
        assert_eq!(text(2), "{count} frames behind");

        let russian = "[Strings]\nVERA:Behind[one]=один\nVERA:Behind[few]=несколько\nVERA:Behind[many]=много\n";
        let mut catalog = Catalog::new(vec![language("en", english), language("ru", russian)]);
        catalog.selected = catalog.languages[1].clone();
        let text = |count: u32| catalog.plural("VERA:BEHIND", count.into()).unwrap();
        assert_eq!(
            [text(1), text(3), text(5), text(21)],
            ["один", "несколько", "много", "один"]
        );
    }

    #[test]
    fn the_system_language_picks_the_closest_file() {
        let available = ["en", "zh-CN", "pt-BR", "pt-PT"];
        let pick = |preferred: &[&str]| best_match(&available, preferred.iter().copied());
        assert_eq!(pick(&["zh-Hans-CN"]), Some(1));
        assert_eq!(pick(&["zh_CN.UTF-8"]), Some(1));
        assert_eq!(pick(&["pt-PT", "en-US"]), Some(3));
        assert_eq!(pick(&["pt-BR"]), Some(2));
        // A language VERA lacks yields to the next preference.
        assert_eq!(pick(&["fi-FI", "en-GB"]), Some(0));
        assert_eq!(pick(&["fi-FI"]), None);
    }

    #[test]
    fn the_pseudo_language_keeps_values_and_formats() {
        assert_eq!(pseudo("Rank {rank}, %d%%"), "[Ŕåñķ {rank}, %d%% ~~]");
        assert_eq!(pseudo("OK"), "[ÖĶ ~]");
        assert_eq!(pseudo("A"), "[Å]");
        assert_eq!(pseudo(""), "");
        assert_eq!(pseudo(" "), " ");
    }

    /// A catalog of English and Thai with Thai in use, and the mods' text
    /// read from `files` (name, text).
    fn thai_with_mod_strings(files: &[(&str, &str)]) -> Catalog {
        let english = "[Strings]\nGUI:Ok=OK\nVERA:ChooseMap=Choose map\n";
        let thai = "[Strings]\nGUI:Ok=ตกลง\n";
        let mut catalog = Catalog::new(vec![language("en", english), language("th", thai)]);
        catalog.selected = catalog.languages[1].clone();
        catalog.mod_strings = ModStrings::read(["en", "th"], |name| {
            files
                .iter()
                .find(|(file, _)| file.eq_ignore_ascii_case(name))
                .map(|(_, text)| text.as_bytes().to_vec())
        });
        catalog
    }

    /// A mod's `strings.ini` beats the game's table and the
    /// language file, its `strings.<tag>.ini` beats `strings.ini` only while
    /// that language is in use, and String Keys still shows keys.
    #[test]
    fn mod_strings_win_over_the_table_and_the_language_and_yield_to_keys() {
        let mut catalog = thai_with_mod_strings(&[
            (
                "strings.ini",
                "; a mod's text\n[Strings]\nGUI:Ok=Okay; sure\nGUI:Exit=Leave\\nnow\n",
            ),
            ("STRINGS.TH.INI", "\u{feff}[Strings]\ngui:exit=ออก\n"),
            ("strings.de.ini", "[Strings]\nGUI:Exit=Raus\n"),
        ]);
        let mut csf =
            crate::assets::csf_file::test_csf(&[("GUI:Ok", "Okay?"), ("GUI:Exit", "Exit Game")]);
        apply_catalog(&catalog, &mut csf, false);
        assert_eq!(csf.text("GUI:OK"), "Okay; sure");
        assert_eq!(csf.text("GUI:Exit"), "ออก");

        catalog.selected = catalog.languages[0].clone();
        apply_catalog(&catalog, &mut csf, false);
        assert_eq!(csf.text("GUI:Exit"), "Leave\nnow");

        apply_catalog(&catalog, &mut csf, true);
        assert_eq!(csf.text("GUI:Exit"), "GUI:EXIT");
        assert_eq!(csf.text("GUI:Ok"), "GUI:OK");
    }

    /// The shipped English, 简体中文, 繁體中文 and Vietnamese files, with the
    /// one tagged `tag` in use.
    fn shipped_catalog(tag: &str) -> Catalog {
        let languages: Vec<Arc<Language>> = shipped::FILES
            .iter()
            .filter(|(known, _)| ["en", "zh-CN", "zh-TW", "vi"].contains(known))
            .map(|(known, text)| language(known, &shipped::text(text)))
            .collect();
        let mut catalog = Catalog::new(languages);
        catalog.selected = catalog.find(tag).unwrap().clone();
        catalog
    }

    #[test]
    fn a_catalog_translation_needs_the_exact_original_even_in_string_key_mode() {
        let catalog = shipped_catalog("zh-CN");
        let key = "VERA:AutoCommanderSettings";
        assert_eq!(
            translated_original(&catalog, key, "Settings", false).as_deref(),
            Some("设置")
        );
        assert_eq!(
            translated_original(&catalog, key, "Settings", true),
            Some(key.to_ascii_uppercase())
        );
        for show_keys in [false, true] {
            assert_eq!(
                translated_original(&catalog, key, "Preferences", show_keys),
                None
            );
            assert_eq!(
                translated_original(&catalog, "Unknown", "Settings", show_keys),
                None
            );
        }
    }

    /// With a game in Traditional Chinese, 简体中文 shows the game's own names
    /// in Simplified characters instead of the file's translations of the
    /// English ones, and 繁體中文 shows them as they are. VERA's own labels,
    /// the game labels VERA words itself in every language (the English file
    /// gives them too) and labels the game lacks still come from the file.
    /// A game in English still gets the file's translations.
    #[test]
    fn the_players_own_chinese_text_wins_over_the_files_translation() {
        let traditional = [
            ("GUI:ShortGame", "快速對戰遊戲"),
            ("GUI:MCVRepacks", "基地車重新部署"),
            ("GUI:Back", "上一頁"),
            ("NAME:MTNK", "灰熊戰車"),
        ];
        let mut csf = crate::assets::csf_file::test_csf(&traditional);
        apply_catalog(&shipped_catalog("zh-CN"), &mut csf, false);
        assert_eq!(csf.text("GUI:ShortGame"), "快速对战游戏");
        assert_eq!(csf.text("GUI:MCVRepacks"), "基地车重新部署");
        assert_eq!(csf.text("NAME:MTNK"), "灰熊战车");
        assert_eq!(csf.text("GUI:Back"), "返回");
        assert_eq!(csf.text("VERA:ChooseMap"), "选择地图");
        assert_eq!(csf.text("GUI:AIEasy"), "简单敌人");

        apply_catalog(&shipped_catalog("zh-TW"), &mut csf, false);
        assert_eq!(csf.text("GUI:ShortGame"), "快速對戰遊戲");
        assert_eq!(csf.text("NAME:MTNK"), "灰熊戰車");
        assert_eq!(csf.text("VERA:ChooseMap"), "選擇地圖");

        // Vietnamese is not the game's language: its file translates.
        apply_catalog(&shipped_catalog("vi"), &mut csf, false);
        assert_eq!(csf.text("GUI:ShortGame"), "Game Ngắn");

        let mut english = crate::assets::csf_file::test_csf(&[
            ("GUI:ShortGame", "Quick Battle Game"),
            ("GUI:MCVRepacks", "MCV Can Redeploy"),
        ]);
        apply_catalog(&shipped_catalog("zh-CN"), &mut english, false);
        assert_eq!(english.text("GUI:ShortGame"), "短局游戏");
        assert_eq!(english.text("GUI:MCVRepacks"), "基地车可打包");
    }

    /// The Bay of Pigs map, whose name the game's Traditional text misspells
    /// (豬纙灣), shows as 猪猡湾 in 简体中文: the map list reads the name from
    /// its label, NAME:WEEK35, in missionsmd.pkt.
    #[test]
    fn the_bay_of_pigs_shows_as_its_simplified_name() {
        let mut csf = crate::assets::csf_file::test_csf(&[
            ("NAME:WEEK35", "豬纙灣（2-6）"),
            ("GUI:ShortGame", "快速遊戲"),
            ("NAME:MTNK", "灰熊坦克"),
        ]);
        apply_catalog(&shipped_catalog("zh-CN"), &mut csf, false);
        assert_eq!(csf.text("NAME:WEEK35"), "猪猡湾（2-6）");
    }

    /// The howitzer, which the game's Traditional text names 榴彈砲 with a
    /// Taiwan form the table keeps, shows as 榴弹炮 in 简体中文, its
    /// briefing's particles as 着, and a misspelt line as what it means.
    #[test]
    fn the_howitzer_shows_as_its_simplified_name() {
        let mut csf = crate::assets::csf_file::test_csf(&[
            ("NAME:HOWI", "榴彈砲"),
            ("VOX:MT1DS07", "現在命令您的部隊沿著馬路往下走。"),
            (
                "MSG:PLANNINGMODEHETEROSEL",
                "所有選擇部隊必須必須於相同路徑點路線",
            ),
            ("GUI:ShortGame", "快速遊戲"),
        ]);
        apply_catalog(&shipped_catalog("zh-CN"), &mut csf, false);
        assert_eq!(csf.text("NAME:HOWI"), "榴弹炮");
        assert_eq!(csf.text("VOX:MT1DS07"), "现在命令您的部队沿着马路往下走。");
        assert_eq!(
            csf.text("MSG:PLANNINGMODEHETEROSEL"),
            "所有选择部队必须于相同路径点路线"
        );
    }

    #[test]
    fn mods_cannot_replace_the_network_access_prompt_or_actions() {
        let catalog = thai_with_mod_strings(&[
            ("strings.ini", "[Strings]\nVERA:CopyAddress=custom\nVERA:LanModOffer=custom\n"),
            ("strings.th.ini", "[Strings]\nvera:connectusingtransport=custom\nVERA:ChooseMap=custom\n"),
        ]);
        for key in ["VERA:CopyAddress", "VERA:LanModOffer", "VERA:ConnectUsingTransport"] {
            assert!(catalog_text(&catalog, key).is_none());
        }
        assert_eq!(catalog_text(&catalog, "VERA:ChooseMap").as_deref(), Some("custom"));
    }

    /// A mod can rename VERA's own labels too, including counted labels.
    #[test]
    fn mod_strings_rename_veras_own_labels() {
        let catalog = thai_with_mod_strings(&[(
            "strings.th.ini",
            "[Strings]\nVERA:ChooseMap=เลือกแผนที่\nVERA:LobbySpectators={count} กำลังดู\n",
        )]);
        assert_eq!(
            catalog_text(&catalog, "VERA:ChooseMap").as_deref(),
            Some("เลือกแผนที่")
        );
        assert_eq!(
            catalog_plural(&catalog, "VERA:LobbySpectators", 2u32.into()).as_deref(),
            Some("{count} กำลังดู")
        );
        let catalog = thai_with_mod_strings(&[]);
        assert_eq!(
            catalog_text(&catalog, "VERA:ChooseMap").as_deref(),
            Some("Choose map")
        );
    }

    /// The game folder's `strings.ini` gives way to the player's mod's
    /// whole file.
    #[test]
    fn mod_strings_from_the_players_mod_replace_the_game_folders() {
        use crate::map::source::test_support::TestDirectory;
        let game = TestDirectory::new("mod-strings-game");
        game.write("strings.ini", b"[Strings]
GUI:A=game
GUI:B=game
");
        let player = TestDirectory::new("mod-strings-player");
        player.write("Strings.ini", b"[Strings]
GUI:C=player
");
        player.write("strings.th.ini", "[Strings]
GUI:C=ผู้เล่น
".as_bytes());
        let assets = crate::assets::asset_manager::AssetStore::<
            crate::assets::asset_manager::NoRoomInis,
        >::from_loose_roots_with_mod_for_test(game.path(), player.path());
        let mods = ModStrings::read(["en", "th"], |name| assets.get(name));
        let text = |tag: &str, key: &str| mods.text(tag, key).map(str::to_owned);
        assert_eq!(text("en", "GUI:A"), None);
        assert_eq!(text("en", "GUI:C").as_deref(), Some("player"));
        assert_eq!(text("th", "GUI:C").as_deref(), Some("ผู้เล่น"));
    }

    #[test]
    fn mod_strings_files_are_strings_ini_and_its_language_copies() {
        for name in [
            "strings.ini",
            "STRINGS.INI",
            "strings.th.ini",
            "Strings.pt-BR.ini",
            "strings.zh-Hans-CN.ini",
            "strings.es-419.ini",
        ] {
            assert!(is_mod_strings_file(name), "{name}");
        }
        for name in [
            "strings..ini",
            "strings.txt",
            "mystrings.ini",
            "strings.th.ini.bak",
            "strings.foo/bar.ini",
            "strings.v2.ini",
            "strings.en.bak.ini",
            "strings.my ai.ini",
            "strings.qps-ploc.ini",
            "strings.rulesmd.ini",
        ] {
            assert!(!is_mod_strings_file(name), "{name}");
        }
    }

    #[test]
    fn bundled_resources_round_trip_including_subtitles_and_cameos() {
        for (files, suffix) in [
            (shipped::FILES, "ini"),
            (shipped::SUBTITLES, "subtitles.txt"),
            (shipped::CAMEO_LABELS, "cameos"),
        ] {
            for (tag, data) in files {
                let name = format!("vera20k.{tag}.{suffix}");
                let expected =
                    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(&name)).unwrap();
                assert!(shipped::bytes(data).as_ref() == expected, "{name}");
            }
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn shipped_languages_are_complete() {
        for (tag, text) in shipped::FILES {
            let report = check(&format!("vera20k.{tag}.ini"), &shipped::text(text));
            assert!(report.complete(), "{report}");
        }
    }
}
