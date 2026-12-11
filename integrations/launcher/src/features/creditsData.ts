export interface ContributorCredit {
  readonly handle: string;
  readonly displayName?: string;
  readonly role?: string;
  readonly workedOn: string;
  readonly active?: boolean;
}

export interface UpstreamGroup {
  readonly id: string;
  readonly name: string;
  readonly notice?: string;
  readonly license?: string;
  readonly description: string;
  readonly roles: ReadonlyArray<{
    readonly label: string;
    readonly names: readonly string[];
  }>;
}

export interface MediaCredit {
  readonly title: string;
  readonly author: string;
  readonly detail: string;
  readonly license: string;
}

export interface CommunityCredit {
  readonly name: string;
  readonly detail: string;
}

export interface CreditsMetadata {
  readonly snapshotDate: string;
  readonly mergedPrCountLabel: string;
  readonly contributorCount: number;
}

export const CREDITS_METADATA: CreditsMetadata = {
  snapshotDate: '2026-12-08',
  mergedPrCountLabel: '4,550+',
  contributorCount: 52,
};

export const PROJECT_LEAD: ContributorCredit = {
  handle: 'hrusten',
  displayName: 'Halvor Nikolai Rusten',
  role: 'Creator & Lead Maintainer',
  workedOn:
    'Core Rust engine, Yuri’s Revenge & Red Alert 2 simulation parity, ECS architecture, lockstep networking & relay infrastructure, desktop launcher, and release pipeline.',
  active: true,
};

