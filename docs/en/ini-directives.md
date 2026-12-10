# INI file directives

VERA expands includes in its existing INI source-selection path. Ares
`[#include]` runs in every build in a game read the Ares way ([Ares](ares.md)),
as a selected mod that ships `ares.mix` makes it. Phobos `[$Include]` and
`$Inherits=` also run in every build: natively `-Include` and `-Inheritance` are
launch switches, and VERA has no launch switch, so the document's own data is
the switch. Other INIs without those keys treat them as ordinary, unused INI
content. These are extension directives, not native YR syntax. Files
without directives keep their native parsed representation, duplicate-section
behavior, content hash and saved encoding. The raw `IniFile` byte parser and
deserializer never load other files.

The `$Inherits` section-copy policy below is the ra2-mono adaptation credited in
[Source mapping](#source-mapping), not an Ares or Phobos claim; Phobos's own
`$Inherits` reads through a different hook.

```ini
[#include]
2=units.ini
10=weapons.ini

[ExampleUnit]
$Inherits=CommonUnit
Strength=250
```

## Precedence and boundaries

- A document's `[$Include]` runs and takes over from its `[#include]`, as
  Phobos `-Include` does by restoring the vanilla bytes at the Ares hooks
  (gamemd `0x474200`/`0x474314`). In a game read the Ares way, a document
  without `[$Include]` expands its `[#include]`. Natively one launch runs one
  dialect; VERA has no `-Include` launch switch, so the section's presence
  selects the Phobos dialect in every build, and a `$Inherits=` entry alone
  expands inheritance without touching an `[#include]`.
- Include lists are read in stored entry order, as Ares walks them with
  `INIClass::GetKeyName` (`0x00526CC0`). Phobos iterates the section's
  `EntryIndex`, gamemd's CRC lookup index; VERA keeps stored order for it too.
  Numeric-looking keys only provide unique names; they do not reorder reads.
- The current document is read before its included files in both dialects.
  Descendants override their including document, and later list entries
  override earlier ones. Ares documents the same result: root
  `[E1] Strength=200` plus included `Strength=300` gives `300`
  ([official example](https://ares-developers.github.io/Ares-docs/new/misc/include.html));
  Phobos says the later-read value wins. Ares's tail hook at `0x474314` and
  Phobos's `CCINIClass_Load_Inheritance` at `0x474230` both merge after load.
- Both dialects read each file once per root load. Ares records every file it
  reads (`CCINIClass_ReadCCFile1`), skips a listed name already recorded
  (case-insensitive `_stricmp`) and clears the record only when the outermost
  read returns; Phobos keeps `SavedIncludes`. A missing listed file is skipped
  by Ares and fatal under Phobos (`Debug::FatalErrorAndExit`).
- Natively each included file loads into the INI that lists it, through
  `LoadFromStraw`'s merge arm. A game read the Ares way does the same, with Ares's
  parser hooks ([Ares INI syntax](ares-ini-syntax.md)); other games compose with
  `IniFile::merge`.
- An included file's `[#include]` list joins the root's. Ares walks that one
  list with an index every nesting level shares (`CCINIClass_ReadCCFile2`
  `10064660`), so a parent's remaining entries are read before the entries its
  child adds. A child entry that reuses a key replaces the earlier entry. The
  walk continues from the entry it last read (Ares's `GetKeyName` hook
  `100651D0`), and VERA reads the first entry it has not yet read.
  Residual: if a child replaces the entry being walked, native continues from
  freed memory. VERA reads the replacing entry and the entries after it.
- Residual: Phobos re-walks its shared `$Include` section after each file,
  skipping saved names. VERA follows each file's own `$Include` list
  depth-first instead, so for nested Phobos lists a parent's remaining
  entries are read after the child's list.
- Inheritance runs after the complete Include expansion. `$Inherits=A,B` copies
  only missing keys: child-authored values win, then the first supplying parent,
  so a left parent wins over a right one. Inheritance is recursive and
  depth-first per parent. A parent may sit anywhere in the document, not only
  above the child, because the copy walks the whole store. A parent resolves
  through the native CRC lookup, which ignores ASCII case, as Phobos does; empty
  list items are skipped. Directive keys are not inherited.
- Phobos documents that `-Inheritance` disables Ares's `[A]:[B]` inheritance,
  but its code does not remove that hook; VERA keeps both, as Phobos actually
  runs. A document that uses both gets both.
- Missing files, callback failures, missing parents, cycles and depth limits
  produce structured diagnostics with the source and reference chain. The
  default policy warns and skips the failed reference; independent references
  continue, except that a missing Phobos `$Include` reference is always fatal.
  Strict callers reject the owned candidate on the first diagnostic.
- The default depth limit is 64 reference edges below the active root, a VERA
  safety bound because native has none. It is checked before the next Include
  read. Completed inheritance parents may be reused without descending.
- Inheritance copies are also charged against an aggregate expanded-text budget,
  checked before each copy and only for entries the child does not author: 64
  times the composed document's own key and value text, at least 1 MiB and at
  most 32 MiB. The depth and cycle limits cannot bound one parent inherited by
  many children; the multiple leaves room for a legitimately wide fan-out while
  a small document cannot license a large store. Exceeding the budget always
  fails the load instead of publishing a partially inherited store, as the 1024
  include-reference limit does. Retail content is far below it.
- Logical Include identities normalize slash direction, dot segments and ASCII
  casing independently of host OS/cwd. File lookup stays with the existing VFS.
  All Include references use that same resource root, not the including file's
  host directory. This adds neither arbitrary host-path access nor new MIX mounts.
- Every composed INI pays one section scan for `$Inherits=` even when it holds
  none; the depth, reference and text limits bound the expansion that follows,
  and retail data holds no such entry.

Native lexical rules still apply, including exact section/key casing, omitted
empty values and entry-less sections, byte widening and the physical line limit.
This deliberately does not transplant mono's UTF-8 parser or change vanilla YR
lexing to match a different extension dialect. In particular an empty directive
section discarded by the native parser cannot override another parsed section.
The depth limit bounds active recursion, not total graph size or repeated-DAG
expansion work; the include-reference limit, the 32 MiB included-source budget
and the expanded-text budget bound that work instead.
Opaque resource aliases are not a filesystem/symlink sandbox.
Optional layers retain their existing error policy: an unavailable or failed
`langrule.ini`, `soundmd.ini` or `evamd.ini` is skipped with a warning, so a
fatal Phobos include error inside one of those optional files does not abort
startup. Required Rules, ART, AI and map selections propagate it.
Original/No mod skips `langrule.ini` entirely; its optional selection and
expansion apply only to selected mods.

## Production integration

Every build's `rules::retail_sources::select_ini` expands directives before
transferring the selected physical snapshots to the existing ordered Rules
owner. `DirectiveOptions::production` enables Ares' dialect in a game read the
Ares way, and the Phobos dialect from the document's own data: a `[$Include]`
section takes over from its `[#include]`, and a `$Inherits=` entry expands
inheritance, with no build capability involved. That shared entry serves Rules,
fixed Art, AI, mode/campaign definitions, sound and EVA. The theme catalog uses
the same entry while retaining its separate YR/RA2 playlist handling.
Asset-backed map gameplay and metadata expand the decoded map INI before
reading its fields; maps retain the existing physical root source identity,
including MMX wrapper bytes.

The root `IniSourceIdentity` still hashes the exact root bytes. `SelectedIni`
additionally exposes the included physical sources, in traversal order, and
structured diagnostics. Included values enter the existing effective INI/rules
hash and stored processed INI. Loading a snapshot reads that stored content; it
does not open Include files again. The saved Rules owner and snapshot header retain
the build capability; a build with a different capability rejects the save before
admitting its simulation.

## Online rooms and maps

A custom LAN room's snapshot packs the host's resolved `[$Include]` files in
every build, and a `$Inherits=` expansion enters the snapshot's effective rules
digest. A released build that did not expand those directives therefore
computes a different digest from the same mod, and the room refuses Start as a
rules difference, naming what differs; a rollback returns to that build's own
expansion. Both sides keep the ordinary per-file verification, so a tampered or
partial pack is still rejected before loading.

A map whose `[$Include]` names a file the installation lacks fails to load, as
Phobos exits on a missing include. The same read also produces the map's
metadata, so such a map can drop out of a map list instead of appearing with
different values. Retail maps and retail rules carry neither key, so a retail
game is unchanged.

VERA has no `-Include`/`-Inheritance` launch switch: a document that ships
`[$Include]` always takes the Phobos dialect in place of its `[#include]`, and a
player cannot select Ares' dialect for that document at run time.

The change does not select other game roots, configure an arbitrary archive
stack, port other Ares/Phobos gameplay tags, or establish compatibility with any
one mod. Raw metadata helpers without an asset provider
remain physical readers. It does not load Ares or Phobos DLLs.

## Read-only probe

```text
asset ini-expand rulesmd.ini --ra2-dir <YR directory> --strict
asset ini-expand rulesmod.ini --ra2-dir <mod directory> --source-only --all-mixes --strict
asset ini-expand root.ini --ra2-dir <game directory> --max-depth 16
```

The JSON reports root and dependency identities, diagnostics, physical and unique
section counts, newly supplied sections and the effective INI hash. `--strict`
rejects reference errors; normal mode reports them without hiding the valid
branches. `--all-mixes` is the pre-existing tooling-only wider search: a successful
probe with it does not mean the game's normal archive stack finds those files.
The explicit read-only `asset ini-expand` probe remains available without either
feature and asks for both dialects (`DirectiveOptions::default`), preferring
`$Include` when both sections exist. It uses the same parser, provider and
traversal as enabled gameplay. Neither probe success nor a passing regression is
an in-game acceptance test for a mod.

`--source-only` creates an explicit INI-tool resource root without the normal
game's required archive bootstrap (for example a MOD directory without
`multimd.mix`). By itself it reads loose root files; adding `--all-mixes` uses
the existing disk-MIX tool scan. The JSON marks this as `tooling_ini_root`, not
the game archive stack. The game constructor and its required-media checks are
unchanged. This mode does not promise the native archive priority for a MOD.

## Source mapping

The include and inheritance traversal was adapted from **baixiong443**'s
ra2-mono `IniFile`, including the bounded traversal fix. `$Inherits` remains
that adaptation; its uncommitted files are not claimed at a published donor
commit. This contribution is under VERA's GPLv3; no Ares/Phobos C++ is imported.

| native source | VERA adaptation |
| --- | --- |
| Ares.dll `CCINIClass_ReadCCFile1`/`2` hooks (gamemd `0x474200`/`0x474314`, `ReadCCFile` `0x4741F0`) | Ares dialect in `rules/ini_directives.rs`: one walk over the shared stored-order list, once-per-root-load skip, missing file skipped, merge after load |
| Ares `INIClass::GetKeyCount` `0x526960`, `GetKeyName` `0x526CC0`, `ReadString` `0x528A10` | `IniSection::physical_entries` walk plus `read_name` with the native `0x80` buffer capacity |
| Phobos `src/Misc/Hooks.INIInheritance.cpp` (`CCINIClass_Load_Inheritance` `0x474230`) | Phobos dialect: `$Include`, `SavedIncludes` once-per-file, fatal missing file, merge after load |
| Phobos `src/Phobos.cpp` `-Include` (`0x474200`/`0x474314` restored) | A document's `$Include` takes over from its `[#include]` in every build; the section is the switch, since VERA has no launch argument |
| ra2-mono `IniFile.cs` (`InheritFromParent`, `DirectiveTraversal`), `IniDirectiveProcessingOptions.cs` | `$Inherits` policy, structured diagnostics, strict mode and the VERA depth/work limits |
| `Ra2.Tests/IniDirectiveTests.cs` | `rules/ini_directives_tests.rs`, plus VERA VFS, typed processing, map, hash and restore regressions |

Intentional adaptations are the host's native parser/merge and immutable source
snapshots, root-relative VFS naming instead of host-cwd identity, VERA's bounded
depth/work limits (native has neither), and strict loads discarding their owned
candidate. Phobos's skipped-first-line quirk is not reproduced: VERA parses the
whole included file. The documented Ares example and the include policies read
from Ares.dll and the Phobos source are covered by Rust regressions, not an Ares
DLL run.