export const CORE_CONTRIBUTORS: readonly ContributorCredit[] = [
  {
    handle: '1372704087',
    workedOn:
      'Phobos extensions (shields, custom radiation, ore spawners, digital display, AttachEffect, critical hits, building queue, AI limits), Ares side/country hooks, Kratos PP ports, NPatch/NPSE hooks, semi-transparent fog, Chinese shell fonts, and the Documentation Atlas.',
    active: true,
  },
  {
    handle: 'libi',
    workedOn:
      'WebAssembly browser engine (WebGL2, WebRTC LAN, WS gateway, simulation worker), Wasm extension modules (rules.wasm, ui.wasm, Rust & TypeScript SDKs), off-render simulation thread, Ares 3.0 alignment (Tunnel locomotor, Carryalls, RMG, particles, superweapons, sidebar), HD picture/model art, and workspace crate splitting.',
    active: true,
  },
  {
    handle: 'zzzzzzh123',
    workedOn:
      'Ares opt-in engine capability, EMP, custom armor, AttachEffect chain, HunterSeeker, KillDriver, extended IFV modes, House survival, kill bounties, FactoryOwners, EVA & promotion sounds, tank bunker & building-upgrade weapons, and hospital/machine-shop self-heal.',
  },
  {
    handle: 'EncoreAlpha',
    workedOn:
      'Built-in Ares 3.0p1 gameplay & EMP fixes, Behavior & Rule Engine architecture (ModePolicy, admitted rules, source-scoped House control), authored multiplayer campaigns & LAN rooms, RA2/YR shell art & score screens, and core combat/rules parity.',
  },
  {
    handle: 'HaoJun0823',
    workedOn:
      'Accessibility & quality-of-life (Ctrl+D smart command, colour-vision filter, detailed EVA text, relation colours, multi-column sidebar, building queue), 120-player offline skirmish & 15 teams, replay-to-MP4 video export, save compression, Traditional Chinese & Korean docs, and release/nightly CI.',
    active: true,
  },
  {
    handle: 'spy442299',
    workedOn:
      'Expanded Random Map Generator (up to 30 players & 500×500, Archipelago/Urban/Desert theaters, towns, Fair Starts, Presets, share codes, .yrm export), HD-2D art packs & voxel picture rendering (turrets, HVA animations, lifted shadows), widescreen menus, and AINearestEnemy.',
    active: true,
  },
  {
    handle: '996666925',
    workedOn:
      'Planning Mode & minimap waypoints, mouse-wheel zoom & minimap scaling, 18,278 map waypoint limit, 30-player house tokens, TypeScript Wasm SDK packaging, wgpu upgrades, IME map search, naval repairs, Chrono/Tesla visuals, and YR Map Editor integration.',
    active: true,
  },
  {
    handle: 'iamapig120',
    workedOn:
      'Shell & dialog UI scaling, main-menu RA2/YR edition switch & classic cursors, launcher Options polish, browser save/replay/screenshot persistence, tooltip & credits-roll scaling, and Windows UDP relay resilience.',
    active: true,
  },
  {
    handle: 'hathlife',
    workedOn:
      'Android platform bring-up (GameActivity, keyboard/IME input, Credential Manager autofill, LAN play, stylus & touchpad controls, mod import/export, HD map previews) and the Android Touch HUD (house colour palettes, minimap gestures, Material icons, compact drawers).',
    active: true,
  },
  {
    handle: 'ckbk456',
    workedOn:
      'Retail combat & simulation parity: turret weapon scanning, tank bunker radio contacts, destroyed-transport scatter, projectile damage decay, aircraft shroud & bobbing, animation shadows & translucency, campaign hunters, and AI captured-building sales.',
  },
  {
    handle: 'CCDawn',
    workedOn:
      'Read-only simulation observation surface & externally-driven House AI policy, Phobos tactical build description, target-candidate gates, gate sprite admission, and Tank Bunker splash-protection parity.',
  },
  {
    handle: 'flitting',
    workedOn:
      'Campaign trigger & map-script parity (CellTags, spy events, Team script globals, unit follower chains, mineral chain reactions, FlashCameo, reinforcement harvesters), wave rendering fixes, and map observation oracle tooling.',
  },
  {
    handle: 'Dave-he',
    workedOn:
      'Headless skirmish JSON Lines CLI, stock Yuri’s Revenge end-to-end checks, pathfinding survey & A* optimizations, off-screen draw deferral, fallible SHP RLE bounds, MIX lookup accuracy, and relay/LAN/WOL roster fixes.',
    active: true,
  },
  {
    handle: 'yychatgpt0521-oss',
    workedOn:
      'Experimental 6-tab sidebar (Aircraft & Naval tabs), optional Noto Sans CJK font selector, Mental Omega ("mo") archive/INI profiles & underground Tunnel reinforcements, Ares insignia/Iron Curtain/paradrop/Firestorm Wall fixes, and AI/shadow performance.',
    active: true,
  },
  {
    handle: 'AdrianLuo-X',
    workedOn:
      'Infantry combat, fear/panic, ammo refill, berserk & guard parity, mind-controlled building visuals, cloak reload reset, LAN planned-order & gateway/signaling queue hardening, and trackpad sidebar scrolling.',
  },
  {
    handle: 'Krisztiaan',
    workedOn:
      'Early Yuri’s Revenge simulation & runtime foundations, production factory timing, prone damage scaling, RE-backed pathfinding zoning & bridge helpers, renderer/asset hot paths, and Phobos shield hook ordering.',
  },
  {
    handle: 'DavidTanner',
    workedOn:
      'Early networking stage 0/1 (live session mode & per-frame sync checksum), crate collection, garrisoning, Rocketeer/Harrier spawning, EVA voice & SFX playback, fog-of-war wall hiding, and modifier key tracking.',
  },
  {
    handle: 'ain-soph',
    workedOn:
      'Original Red Alert 2 (game.exe) AI & unit behavior parity (base defenses, economy rebuild, teams, triggers, superweapons), VERA AI harvester ore-latch fixes, Wasm module seat sight/Waypoint/OnMap APIs, and Genetic Mutator/threat-kernel fixes.',
    active: true,
  },
  {
    handle: 'jhaizhou-ops',
    workedOn:
      'AV1 WebM cutscene & radar movie playback, WebP HD art-pack decoding, Opus MIX folder repacking, Simplified Chinese game text, Android picture memory budgets & pinch-zoom fixes, and voxel pose-page reuse.',
    active: true,
  },
  {
    handle: 'baixiong443',
    workedOn:
      'Ares GenericWarhead, UnitDelivery, superweapon building gates & paid single/two-stage superweapons, INI $Include/$Inherits & YR/MO profiles, team script actions 10 & 56, and switchable render interpolation.',
  },
  {
    handle: 'jarvis-jhk',
    workedOn:
      'Endless build (Ctrl+click), build-next (Alt+click) & cancel-all cameo shortcuts, opt-in autosave, Upgrade Crate Limit & Extra Upgrade Crates skirmish options, Android fullscreen & original-sidebar touch controls, and off-map shroud.',
    active: true,
  },
  {
    handle: 'zzzzzzzh321',
    workedOn:
      'Ares per-type parachute animations & WaterImage for voxel vehicles, building turret upgrades & WallTower handling, depot repair save reset, garrison unload targeting, and voxel replacement models.',
  },
  {
    handle: 'icharge',
    workedOn:
      'Thai (th) game localization & movie subtitles, real-time i18n devtool hot-reload, Options audio output device picker, launcher-ticket lobby sign-in, browser Pointer Lock & canvas sizing, mod strings.ini overrides, and translucent-fog fixes.',
    active: true,
  },
];

export const COMMUNITY_CONTRIBUTORS: readonly ContributorCredit[] = [
  {
    handle: 'ckbk123',
    workedOn:
      'Weapon, death & building-working audio ordering, Gattling & turret loops, House building power roster, Tank Bunker follow release, and Harrier dock cycle tests.',
  },
  {
    handle: '928274',
    workedOn:
      'SHP building & 32-frame vehicle turrets, Ares live AlphaImage glows & projectile CustomPalette, Tunnel dig animations, InfDeathAnim, Jumpjet sensor circles, and decloak visuals.',
  },
  {
    handle: 'VVoidV',
    workedOn:
      'Older desktop save converter (v0.3.8+), random-map fairness report & generation progress bar, tooltip flicker fix, post-load Menu/Diplomacy repair, and audio exit-crash fix.',
  },
  {
    handle: 'Flactine',
    workedOn:
      '[VERA] HealthBars strip modes, pixel-aligned Large sidebar cameos, right-click double-click type select, Original YR Style lobby art, and optional SOUNDMD/EVAMD INI roots.',
  },
  {
    handle: 'yeungtuzi',
    workedOn:
      'Team script action 51 (play animation), macOS Cmd+Q pause-menu safeguard, safe TMP variant clamping on load, and aarch64 Linux build documentation.',
  },
  {
    handle: 'wulusai2333',
    workedOn:
      'Alt+T relation team colours, [General] AIMassTeamPhase= mass-skirmish pacing, concurrent Lightning Storms cap, and dead-aircraft dock-handshake fix.',
  },
  {
    handle: 'deftdawg',
    workedOn:
      'Mouse-wheel cameo queue/cancel, bridge middle-span collapse, Chronoshift map-edge clamping, and ZoneGrid movement-class preservation across save loads & ice updates.',
    active: true,
  },
  {
    handle: 'jamesulip',
    workedOn:
      'VERA application icon (vera_icon.png) & Options icon choice, browser launcher redesign with remembered game folder, and debug 1×–10× offline skirmish speed.',
  },
  {
    handle: 'munument1',
    workedOn: 'Korean (ko) game language pack, movie subtitles, and Korean README translation.',
  },
  {
    handle: 'hsyysy',
    workedOn: 'Linux X11 volume-key audio fix, fullscreen startup splash centering, and fast-profile build warning cleanup.',
  },
  {
    handle: 'himhp',
    workedOn: 'Native lockstep opcodes (0x0D/0x01/0x02) and Firestorm Wall Building On/Off Line gate.',
  },
  {
    handle: 'hamad-saif',
    workedOn: 'Rebindable camera scroll keys in Keyboard UI and skirmish group-order queue-limit fix.',
  },
  {
    handle: 'ToyosatomiminoMiko',
    workedOn: 'NPatch superweapon action names and NPExt ext173 AI parallel queue switch.',
  },
  {
    handle: 'AIRsLight',
    workedOn: 'Android JNI local-reference hygiene and Exit Game GameTextInput crash fix.',
  },
  {
    handle: 'Fisheatingcats',
    workedOn: 'Original RA2 skirmish Random-country AI fix.',
    active: true,
  },
  {
    handle: 'icdada',
    workedOn: 'Feature-gated AI visit, state-hash & cell-arrival performance profiling splits.',
    active: true,
  },
  {
    handle: 'luckyvermeil',
    workedOn: 'Touchscreen input (one-finger tap/select and two-finger pan).',
  },
  {
    handle: 'adamanteye',
    workedOn: 'Optional right-click orders setting in VERA Options.',
  },
  {
    handle: 'noobtech777',
    workedOn: 'Jumpjet touchdown crash fix when triggers change unit ownership.',
  },
  {
    handle: 'wenrui1245',
    workedOn: 'Observer House whole-map visibility while computer players keep battling.',
  },
  {
    handle: 'SITUVNgcd',
    workedOn: 'Offline and network player-limit documentation.',
  },
  {
    handle: 'liaowake',
    workedOn: 'Android ARM64 GitHub Actions build workflow.',
  },
  {
    handle: 'xmanter',
    workedOn: 'Black Eagle orders over shrouded water and map-edge navigation updates.',
  },
  {
    handle: 'Diauo',
    workedOn: 'C&C Generals-style Guard Zone for units, factories, and support buildings.',
  },
  {
    handle: 'tyrad',
    workedOn: 'Tesla Tank bolt rendering crash fix.',
  },
  {
    handle: 'Marukon',
    workedOn: 'Native Android touch HUD port.',
  },
  {
    handle: 'leosnake2208',
    workedOn: 'Random-map URBAN town filter (excluding placeholder cube CALA01).',
  },
  {
    handle: 'zhonglijiezhao',
    workedOn: 'Community contributor.',
    active: true,
  },
];

export const UPSTREAM_EXTENSIONS: readonly UpstreamGroup[] = [
  {
    id: 'ares',
    name: 'Ares',
    notice: 'This product includes software developed by the Ares Contributors.',
    license: 'Ares License (LICENSES/Ares.txt)',
    description:
      'Created by pd in 2007 and maintained by The Ares Contributors. VERA20K translates and reimplements supported Ares 3.0 behavior independently in Rust without loading or redistributing Ares.dll.',
    roles: [
      { label: 'Current Developer', names: ['AlexB'] },
      { label: 'Past Developers', names: ['pd (Creator)', 'DCoder', 'Renegade', 'Electro', 'Marshall', 'Graion Dilach'] },
      { label: 'Contributors', names: ['Gluk-v48', 'Marshall', 'A Mystery Guest'] },
      {
        label: 'Collaborators',
        names: [
          'Nighthawk',
          'Steel Mirage',
          'Graion Dilach',
          'Speeder',
          'Starkku',
          'Project z Zomboid',
          'Kik0u',
        ],
      },
    ],
  },
  {
    id: 'phobos',
    name: 'Phobos',
    notice: 'This product includes software developed by the Phobos Developers.',
    license: 'GPLv3',
    description:
      'Founded by Belonit (Gluk-v48) and Kerbiter (Metadorius) in 2020. Ported chains include shields, custom radiation, ore spawners, digital display, placement preview, AttachEffect, critical hits, building queues, and AI controls.',
    roles: [
      {
        label: 'Maintainers',
        names: ['Kerbiter (Lead)', 'Starkku (Co-Lead)', 'CrimRecya', 'ZivDero', 'Ollerus', 'NetsuNegi', 'TaranDahl', 'Noble_Fish'],
      },
      {
        label: 'Triage & Former Maintainers',
        names: ['FlyStar', 'Fryone', 'Belonit (Gluk-v48)', 'Uranusian', 'secsome', 'Otamaa', 'FS-21', 'Morton', 'Trsdy'],
      },
      {
        label: 'Ported Feature Authors',
        names: ['ststl', 'NaotoYuuki', 'Saigyouji', 'JunJacobYoung', 'Flactine', 'AutoGavy'],
      },
    ],
  },
  {
    id: 'kratos',
    name: 'Kratos PP & DynamicPatcher',
    notice: 'This product includes software developed by the Kratos Authors.',
    license: 'LGPLv3 (LICENSES/KratosPP.txt)',
    description:
      'C++ port of DPKratos built atop DynamicPatcher. Ported features include CrawlingFLH, ShowMeTheMoney, AAOnly, NoMoneyNoTalk, and Wreck.',
    roles: [
      { label: 'Creator & Developer', names: ['双杀步枪 (ChrisLv_CN)'] },
      { label: 'Design & Testing', names: ['艾木魁 (M.Kenosis)', '冲冲冲14782'] },
      { label: 'DynamicPatcher', names: ['Xkein'] },
    ],
  },
  {
    id: 'npatch',
    name: 'NPatch / NPExt / NPSE',
    description:
      'RockPatch-based Yuri’s Revenge extension family documented and reimplemented in Rust without modifying or distributing gamemd.exe or NPatch binaries.',
    roles: [
      { label: 'NPatch Creator', names: ['CnCVK (VK)'] },
      { label: 'NPatch Extended (NPExt)', names: ['LH_Mouse'] },
      { label: 'NPSE 2.0 Manual & Changelog', names: ['lydjjlyd'] },
      { label: 'NPSE 2.0 Testers', names: ['我爱二次元', '蓝天白云fd', '好人先昇', '行少', '凌敏SHOS'] },
    ],
  },
];

export const LAUNCHER_MEDIA_CREDITS: readonly MediaCredit[] = [
  {
    title: 'Claimed by the Void',
    author: 'vitalezzz',
    detail: 'Main menu orbital soundtrack (OpenGameArt)',
    license: 'CC0 1.0',
  },
  {
    title: 'Target Position',
    author: 'Alexandr Zhelanov',
    detail: 'Main menu orbital soundtrack (OpenGameArt)',
    license: 'CC BY 3.0',
  },
  {
    title: 'Circuits & Anemo',
    author: 'Alexander Nakarada',
    detail: 'Bonus industrial/metal soundtrack (creatorchords.com)',
    license: 'CC BY 4.0',
  },
  {
    title: 'Interface Sounds',
    author: 'Kenney',
    detail: 'UI interaction tick sound (kenney.nl)',
    license: 'CC0 1.0',
  },
  {
    title: '8K Earth & 4K Cloud Textures',
    author: 'Solar System Scope / NASA Visible Earth',
    detail: 'Real-time WebGL2 spinning Planet Earth backdrop',
    license: 'CC BY 4.0',
  },
  {
    title: 'Country & Faction Vector Flags',
    author: 'Panayiotis Lipiridis (flag-icons)',
    detail: 'Inline SVG national flags',
    license: 'MIT',
  },
  {
    title: 'Open-Source Technology Stack',
    author: 'Rust · wgpu · Tauri v2 · Vite · Tailwind CSS · TypeScript · serde',
    detail: 'Engine, renderer, and cross-platform native desktop launcher',
    license: 'MIT / Apache-2.0',
  },
];

export const COMMUNITY_THANKS: readonly CommunityCredit[] = [
  {
    name: 'OpenRA · XCC Mixer · ModEnc Wiki · Project Perfect Mod',
    detail: 'Decades of Command & Conquer format research, modding guides, and open-source inspiration.',
  },
  {
    name: 'World-Altering Editor · Final Alert · YRpp · EA GPL C&C/RA Release',
    detail: 'Foundational community tools and reference resources.',
  },
  {
    name: 'YR Map Editor (996666925) · THAI RA2 LOVERS · FA2sp HDM Edition (handama)',
    detail: 'Community map editors compatible with VERA20K.',
  },
  {
    name: 'Command & Conquer Vietnam · HaoJun0823 · Bilibili Community Creators',
    detail: 'Showcases, tutorials, and gameplay-convenience inspiration.',
  },
];

export const ALL_VERA_CONTRIBUTORS: readonly ContributorCredit[] = [
  ...CORE_CONTRIBUTORS,
  ...COMMUNITY_CONTRIBUTORS,
  PROJECT_LEAD,
];
