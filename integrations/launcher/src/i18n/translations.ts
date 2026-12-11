export type UiLang = 'zh-CN' | 'en' | 'de' | 'th' | 'vi';

export const DEFAULT_UI_LANG: UiLang = 'zh-CN';

export const UI_LANG_OPTIONS: ReadonlyArray<{
  code: UiLang;
  shortLabel: string;
  nativeLabel: string;
}> = [
  { code: 'zh-CN', shortLabel: '中文', nativeLabel: '简体中文' },
  { code: 'en', shortLabel: 'EN', nativeLabel: 'English' },
  { code: 'de', shortLabel: 'DE', nativeLabel: 'Deutsch' },
  { code: 'th', shortLabel: 'ไทย', nativeLabel: 'ไทย' },
  { code: 'vi', shortLabel: 'VI', nativeLabel: 'Tiếng Việt' },
];

export function normalizeUiLang(raw: string | null | undefined): UiLang | null {
  const s = (raw || '').trim().toLowerCase().replace(/_/g, '-');
  if (s === 'en' || s.startsWith('en-')) return 'en';
  if (s === 'de' || s.startsWith('de-')) return 'de';
  if (s === 'zh' || s === 'zh-cn' || s.startsWith('zh-')) return 'zh-CN';
  if (s === 'th' || s.startsWith('th-')) return 'th';
  if (s === 'vi' || s.startsWith('vi-')) return 'vi';
  return null;
}

export function pickLang<T>(lang: UiLang, en: T, zh: T, de: T, th?: T, vi?: T): T {
  if (lang === 'zh-CN') return zh;
  if (lang === 'de') return de;
  if (lang === 'th') return th !== undefined ? th : en;
  if (lang === 'vi') return vi !== undefined ? vi : en;
  return en;
}

export interface Translations {
  langButton: string;
  orbitHint: string;
  orbitView: string;
  showUi: string;
  online: string;
  euRelay: string;
  officialPin: string;
  nav: {
    campaign: string;
    skirmish: string;
    multiplayer: string;
    custom: string;
    library: string;
    replays: string;
  };
  subNav: {
    lobbies: string;
    quickmatch: string;
    watch: string;
    leaderboard: string;
    profile: string;
    activeRoom: string;
    maps: string;
    badges: string;
    mods: string;
    replays: string;
    campaign: string;
    skirmish: string;
  };
  openLobbies: {
    title: string;
    subtitle: string;
    hideFull: string;
    hideLocked: string;
    filterPlaceholder: string;
    allLobbies: string;
    openRooms: string;
    rankedOnly: string;
    watchLive: string;
    runningQueue: string;
    colMap: string;
    colLobby: string;
    colHost: string;
    colPing: string;
    noMatch: string;
    tabMap: string;
    tabRules: string;
    playersWord: string;
    rankedS4: string;
    officialRuleset: string;
    protocolPin: string;
    spawnsOn: string;
    spawnsOff: string;
    lobbyHeading: string;
    openSlot: string;
    returnToLobby: string;
    joinLobby: string;
    requiresMod: string;
    watchStream: string;
    leaveQueue: string;
    queueForMatch: string;
    createLobby: string;
    spectate: string;
    kbdHint: string;
    badgeLive: string;
    badgeQueued: string;
    badgeSeated: string;
  };
  room: {
    visitLobbies: string;
    teams2: string;
    teams3: string;
    teams4: string;
    ffa: string;
    maxN: (n: number) => string;
    balanceOs: string;
    teamStarts: string;
    teamColors: string;
    avgOs: string;
    joinTeam: (title: string) => string;
    openSlot: string;
    takeSeat: string;
    hostBadge: string;
    autoStart: string;
    spectators: string;
    none: string;
    moveToSpec: string;
    takeOpenSeat: string;
    startsHint: string;
    changeMap: string;
    matchOptions: string;
    allVerified: (n: number) => string;
    gameSpeed: string;
    credits: string;
    optShortGame: string;
    optSuperweapons: string;
    optMcvRepacks: string;
    optNoHarv: string;
    optExtraUpgradeCrates: string;
    upgradeCrateLimit: string;
    upgradeCrateLimitOff: string;
    optTerrainDeform: string;
    optBuildingQueue: string;
    startMatch: string;
    leaveLobby: string;
    relayReady: string;
    teamTitle: (n: number) => string;
    tabOptions: string;
    tabRules: string;
    bansHeading: string;
    banNoYuri: string;
    banNoFrance: string;
    banNoSpy: string;
    banNoStolenTech: string;
    hostRulesHeading: string;
    superweaponLimit: string;
    swLimitOff: string;
    allowSpectators: string;
    watchingLabel: string;
    watchLive: string;
    watchDelayed: string;
    watchOff: string;
    joinQueue: string;
    leaveQueue: string;
    queueLabel: string;
    kick: string;
    kickBan5m: string;
    sharedBases: string;
    tooManyStarts: (needed: number, mapCap: number) => string;
  };
  quickMatch: {
    title: string;
    subtitle: string;
    seasonBadge: string;
    osHeading: string;
    osDesc: string;
    yourOs: string;
    preferredCountry: string;
    preferredColor: string;
    change: string;
    searching: (pool: number | null) => string;
    cancel: string;
    simulateFound: string;
    findMatch: string;
    poolTitle: string;
    poolMaps: string;
    installCheck: string;
    inQueue: string;
    searchingCount: (n: number) => string;
    streamDelay: string;
    delayRanked: string;
  };
  watch: {
    title: string;
    subtitle: string;
    live0s: string;
    delay2m: string;
    watchersWord: string;
    watchBtn: string;
  };
  leaderboard: {
    title: string;
    subtitle: string;
    searchPlaceholder: string;
    trend: string;
    colRank: string;
    colCommander: string;
    colOs: string;
    colWl: string;
    colWinPct: string;
  };
  library: {
    mapsTitle: string;
    mapsSubtitle: string;
    mapsSearch: string;
    useInRoom: string;
    download: string;
    modsTitle: string;
    modsSubtitle: string;
    activeBadge: string;
    activeBtn: string;
    selectBtn: string;
    probeOutputTitle: string;
    rerunProbe: string;
    probeLiveTag: string;
    probeDemoTag: string;
  };
  replays: {
    title: string;
    subtitle: string;
    watchBtn: string;
    victory: string;
    defeat: string;
  };
  campaign: {
    title: string;
    subtitle: string;
    alliedTag: string;
    alliedTitle: string;
    alliedDesc: string;
    alliedBtn: string;
    sovietTag: string;
    sovietTitle: string;
    sovietDesc: string;
    sovietBtn: string;
  };
  skirmish: {
    title: string;
    subtitle: string;
    cardTitle: string;
    cardDesc: string;
    launchDirectBtn: string;
    launchSkirmishBtn: string;
    goLobbiesBtn: string;
  };
  chat: {
    lobbyTab: string;
    roomTab: string;
    prefixLobby: string;
    prefixRoom: string;
    placeholder: string;
    transLabel: (lang: string) => string;
    onlineCommanders: string;
    filterCommanders: string;
    seatedPrefix: string;
    returnLink: string;
  };
  settings: {
    title: string;
    guestSession: string;
    signIn: string;
    guestMode: string;
    veraBinLabel: string;
    ra2DirLabel: string;
    browse: string;
    autoDetect: string;
    engineStatusReady: string;
    engineStatusMissing: string;
    launchDirect: string;
    done: string;
  };
  modals: {
    createTitle: string;
    lobbyName: string;
    mode: string;
    maxPlayers: string;
    watching: string;
    passwordOpt: string;
    publicPlaceholder: string;
    rankedCheck: string;
    cancel: string;
    createBtn: string;
    chooseMapTitle: string;
    shareCode: string;
    randomMapBtn: string;
    close: string;
    cmdPlaceholder: string;
  };
  countries: Record<string, string>;
  colors: Record<string, string>;
  badges: Record<string, string>;
  theaters: Record<string, string>;
  gameModes: Record<number, string>;
  engineUi: {
    runningLabel: (pid: number) => string;
    stopBtn: string;
    difficulty: string;
    diffEasy: string;
    diffNormal: string;
    diffBrutal: string;
    missionBriefing: string;
    launchMissionBtn: string;
    noProbeCampaignHint: string;
    seatsHeading: string;
    addAiBtn: string;
    humanTag: string;
    aiTag: string;
    gameModeLabel: string;
    unitsLabel: string;
    techLabel: string;
    optBases: string;
    optCrates: string;
    optBridgeDestroy: string;
    optBuildOffAlly: string;
    optFogOfWar: string;
    optMultiEngineer: string;
    optHarvesterTruce: string;
    optAlliesAllowed: string;
    favoritesOnly: string;
    needAiToLaunch: string;
    selectMapHeading: string;
    filterLocalMaps: string;
    browseMapBtn: string;
    generateMapBtn: string;
    noMapSelected: string;
    noLocalMapsFound: string;
    sourceGenerated: string;
    sourceVeraMaps: string;
    sourceRetail: string;
    sourceCustom: string;
    randomMapTitle: string;
    tabOptions: string;
    tabShareCode: string;
    seedLabel: string;
    playersLabel: string;
    sizeLabel: string;
    mapTypeLabel: string;
    theaterLabel: string;
    fairStartsLabel: string;
    generateActionBtn: string;
    generatingBtn: string;
    stockYrName: string;
    stockYrDesc: string;
    modsUnavailable: string;
    rulesBreakdownTitle: string;
    retailStatus: string;
    changedStatus: string;
    rawProbeToggle: string;
    localMapsTab: string;
    featuredMapsTab: string;
    playInSkirmish: string;
    refreshBtn: string;
    openReplayFileBtn: string;
    playableBadge: string;
    diagnosticBadge: string;
    noReplaysFound: string;
    customMapsDirLabel: string;
    reprobeBtn: string;
    ra2Verified: string;
    ra2Missing: string;
    appBundleTag: string;
    exitDiagTitle: string;
    exitReasonLabel: string;
    exitLogTailLabel: string;
    resultWon: string;
    resultLost: string;
    resultDraw: string;
    resultQuit: string;
    resultFailed: string;
    teamNone: string;
    teamLabel: (n: number) => string;
    hideOnLaunchLabel: string;
    launchingTitle: string;
    launchingSub: string;
    launchingHandoff: string;
    cancelLaunchBtn: string;
    renderingHdPreview: string;
    hdPreviewTag: string;
    expandHdBtn: string;
  };
  onlineUi: {
    signInBtn: string;
    signOutBtn: string;
    playAsGuestBtn: string;
    connectingLabel: string;
    connectedWs: string;
    connectedPoll: string;
    offlineLabel: string;
    serverUrlLabel: string;
    authTitle: string;
    tabSignIn: string;
    tabRegister: string;
    tabForgot: string;
    usernameLabel: string;
    emailLabel: string;
    passwordLabel: string;
    newPasswordLabel: string;
    codeLabel: string;
    rememberLabel: string;
    rememberedBtn: (name: string) => string;
    forgetBtn: string;
    sendCodeBtn: string;
    verifyBtn: string;
    resetBtn: string;
    chatSignInPrompt: string;
    onlineLibraryTab: string;
    loadingCatalog: string;
    installedTag: string;
    downloadingTag: string;
    noLiveRooms: string;
    noWatchMatches: string;
    noActiveSeason: string;
    addBuddy: string;
    removeBuddy: string;
    games24h: (n: number) => string;
  };
  teamTools: {
    quickTeamSetup: string;
    bulkSeatActions: string;
    quickTeamsHeading: string;
    teamStarts: string;
    teamColors: string;
    balanceTeams: string;
    playersVsAi: string;
    aiTeamsN: (n: number) => string;
    freeForAll: string;
    fillEasyAi: string;
    fillNormalAi: string;
    fillHardAi: string;
    fillRandomAi: string;
    add4Ai: string;
    add8Ai: string;
    closeAllOpen: string;
    openClosed: string;
    removeAllAi: string;
    closedSeatsBadge: (n: number) => string;
    refusals: {
      twoTeamsNeeded: string;
      noPlayers: string;
      noAi: string;
      fewAi: (n: number) => string;
      noFreeTeam: string;
      modeNeedsTeams: string;
    };
  };
  maps: Record<string, { name: string; author: string; desc: string }>;
}

export const I18N: Record<UiLang, Translations> = {
  en: {
    langButton: 'EN',
    orbitHint: 'Drag globe to spin · Scroll to zoom · Double-click to reset',
    orbitView: 'Orbit View',
    showUi: 'Show UI',
    online: 'ONLINE',
    euRelay: 'EU RELAY',
    officialPin: 'OFFICIAL PIN ✓',
    nav: {
      campaign: 'CAMPAIGN',
      skirmish: 'SKIRMISH',
      multiplayer: 'MULTIPLAYER',
      custom: 'CUSTOM',
      library: 'COLLECTION',
      replays: 'REPLAYS',
    },
    subNav: {
      lobbies: 'LOBBIES',
      quickmatch: 'QUICK MATCH',
      watch: 'WATCH LIVE (2)',
      leaderboard: 'LEADERBOARD',
      profile: 'PROFILE',
      activeRoom: 'ACTIVE ROOM',
      maps: 'MAPS',
      badges: 'BADGES',
      mods: 'MODS & --PROBE',
      replays: 'RECENT REPLAYS',
      campaign: 'ALLIED & SOVIET CAMPAIGNS',
      skirmish: 'OFFLINE SKIRMISH',
    },
    openLobbies: {
      title: 'OPEN LOBBIES',
      subtitle: 'Browse open VERA20K game lobbies, live relay streams, and active battles',
      hideFull: 'Hide Full',
      hideLocked: 'Hide Locked',
      filterPlaceholder: 'Filter Open Games List (↑↓ to browse)',
      allLobbies: 'All Lobbies',
      openRooms: 'Open Rooms',
      rankedOnly: 'Ranked Only',
      watchLive: 'Watch Live',
      runningQueue: 'Running (Queue)',
      colMap: 'MAP',
      colLobby: 'LOBBY',
      colHost: 'HOST',
      colPing: 'PING',
      noMatch: 'No open lobbies match your filter.',
      tabMap: 'MAP',
      tabRules: 'RULES / MOD',
      playersWord: 'players',
      rankedS4: 'Ranked S4',
      officialRuleset: 'Official YR 1.001 Ruleset',
      protocolPin: 'Protocol v4 verified gameplay pin',
      spawnsOn: 'Spawns: On',
      spawnsOff: 'Spawns: Off',
      lobbyHeading: 'LOBBY',
      openSlot: 'Open Slot',
      returnToLobby: 'RETURN TO LOBBY',
      joinLobby: 'JOIN LOBBY',
      requiresMod: 'REQUIRES MOD',
      watchStream: 'WATCH STREAM',
      leaveQueue: 'LEAVE QUEUE',
      queueForMatch: 'QUEUE FOR MATCH',
      createLobby: 'CREATE LOBBY',
      spectate: 'SPECTATE',
      kbdHint: '↑↓ BROWSE · ENTER JOIN',
      badgeLive: 'LIVE',
      badgeQueued: 'QUEUED',
      badgeSeated: 'SEATED',
    },
    room: {
      visitLobbies: '← Visit Open Lobbies',
      teams2: '2 Teams',
      teams3: '3 Teams',
      teams4: '4 Teams',
      ffa: 'Free For All',
      maxN: (n) => `Max ${n}`,
      balanceOs: '⚖ Balance by OS',
      teamStarts: 'Team Starts',
      teamColors: 'Team Colors',
      avgOs: 'Avg OS',
      joinTeam: (title) => `Join ${title}`,
      openSlot: 'Open Slot',
      takeSeat: 'Take seat',
      hostBadge: 'HOST',
      autoStart: 'Auto',
      spectators: 'Spectators:',
      none: 'None',
      moveToSpec: 'Move to Spectators',
      takeOpenSeat: 'Take Open Seat',
      startsHint: 'Click a pin to assign',
      changeMap: 'Change Map',
      matchOptions: 'Match Options',
      allVerified: (n) => `All ${n} Verified ✓`,
      gameSpeed: 'Game Speed',
      credits: 'Credits',
      optShortGame: 'Short Game',
      optSuperweapons: 'Superweapons',
      optMcvRepacks: 'MCV Repacks',
      optNoHarv: 'No Harv Auto-Attack',
      optExtraUpgradeCrates: 'Extra Upgrade Crates',
      upgradeCrateLimit: 'Upgrade Crate Limit',
      upgradeCrateLimitOff: 'Off',
      optTerrainDeform: 'Terrain Deformation',
      optBuildingQueue: 'Building Queue',
      startMatch: 'START MATCH',
      leaveLobby: 'LEAVE LOBBY',
      relayReady: 'EU-CENTRAL RELAY · 19ms · VERA20K -SPAWN READY',
      teamTitle: (n) => `Team ${n}`,
      tabOptions: 'Options',
      tabRules: 'Bans & Rules',
      bansHeading: 'VERA Room Bans',
      banNoYuri: 'No Yuri',
      banNoFrance: 'No France',
      banNoSpy: 'No Spy',
      banNoStolenTech: 'No Stolen Tech',
      hostRulesHeading: 'VERA Host Rules',
      superweaponLimit: 'SW Limit',
      swLimitOff: 'Off',
      allowSpectators: 'Allow Spectators',
      watchingLabel: 'Watching',
      watchLive: 'Live (0s)',
      watchDelayed: 'Delayed (2m)',
      watchOff: 'Off',
      joinQueue: 'Join Queue',
      leaveQueue: 'Leave Queue',
      queueLabel: 'Queue:',
      kick: 'Kick',
      kickBan5m: 'Kick & Ban (5m)',
      sharedBases: 'Shared bases',
      tooManyStarts: (needed, mapCap) => `Need ${needed} starts (map has ${mapCap})`,
    },
    quickMatch: {
      title: 'RANKED QUICK MATCH',
      subtitle: "Automated 1v1 ranked ladder · Official Yuri's Revenge 1.001 ruleset",
      seasonBadge: 'RANKED · 1v1 LADDER',
      osHeading: 'OpenSkill OS Matchmaking',
      osDesc: 'Pairs within a 60% win-chance window, widening smoothly after 60 seconds.',
      yourOs: 'YOUR OS',
      preferredCountry: 'Preferred Country',
      preferredColor: 'Preferred Color',
      change: 'Change',
      searching: (p) => (p != null ? `Searching Ranked Pool (${p} waiting)…` : 'Searching Ranked Pool…'),
      cancel: 'Cancel',
      simulateFound: 'Simulate Pairing',
      findMatch: 'FIND RANKED MATCH',
      poolTitle: 'OFFICIAL 1v1 MAP POOL',
      poolMaps: 'Tournament Map B · Tour of Egypt · Country Swing',
      installCheck: 'Installation Check',
      inQueue: 'Players in Queue',
      searchingCount: (n) => `${n} searching`,
      streamDelay: 'Spectator Stream Delay',
      delayRanked: '120s (Ranked)',
    },
    watch: {
      title: 'WATCH LIVE MATCHES',
      subtitle: 'Deterministic command streams served directly from VERA20K gameplay relays',
      live0s: '● LIVE 0s',
      delay2m: '● 2m DELAY',
      watchersWord: 'watchers',
      watchBtn: 'WATCH',
    },
    leaderboard: {
      title: 'RANKED LEADERBOARD',
      subtitle: 'Global OpenSkill (OS = μ − σ) standings across Quick Match & ranked team rooms',
      searchPlaceholder: 'Search commander…',
      trend: '13-Game Trend',
      colRank: 'RANK',
      colCommander: 'COMMANDER',
      colOs: 'OS RATING',
      colWl: 'W – L',
      colWinPct: 'WIN %',
    },
    library: {
      mapsTitle: 'ONLINE MAP LIBRARY',
      mapsSubtitle: "SHA-256 verified maps downloaded straight into VERA's Maps folder",
      mapsSearch: 'Search maps or theater…',
      useInRoom: 'Use in Room',
      download: 'Download',
      modsTitle: 'MODS & RULES VERIFICATION',
      modsSubtitle: 'Switch installed mods and inspect live headless vera20k --probe compatibility digests',
      activeBadge: '● ACTIVE',
      activeBtn: 'Active',
      selectBtn: 'Select',
      probeOutputTitle: 'vera20k --probe output',
      rerunProbe: 'Re-run Probe',
      probeLiveTag: 'LIVE ENGINE',
      probeDemoTag: 'SAMPLE OUTPUT',
    },
    replays: {
      title: 'RECENT REPLAYS',
      subtitle: 'Local match recordings with verified INI snapshots — opens in Observer mode',
      watchBtn: 'Watch Replay',
      victory: 'Victory',
      defeat: 'Defeat',
    },
    campaign: {
      title: 'CAMPAIGN',
      subtitle: "Allied & Soviet Yuri's Revenge operations across Earth (launches via vera20k -SPAWN)",
      alliedTag: 'ALLIED FORCES',
      alliedTitle: 'Time Shift & Allied Operations',
      alliedDesc: "Defend Alcatraz, dismantle Yuri's Psychic Dominators, and command Prism & Chrono divisions across the globe.",
      alliedBtn: 'LAUNCH ALLIED CAMPAIGN',
      sovietTag: 'SOVIET UNION',
      sovietTitle: 'Red Revolution & Soviet Operations',
      sovietDesc: "Capture the Time Machine and crush Yuri's legions with Kirov Airships and Apocalypse Tanks worldwide.",
      sovietBtn: 'LAUNCH SOVIET CAMPAIGN',
    },
    skirmish: {
      title: 'OFFLINE SKIRMISH',
      subtitle: 'Up to 120 houses offline against adaptive VERA AI or classic retail AI',
      cardTitle: 'Local Skirmish Battle',
      cardDesc: 'Writes spawn.ini and launches directly via vera20k -SPAWN with custom rules, AI opponents, or full desktop game launch.',
      launchSkirmishBtn: 'START SKIRMISH',
      launchDirectBtn: 'LAUNCH VERA20K DIRECTLY',
      goLobbiesBtn: 'OPEN LOBBIES',
    },
    chat: {
      lobbyTab: 'VERA20K Online',
      roomTab: 'Room Chat',
      prefixLobby: '[Lobby]',
      prefixRoom: '[Room]',
      placeholder: 'Press Enter to chat or / for commands',
      transLabel: (l) => `Trans: ${l}`,
      onlineCommanders: 'Online Commanders',
      filterCommanders: 'Filter commanders…',
      seatedPrefix: 'Seated:',
      returnLink: 'Return →',
    },
    settings: {
      title: 'Account & VERA20k Engine Settings',
      guestSession: 'Guest session',
      signIn: 'Sign In',
      guestMode: 'Guest Mode',
      veraBinLabel: 'VERA20k Executable (vera20k / vera20k.exe)',
      ra2DirLabel: "Retail Yuri's Revenge Folder (ra2_dir)",
      browse: 'Browse…',
      autoDetect: 'Auto-Detect',
      engineStatusReady: 'Engine ready for -SPAWN & --probe ✓',
      engineStatusMissing: 'Set vera20k executable & ra2_dir to launch real matches',
      launchDirect: 'Launch VERA20k',
      done: 'Save & Close',
    },
    modals: {
      createTitle: 'Create Multiplayer Lobby',
      lobbyName: 'Lobby Name',
      mode: 'Mode',
      maxPlayers: 'Max Players',
      watching: 'Watching',
      passwordOpt: 'Password (optional)',
      publicPlaceholder: 'Public',
      rankedCheck: 'Ranked match when teams are balanced',
      cancel: 'Cancel',
      createBtn: 'Create Lobby',
      chooseMapTitle: 'Choose Map',
      shareCode: 'Share code:',
      randomMapBtn: 'Generate Random Map',
      close: 'Close',
      cmdPlaceholder: 'Jump to lobby, view, or command…',
    },
    countries: {
      Random: 'Random',
      America: 'America',
      Korea: 'Korea',
      France: 'France',
      Germany: 'Germany',
      'Great Britain': 'Great Britain',
      Iraq: 'Iraq',
      Libya: 'Libya',
      Cuba: 'Cuba',
      Russia: 'Russia',
      Yuri: 'Yuri',
    },
    colors: {
      Gold: 'Gold',
      Crimson: 'Crimson',
      Azure: 'Azure',
      Emerald: 'Emerald',
      Orange: 'Orange',
      Cyan: 'Cyan',
      Violet: 'Violet',
      Rose: 'Rose',
    },
    badges: {
      'Commander in Chief': 'Commander in Chief',
      'Commander-in-Chief': 'Commander in Chief',
      'Five-Star General': 'Five-Star General',
      General: 'General',
      'Brigadier General': 'Brigadier General',
      Brigadier: 'Brigadier General',
      Colonel: 'Colonel',
      Major: 'Major',
      Lieutenant: 'Lieutenant',
      Sergeant: 'Sergeant',
      Corporal: 'Corporal',
      Private: 'Private',
      AI: 'AI',
    },
    theaters: {
      Snow: 'Snow',
      Urban: 'Urban',
      NewUrban: 'New Urban',
      Desert: 'Desert',
      Lunar: 'Lunar',
      Temperate: 'Temperate',
    },
    gameModes: {
      1: 'Battle',
      2: 'Free For All',
      3: 'Cooperative',
      4: 'Unholy Alliance',
      5: 'Megawealth',
      6: 'Duel',
      7: 'Meat Grinder',
      8: 'Naval War',
      9: 'Team Game',
    },
    engineUi: {
      runningLabel: (pid) => `VERA20k Running · PID ${pid}`,
      stopBtn: 'Stop',
      difficulty: 'Difficulty',
      diffEasy: 'Easy',
      diffNormal: 'Normal',
      diffBrutal: 'Brutal',
      missionBriefing: 'MISSION BRIEFING',
      launchMissionBtn: 'LAUNCH MISSION',
      noProbeCampaignHint: 'Run --probe in Settings to load all missions and briefings from your retail files.',
      seatsHeading: 'COMMANDERS & AI SEATS',
      addAiBtn: '+ Add AI',
      humanTag: 'YOU',
      aiTag: 'AI',
      gameModeLabel: 'Mode',
      unitsLabel: 'Units',
      techLabel: 'Tech',
      optBases: 'Bases',
      optCrates: 'Crates',
      optBridgeDestroy: 'Destructible Bridges',
      optBuildOffAlly: 'Build Off Ally',
      optFogOfWar: 'Fog of War',
      optMultiEngineer: 'Multi-Engineer',
      optHarvesterTruce: 'Harvester Truce',
      optAlliesAllowed: 'Allow Allies',
      favoritesOnly: 'Favorites',
      needAiToLaunch: 'Add at least one AI opponent before launching Skirmish.',
      selectMapHeading: 'SKIRMISH MAP',
      filterLocalMaps: 'Filter local maps…',
      browseMapBtn: 'Browse .map…',
      generateMapBtn: 'Generate Random Map',
      noMapSelected: 'Select or generate a local map to launch Skirmish.',
      noLocalMapsFound: 'No local .map/.yrm files found yet. Generate a random map or browse for a file.',
      sourceGenerated: 'Generated',
      sourceVeraMaps: 'VERA Maps',
      sourceRetail: 'Retail',
      sourceCustom: 'Custom',
      randomMapTitle: 'Generate Random Map',
      tabOptions: 'Generator Options',
      tabShareCode: 'VR1 Share Code',
      seedLabel: 'Seed (0–65535)',
      playersLabel: 'Players',
      sizeLabel: 'Map Size',
      mapTypeLabel: 'Terrain Type',
      theaterLabel: 'Theater',
      fairStartsLabel: 'Fair Starts',
      generateActionBtn: 'Generate Map',
      generatingBtn: 'Generating…',
      stockYrName: "Stock Yuri's Revenge (No Mod)",
      stockYrDesc: 'Unmodified retail rulesmd.ini / artmd.ini — required for official ranked lobbies.',
      modsUnavailable: 'Mods folder is currently unavailable (missing or unmounted drive):',
      rulesBreakdownTitle: 'RULES PARTS VERIFICATION',
      retailStatus: 'Retail',
      changedStatus: 'Changed',
      rawProbeToggle: 'Raw --probe JSON',
      localMapsTab: 'Local Maps',
      featuredMapsTab: 'Featured',
      playInSkirmish: 'Play in Skirmish',
      refreshBtn: 'Refresh',
      openReplayFileBtn: 'Open Replay…',
      playableBadge: 'Playable',
      diagnosticBadge: 'Diagnostic Only',
      noReplaysFound: 'No local VERA20k replays found in your replays folder yet.',
      customMapsDirLabel: 'Custom Maps Folder (optional)',
      reprobeBtn: 'Re-Probe',
      ra2Verified: 'ra2md.mix verified ✓',
      ra2Missing: 'ra2md.mix not found',
      appBundleTag: 'macOS App Bundle',
      exitDiagTitle: 'VERA20k Launch Diagnostics',
      exitReasonLabel: 'Reported Reason',
      exitLogTailLabel: 'Recent Engine Log',
      resultWon: 'Victory',
      resultLost: 'Defeat',
      resultDraw: 'Draw',
      resultQuit: 'Exited',
      resultFailed: 'Launch Failed',
      teamNone: 'No Team',
      teamLabel: (n) => `Team ${String.fromCharCode(65 + n)}`,
      hideOnLaunchLabel: 'Hide launcher window while VERA20k runs',
      launchingTitle: 'LAUNCHING VERA20K',
      launchingSub: 'Loading game assets and switching to VERA20k window…',
      launchingHandoff: 'Handing off focus to VERA20k…',
      cancelLaunchBtn: 'Cancel Launch',
      renderingHdPreview: 'Rendering HD preview…',
      hdPreviewTag: 'HD ENGINE PREVIEW',
      expandHdBtn: 'HD Zoom',
    },
    onlineUi: {
      signInBtn: 'Sign In',
      signOutBtn: 'Sign Out',
      playAsGuestBtn: 'Play as Guest',
      connectingLabel: 'Connecting…',
      connectedWs: 'LIVE WS',
      connectedPoll: 'LIVE POLL',
      offlineLabel: 'OFFLINE',
      serverUrlLabel: 'VERA 20000 Online Lobby URL (Cloudflare)',
      authTitle: 'VERA 20000 Online — Cloudflare Lobby v4',
      tabSignIn: 'Sign In',
      tabRegister: 'Create Account',
      tabForgot: 'Recover',
      usernameLabel: 'Commander Name',
      emailLabel: 'Email Address',
      passwordLabel: 'Password',
      newPasswordLabel: 'New Password',
      codeLabel: '6-Digit Verification Code',
      rememberLabel: 'Remember sign-in on this computer',
      rememberedBtn: (name) => `Continue as ${name}`,
      forgetBtn: 'Forget',
      sendCodeBtn: 'Send Code',
      verifyBtn: 'Verify & Create',
      resetBtn: 'Reset Password',
      chatSignInPrompt: 'Sign in to VERA 20000 Online (lobby.vera20k.org) to join live global chat.',
      onlineLibraryTab: 'Online Library',
      loadingCatalog: 'Loading online map catalog from lobby.vera20k.org…',
      installedTag: 'Installed ✓',
      downloadingTag: 'Downloading…',
      noLiveRooms: 'No open rooms on your VERA20k build right now.',
      noWatchMatches: 'No public watchable matches are currently in play.',
      noActiveSeason: 'No ranked season is currently running on lobby.vera20k.org.',
      addBuddy: 'Add Buddy',
      removeBuddy: 'Remove Buddy',
      games24h: (n) => `${n} games / 24h`,
    },
    teamTools: {
      quickTeamSetup: 'Quick Team Setup',
      bulkSeatActions: 'Bulk Seat Actions',
      quickTeamsHeading: 'Quick Teams',
      teamStarts: 'Team Starts',
      teamColors: 'Team Colors',
      balanceTeams: 'Balance Teams',
      playersVsAi: 'Players vs AI',
      aiTeamsN: (n) => `${n} AI Teams`,
      freeForAll: 'Free-for-All',
      fillEasyAi: 'Fill with Easy AI',
      fillNormalAi: 'Fill with Normal AI',
      fillHardAi: 'Fill with Brutal AI',
      fillRandomAi: 'Fill with Random AI',
      add4Ai: '+4 AI (Auto Start)',
      add8Ai: '+8 AI (Auto Start)',
      closeAllOpen: 'Close All Open Seats',
      openClosed: 'Open Closed Seats',
      removeAllAi: 'Remove All AI',
      closedSeatsBadge: (n) => `${n} closed`,
      refusals: {
        twoTeamsNeeded: 'needs 2+ teams',
        noPlayers: 'no players',
        noAi: 'no AI',
        fewAi: (n) => `needs ${n}+ AI`,
        noFreeTeam: 'not enough teams',
        modeNeedsTeams: 'mode requires teams',
      },
    },
    maps: {
      heck: {
        name: 'Heck Freezes Over',
        author: 'Westwood · Official YR',
        desc: 'Symmetrical 8-player alpine frozen basin separated by icy choke ridges and rich central gem pockets. Premier 4v4 battleground.',
      },
      bayofpigs: {
        name: 'Bay of Pigs',
        author: 'Westwood · Official YR',
        desc: 'Twilight coastal harbor split by steel suspension bridges and deep naval channels. Control the docks and central oil derricks.',
      },
      tourofegypt: {
        name: 'Tour of Egypt',
        author: 'Westwood · Official YR',
        desc: 'Sun-scorched canyon plateaus flanking a central oasis and crystal ore valleys. Fast tank pushes and tight flank timings.',
      },
      tourneyb: {
        name: 'Official Tournament Map B',
        author: 'VERA20k Ladder Pool',
        desc: 'Balanced 1v1 tournament battleground with symmetrical oil derricks, clean expansion routes, and coastal harassment lanes.',
      },
      arctic30: {
        name: 'Arctic Circle 30',
        author: 'VERA20k Community',
        desc: "Colossal 30-commander ring around an ice-locked sea with 16 frozen land bridges. Built for VERA20k's 20,000-unit engine.",
      },
      survival5: {
        name: 'Survival Fortress 5.0',
        author: 'FlyingZ · Library',
        desc: 'Defend the central citadel against relentless waves of Brutal VERA AI armored divisions, Kirov armadas, and superweapons.',
      },
      countryswing: {
        name: 'Country Swing',
        author: 'Westwood · Official YR',
        desc: 'Fast-paced 4-player classic featuring contested mid-map gem fields and rapid armored flanking across open terrain.',
      },
      southpacific: {
        name: 'South Pacific',
        author: 'Westwood · Official YR',
        desc: 'Six-commander island archipelago blending amphibious assaults, aircraft carriers, and resource-rich atolls.',
      },
    },
  },

  de: {
    langButton: 'DE',
    orbitHint: 'Globus ziehen zum Drehen · Scrollen zum Zoomen · Doppelklick zum Zurücksetzen',
    orbitView: 'Orbit-Ansicht',
    showUi: 'UI anzeigen',
    online: 'ONLINE',
    euRelay: 'EU-RELAY',
    officialPin: 'OFFIZIELLE PRÜFUNG ✓',
    nav: {
      campaign: 'KAMPAGNE',
      skirmish: 'GEFECHT',
      multiplayer: 'MEHRSPIELER',
      custom: 'EIGENE SPIELE',
      library: 'SAMMLUNG',
      replays: 'REPLAYS',
    },
    subNav: {
      lobbies: 'LOBBYS',
      quickmatch: 'SCHNELLES SPIEL',
      watch: 'LIVE ZUSCHAUEN (2)',
      leaderboard: 'RANGLISTE',
      profile: 'PROFIL',
      activeRoom: 'AKTIVER RAUM',
      maps: 'KARTEN',
      badges: 'ABZEICHEN',
      mods: 'MODS & --PROBE',
      replays: 'LETZTE REPLAYS',
      campaign: 'ALLIIERTE & SOWJET-KAMPAGNEN',
      skirmish: 'OFFLINE-GEFECHT',
    },
    openLobbies: {
      title: 'OFFENE LOBBYS',
      subtitle: 'Durchsuche offene VERA20K-Spielräume, Live-Relay-Streams und laufende Gefechte',
      hideFull: 'Volle ausblenden',
      hideLocked: 'Gesperrte ausblenden',
      filterPlaceholder: 'Offene Spiele filtern (↑↓ zum Navigieren)',
      allLobbies: 'Alle Lobbys',
      openRooms: 'Offene Räume',
      rankedOnly: 'Nur Rangliste',
      watchLive: 'Live zuschauen',
      runningQueue: 'Laufend (Warteschlange)',
      colMap: 'KARTE',
      colLobby: 'LOBBY',
      colHost: 'HOST',
      colPing: 'PING',
      noMatch: 'Keine offenen Lobbys entsprechen deinem Filter.',
      tabMap: 'KARTE',
      tabRules: 'REGELN / MOD',
      playersWord: 'Spieler',
      rankedS4: 'Rangliste S4',
      officialRuleset: 'Offizielles YR-1.001-Regelwerk',
      protocolPin: 'Protokoll v4 — verifizierte Spielregeln',
      spawnsOn: 'Startpunkte: Ein',
      spawnsOff: 'Startpunkte: Aus',
      lobbyHeading: 'LOBBY',
      openSlot: 'Freier Platz',
      returnToLobby: 'ZURÜCK ZUR LOBBY',
      joinLobby: 'LOBBY BEITRETEN',
      requiresMod: 'MOD ERFORDERLICH',
      watchStream: 'STREAM ANSEHEN',
      leaveQueue: 'WARTESCHLANGE VERLASSEN',
      queueForMatch: 'IN WARTESCHLANGE',
      createLobby: 'LOBBY ERSTELLEN',
      spectate: 'ZUSCHAUEN',
      kbdHint: '↑↓ NAVIGIEREN · ENTER BEITRETEN',
      badgeLive: 'LIVE',
      badgeQueued: 'WARTEND',
      badgeSeated: 'BEIGETRETEN',
    },
    room: {
      visitLobbies: '← Offene Lobbys durchsuchen',
      teams2: '2 Teams',
      teams3: '3 Teams',
      teams4: '4 Teams',
      ffa: 'Jeder gegen jeden',
      maxN: (n) => `Max. ${n}`,
      balanceOs: '⚖ Nach OS ausgleichen',
      teamStarts: 'Team-Startpunkte',
      teamColors: 'Team-Farben',
      avgOs: 'Ø OS',
      joinTeam: (title) => `${title} beitreten`,
      openSlot: 'Freier Platz',
      takeSeat: 'Platz nehmen',
      hostBadge: 'HOST',
      autoStart: 'Auto',
      spectators: 'Zuschauer:',
      none: 'Keine',
      moveToSpec: 'Zu Zuschauern wechseln',
      takeOpenSeat: 'Freien Platz wählen',
      startsHint: 'Pin anklicken zum Zuweisen',
      changeMap: 'Karte wechseln',
      matchOptions: 'Spieloptionen',
      allVerified: (n) => `Alle ${n} verifiziert ✓`,
      gameSpeed: 'Spielgeschwindigkeit',
      credits: 'Startguthaben',
      optShortGame: 'Kurzspiel',
      optSuperweapons: 'Superwaffen',
      optMcvRepacks: 'MBF neu einpacken',
      optNoHarv: 'Sammler nicht autom. angreifen',
      optExtraUpgradeCrates: 'Zusätzliche Upgrade-Kisten',
      upgradeCrateLimit: 'Upgrade-Kisten-Limit',
      upgradeCrateLimitOff: 'Aus',
      optTerrainDeform: 'Terrainverformung',
      optBuildingQueue: 'Bauschleife',
      startMatch: 'MATCH STARTEN',
      leaveLobby: 'LOBBY VERLASSEN',
      relayReady: 'EU-CENTRAL RELAY · 19ms · VERA20K -SPAWN BEREIT',
      teamTitle: (n) => `Team ${n}`,
      tabOptions: 'Optionen',
      tabRules: 'Banns & Regeln',
      bansHeading: 'VERA-Raum-Banns',
      banNoYuri: 'Kein Yuri',
      banNoFrance: 'Kein Frankreich',
      banNoSpy: 'Kein Spion',
      banNoStolenTech: 'Keine gestohlene Tech',
      hostRulesHeading: 'VERA-Host-Regeln',
      superweaponLimit: 'SW-Limit',
      swLimitOff: 'Aus',
      allowSpectators: 'Zuschauer erlauben',
      watchingLabel: 'Live-Übertragung',
      watchLive: 'Live (0s)',
      watchDelayed: 'Verzögert (2m)',
      watchOff: 'Aus',
      joinQueue: 'Warteschlange beitreten',
      leaveQueue: 'Warteschlange verlassen',
      queueLabel: 'Warteschlange:',
      kick: 'Rauswerfen',
      kickBan5m: 'Rauswerfen & Bannen (5m)',
      sharedBases: 'Geteilte Basen',
      tooManyStarts: (needed, mapCap) => `${needed} Startpunkte benötigt (Karte hat ${mapCap})`,
    },
    quickMatch: {
      title: 'RANGLISTEN-SCHNELLSPIEL',
      subtitle: 'Automatische 1v1-Rangliste · Offizielles Yuris-Rache-1.001-Regelwerk',
      seasonBadge: 'RANGLISTE · 1v1',
      osHeading: 'OpenSkill-OS-Matchmaking',
      osDesc: 'Sucht Gegner im 60-%-Siegeschancen-Fenster und erweitert die Suche nach 60 Sekunden.',
      yourOs: 'DEIN OS',
      preferredCountry: 'Bevorzugte Fraktion',
      preferredColor: 'Bevorzugte Farbe',
      change: 'Ändern',
      searching: (p) => (p != null ? `Suche im Ranglisten-Pool (${p} wartend)…` : 'Suche im Ranglisten-Pool…'),
      cancel: 'Abbrechen',
      simulateFound: 'Paarung simulieren',
      findMatch: 'RANGLISTEN-MATCH SUCHEN',
      poolTitle: 'OFFIZIELLER 1v1-KARTENPOOL',
      poolMaps: 'Tournament Map B · Tour of Egypt · Country Swing',
      installCheck: 'Installationsprüfung',
      inQueue: 'Spieler in Warteschlange',
      searchingCount: (n) => `${n} suchen`,
      streamDelay: 'Zuschauer-Stream-Verzögerung',
      delayRanked: '120s (Rangliste)',
    },
    watch: {
      title: 'LIVE-MATCHES ANSEHEN',
      subtitle: 'Deterministische Befehls-Streams direkt über VERA20K-Spielrelays',
      live0s: '● LIVE 0s',
      delay2m: '● 2m VERZÖGERT',
      watchersWord: 'Zuschauer',
      watchBtn: 'ZUSCHAUEN',
    },
    leaderboard: {
      title: 'RANGLISTE',
      subtitle: 'Globale OpenSkill-Wertung (OS = μ − σ) für Schnelles Spiel & Ranglisten-Teamräume',
      searchPlaceholder: 'Kommandant suchen…',
      trend: '13-Spiele-Trend',
      colRank: 'RANG',
      colCommander: 'KOMMANDANT',
      colOs: 'OS-WERTUNG',
      colWl: 'S – N',
      colWinPct: 'SIEG %',
    },
    library: {
      mapsTitle: 'ONLINE-KARTENBIBLIOTHEK',
      mapsSubtitle: 'SHA-256-verifizierte Karten direkt in deinen VERA-Kartenordner laden',
      mapsSearch: 'Karten oder Klima suchen…',
      useInRoom: 'Im Raum verwenden',
      download: 'Herunterladen',
      modsTitle: 'MODS & REGELPRÜFUNG',
      modsSubtitle: 'Installierte Mods wechseln und Live-Kompatibilitätswerte aus vera20k --probe prüfen',
      activeBadge: '● AKTIV',
      activeBtn: 'Aktiv',
      selectBtn: 'Auswählen',
      probeOutputTitle: 'vera20k --probe Ausgabe',
      rerunProbe: 'Probe neu ausführen',
      probeLiveTag: 'LIVE-ENGINE',
      probeDemoTag: 'BEISPIELAUSGABE',
    },
    replays: {
      title: 'LETZTE REPLAYS',
      subtitle: 'Lokale Match-Aufzeichnungen mit verifizierten INI-Snapshots — startet im Beobachtermodus',
      watchBtn: 'Replay ansehen',
      victory: 'Sieg',
      defeat: 'Niederlage',
    },
    campaign: {
      title: 'KAMPAGNE',
      subtitle: 'Alliierte & sowjetische Yuris-Rache-Operationen weltweit (Start über vera20k -SPAWN)',
      alliedTag: 'ALLIIERTE',
      alliedTitle: 'Zeitsprung & Alliierte Operationen',
      alliedDesc: 'Verteidige Alcatraz, zerstöre Yuris Psychodominatoren und führe Prisma- & Chrono-Divisionen weltweit.',
      alliedBtn: 'ALLIIERTE KAMPAGNE STARTEN',
      sovietTag: 'SOWJETUNION',
      sovietTitle: 'Rote Revolution & Sowjet-Operationen',
      sovietDesc: 'Erobere die Zeitmaschine und zerschlage Yuris Legionen weltweit mit Kirov-Luftschiffen und Apokalypse-Panzern.',
      sovietBtn: 'SOWJET-KAMPAGNE STARTEN',
    },
    skirmish: {
      title: 'OFFLINE-GEFECHT',
      subtitle: 'Bis zu 120 Parteien offline gegen adaptive VERA-KI oder klassische Original-KI',
      cardTitle: 'Lokales Gefecht',
      cardDesc: 'Erzeugt spawn.ini und startet direkt über vera20k -SPAWN mit eigenen Regeln, KI-Gegnern oder Direktstart.',
      launchSkirmishBtn: 'GEFECHT STARTEN',
      launchDirectBtn: 'VERA20K DIREKT STARTEN',
      goLobbiesBtn: 'OFFENE LOBBYS',
    },
    chat: {
      lobbyTab: 'VERA20K Online',
      roomTab: 'Raum-Chat',
      prefixLobby: '[Lobby]',
      prefixRoom: '[Raum]',
      placeholder: 'Enter zum Chatten oder / für Befehle',
      transLabel: (l) => `Übers.: ${l}`,
      onlineCommanders: 'Kommandanten online',
      filterCommanders: 'Kommandanten filtern…',
      seatedPrefix: 'Im Raum:',
      returnLink: 'Zurück →',
    },
    settings: {
      title: 'Konto & VERA20k-Engine-Einstellungen',
      guestSession: 'Gastsitzung',
      signIn: 'Anmelden',
      guestMode: 'Gastmodus',
      veraBinLabel: 'VERA20k-Programmdatei (vera20k / vera20k.exe)',
      ra2DirLabel: 'Original-Ordner Yuris Rache (ra2_dir)',
      browse: 'Durchsuchen…',
      autoDetect: 'Automatisch erkennen',
      engineStatusReady: 'Engine bereit für -SPAWN & --probe ✓',
      engineStatusMissing: 'VERA20k-Datei & ra2_dir festlegen, um echte Matches zu starten',
      launchDirect: 'VERA20k starten',
      done: 'Speichern & Schließen',
    },
    modals: {
      createTitle: 'Mehrspieler-Lobby erstellen',
      lobbyName: 'Lobby-Name',
      mode: 'Modus',
      maxPlayers: 'Max. Spieler',
      watching: 'Zuschauen',
      passwordOpt: 'Passwort (optional)',
      publicPlaceholder: 'Öffentlich',
      rankedCheck: 'Ranglistenspiel bei ausgeglichenen Teams',
      cancel: 'Abbrechen',
      createBtn: 'Lobby erstellen',
      chooseMapTitle: 'Karte wählen',
      shareCode: 'Teilen-Code:',
      randomMapBtn: 'Zufallskarte erzeugen',
      close: 'Schließen',
      cmdPlaceholder: 'Zu Lobby, Ansicht oder Befehl springen…',
    },
    countries: {
      Random: 'Zufällig',
      America: 'Amerika',
      Korea: 'Korea',
      France: 'Frankreich',
      Germany: 'Deutschland',
      'Great Britain': 'Großbritannien',
      Iraq: 'Irak',
      Libya: 'Libyen',
      Cuba: 'Kuba',
      Russia: 'Russland',
      Yuri: 'Yuri',
    },
    colors: {
      Gold: 'Gold',
      Crimson: 'Karminrot',
      Azure: 'Azurblau',
      Emerald: 'Smaragdgrün',
      Orange: 'Orange',
      Cyan: 'Cyan',
      Violet: 'Violett',
      Rose: 'Rosa',
    },
    badges: {
      'Commander in Chief': 'Oberbefehlshaber',
      'Commander-in-Chief': 'Oberbefehlshaber',
      'Five-Star General': 'Fünf-Sterne-General',
      General: 'General',
      'Brigadier General': 'Brigadegeneral',
      Brigadier: 'Brigadegeneral',
      Colonel: 'Oberst',
      Major: 'Major',
      Lieutenant: 'Leutnant',
      Sergeant: 'Feldwebel',
      Corporal: 'Gefreiter',
      Private: 'Rekrut',
      AI: 'KI',
    },
    theaters: {
      Snow: 'Schnee',
      Urban: 'Stadt',
      NewUrban: 'Neue Stadt',
      Desert: 'Wüste',
      Lunar: 'Mond',
      Temperate: 'Gemäßigt',
    },
    gameModes: {
      1: 'Schlacht',
      2: 'Jeder gegen jeden',
      3: 'Koop',
      4: 'Unheilige Allianz',
      5: 'Megareichtum',
      6: 'Duell',
      7: 'Fleischwolf',
      8: 'Seekrieg',
      9: 'Teamspiel',
    },
    engineUi: {
      runningLabel: (pid) => `VERA20k läuft · PID ${pid}`,
      stopBtn: 'Beenden',
      difficulty: 'Schwierigkeit',
      diffEasy: 'Leicht',
      diffNormal: 'Mittel',
      diffBrutal: 'Brutal',
      missionBriefing: 'EINSATZBESPRECHUNG',
      launchMissionBtn: 'MISSION STARTEN',
      noProbeCampaignHint: 'Führe in den Einstellungen --probe aus, um alle Missionen und Briefings aus den Spieldateien zu laden.',
      seatsHeading: 'KOMMANDANTEN & KI-PLÄTZE',
      addAiBtn: '+ KI hinzufügen',
      humanTag: 'DU',
      aiTag: 'KI',
      gameModeLabel: 'Modus',
      unitsLabel: 'Einheiten',
      techLabel: 'Tech-Stufe',
      optBases: 'Basen',
      optCrates: 'Kisten',
      optBridgeDestroy: 'Brücken zerstörbar',
      optBuildOffAlly: 'Beim Verbündeten bauen',
      optFogOfWar: 'Nebel des Krieges',
      optMultiEngineer: 'Multi-Ingenieur',
      optHarvesterTruce: 'Sammler-Waffenruhe',
      optAlliesAllowed: 'Bündnisse erlauben',
      favoritesOnly: 'Favoriten',
      needAiToLaunch: 'Füge mindestens einen KI-Gegner hinzu, um das Gefecht zu starten.',
      selectMapHeading: 'GEFECHTSKARTE',
      filterLocalMaps: 'Lokale Karten filtern…',
      browseMapBtn: '.map wählen…',
      generateMapBtn: 'Zufallskarte erzeugen',
      noMapSelected: 'Wähle oder erzeuge eine lokale Karte, um ein Gefecht zu starten.',
      noLocalMapsFound: 'Noch keine lokalen .map/.yrm-Karten gefunden. Erzeuge eine Zufallskarte oder wähle eine Datei aus.',
      sourceGenerated: 'Generiert',
      sourceVeraMaps: 'VERA-Karten',
      sourceRetail: 'Original',
      sourceCustom: 'Eigene',
      randomMapTitle: 'Zufallskarte erzeugen',
      tabOptions: 'Generator-Optionen',
      tabShareCode: 'VR1-Teilen-Code',
      seedLabel: 'Seed (0–65535)',
      playersLabel: 'Spieler',
      sizeLabel: 'Kartengröße',
      mapTypeLabel: 'Geländetyp',
      theaterLabel: 'Klima',
      fairStartsLabel: 'Faire Startpunkte',
      generateActionBtn: 'Karte erzeugen',
      generatingBtn: 'Erzeuge…',
      stockYrName: 'Original Yuris Rache (Ohne Mod)',
      stockYrDesc: 'Unveränderte Original-rulesmd.ini / artmd.ini — erforderlich für offizielle Ranglisten-Lobbys.',
      modsUnavailable: 'Mods-Ordner derzeit nicht verfügbar (fehlt oder Laufwerk nicht verbunden):',
      rulesBreakdownTitle: 'REGELDATEI-PRÜFUNG',
      retailStatus: 'Original',
      changedStatus: 'Geändert',
      rawProbeToggle: 'Roh-JSON (--probe)',
      localMapsTab: 'Lokale Karten',
      featuredMapsTab: 'Empfohlen',
      playInSkirmish: 'Im Gefecht spielen',
      refreshBtn: 'Aktualisieren',
      openReplayFileBtn: 'Replay öffnen…',
      playableBadge: 'Abspielbar',
      diagnosticBadge: 'Nur Diagnose',
      noReplaysFound: 'Noch keine lokalen VERA20k-Replays im Replay-Ordner gefunden.',
      customMapsDirLabel: 'Eigener Kartenordner (optional)',
      reprobeBtn: 'Neu prüfen',
      ra2Verified: 'ra2md.mix verifiziert ✓',
      ra2Missing: 'ra2md.mix nicht gefunden',
      appBundleTag: 'macOS App-Bundle',
      exitDiagTitle: 'VERA20k-Startdiagnose',
      exitReasonLabel: 'Gemeldeter Grund',
      exitLogTailLabel: 'Aktuelles Engine-Protokoll',
      resultWon: 'Sieg',
      resultLost: 'Niederlage',
      resultDraw: 'Unentschieden',
      resultQuit: 'Beendet',
      resultFailed: 'Start fehlgeschlagen',
      teamNone: 'Kein Team',
      teamLabel: (n) => `Team ${String.fromCharCode(65 + n)}`,
      hideOnLaunchLabel: 'Launcher-Fenster ausblenden, während VERA20k läuft',
      launchingTitle: 'VERA20K WIRD GESTARTET',
      launchingSub: 'Spieldaten werden geladen und zum VERA20k-Fenster gewechselt…',
      launchingHandoff: 'Fokus wird an VERA20k übergeben…',
      cancelLaunchBtn: 'Start abbrechen',
      renderingHdPreview: 'HD-Vorschau wird gerendert…',
      hdPreviewTag: 'HD-ENGINE-VORSCHAU',
      expandHdBtn: 'HD-Zoom',
    },
    onlineUi: {
      signInBtn: 'Anmelden',
      signOutBtn: 'Abmelden',
      playAsGuestBtn: 'Als Gast spielen',
      connectingLabel: 'Verbinde…',
      connectedWs: 'LIVE WS',
      connectedPoll: 'LIVE POLL',
      offlineLabel: 'OFFLINE',
      serverUrlLabel: 'Lobby-URL für VERA 20000 Online (Cloudflare)',
      authTitle: 'VERA 20000 Online — Cloudflare-Lobby v4',
      tabSignIn: 'Anmelden',
      tabRegister: 'Konto erstellen',
      tabForgot: 'Wiederherstellen',
      usernameLabel: 'Kommandantenname',
      emailLabel: 'E-Mail-Adresse',
      passwordLabel: 'Passwort',
      newPasswordLabel: 'Neues Passwort',
      codeLabel: '6-stelliger Bestätigungscode',
      rememberLabel: 'Anmeldung auf diesem Computer merken',
      rememberedBtn: (name) => `Weiter als ${name}`,
      forgetBtn: 'Vergessen',
      sendCodeBtn: 'Code senden',
      verifyBtn: 'Bestätigen & Erstellen',
      resetBtn: 'Passwort zurücksetzen',
      chatSignInPrompt: 'Melde dich bei VERA 20000 Online (lobby.vera20k.org) an, um am globalen Live-Chat teilzunehmen.',
      onlineLibraryTab: 'Online-Bibliothek',
      loadingCatalog: 'Lade Online-Kartenkatalog von lobby.vera20k.org…',
      installedTag: 'Installiert ✓',
      downloadingTag: 'Lädt herunter…',
      noLiveRooms: 'Derzeit keine offenen Räume für deine VERA20k-Version.',
      noWatchMatches: 'Derzeit laufen keine öffentlichen Matches zum Zuschauen.',
      noActiveSeason: 'Auf lobby.vera20k.org läuft derzeit keine Ranglisten-Saison.',
      addBuddy: 'Freund hinzufügen',
      removeBuddy: 'Freund entfernen',
      games24h: (n) => `${n} Spiele / 24h`,
    },
    teamTools: {
      quickTeamSetup: 'Teams schnell einrichten',
      bulkSeatActions: 'Alle Plätze',
      quickTeamsHeading: 'Schnelle Teams',
      teamStarts: 'Team-Startpunkte',
      teamColors: 'Team-Farben',
      balanceTeams: 'Teams ausgleichen',
      playersVsAi: 'Spieler gegen KI',
      aiTeamsN: (n) => `${n} KI-Teams`,
      freeForAll: 'Jeder gegen jeden',
      fillEasyAi: 'Mit leichter KI füllen',
      fillNormalAi: 'Mit mittlerer KI füllen',
      fillHardAi: 'Mit brutaler KI füllen',
      fillRandomAi: 'Mit zufälliger KI füllen',
      add4Ai: '+4 KI (Auto-Start)',
      add8Ai: '+8 KI (Auto-Start)',
      closeAllOpen: 'Alle freien Plätze schließen',
      openClosed: 'Geschlossene Plätze öffnen',
      removeAllAi: 'Alle KIs entfernen',
      closedSeatsBadge: (n) => `${n} gesperrt`,
      refusals: {
        twoTeamsNeeded: 'mind. 2 Teams nötig',
        noPlayers: 'keine Spieler',
        noAi: 'keine KI',
        fewAi: (n) => `mind. ${n} KI nötig`,
        noFreeTeam: 'nicht genug Teams',
        modeNeedsTeams: 'Modus erfordert Teams',
      },
    },
    maps: {
      heck: {
        name: 'Heck Freezes Over',
        author: 'Westwood · Offizielles YR',
        desc: 'Symmetrisches alpines Eisbecken für 8 Spieler mit vereisten Engpässen und reichen zentralen Edelsteinfeldern. Der 4v4-Klassiker.',
      },
      bayofpigs: {
        name: 'Schweinebucht',
        author: 'Westwood · Offizielles YR',
        desc: 'Küstenhafen in der Dämmerung, geteilt durch Stahl-Hängebrücken und tiefe Seewege. Beherrsche die Docks und zentralen Ölbohrtürme.',
      },
      tourofegypt: {
        name: 'Reise durch Ägypten',
        author: 'Westwood · Offizielles YR',
        desc: 'Sonnenverbrannte Canyon-Plateaus rund um eine zentrale Oase und Erz-Täler. Schnelle Panzervorstöße und enge Flankenmanöver.',
      },
      tourneyb: {
        name: 'Offizielle Turnierkarte B',
        author: 'VERA20k-Ranglisten-Pool',
        desc: 'Ausgewogenes 1v1-Turnier-Schlachtfeld mit symmetrischen Ölbohrtürmen, klaren Expansionsrouten und Küstenflanken.',
      },
      arctic30: {
        name: 'Polarkreis 30',
        author: 'VERA20k-Community',
        desc: 'Gigantischer 30-Kommandanten-Ring rund um ein vereistes Meer mit 16 Eisbrücken. Gebaut für VERA20ks 20.000-Einheiten-Engine.',
      },
      survival5: {
        name: 'Überlebensfestung 5.0',
        author: 'FlyingZ · Bibliothek',
        desc: 'Verteidige die zentrale Zitadelle gegen endlose Wellen brutaler VERA-KI-Panzerdivisionen, Kirov-Flotten und Superwaffen.',
      },
      countryswing: {
        name: 'Country Swing',
        author: 'Westwood · Offizielles YR',
        desc: 'Temporeicher 4-Spieler-Klassiker mit umkämpften zentralen Edelsteinfeldern und schnellen Panzerflanken über offenes Gelände.',
      },
      southpacific: {
        name: 'Südpazifik',
        author: 'Westwood · Offizielles YR',
        desc: 'Inselgruppe für 6 Kommandanten mit Amphibienlandungen, Flugzeugträgern und rohstoffreichen Atollen.',
      },
    },
  },

  'zh-CN': {
    langButton: '中文',
    orbitHint: '拖动地球旋转 · 滚轮缩放 · 双击重置视角',
    orbitView: '轨道视角',
    showUi: '显示界面',
    online: '在线',
    euRelay: '欧服中继',
    officialPin: '官方规则验证 ✓',
    nav: {
      campaign: '战役',
      skirmish: '遭遇战',
      multiplayer: '多人游戏',
      custom: '自定义大厅',
      library: '资料库',
      replays: '录像',
    },
    subNav: {
      lobbies: '开放大厅',
      quickmatch: '快速匹配',
      watch: '观战直播 (2)',
      leaderboard: '排行榜',
      profile: '指挥官档案',
      activeRoom: '当前房间',
      maps: '地图库',
      badges: '成就徽章',
      mods: '模组与 --PROBE',
      replays: '近期录像',
      campaign: '盟军与苏军战役',
      skirmish: '单机遭遇战',
    },
    openLobbies: {
      title: '开放大厅',
      subtitle: '浏览 VERA20K 当前开放的多人房间、实时中继观战流与正在进行的对局',
      hideFull: '隐藏满员',
      hideLocked: '隐藏加密',
      filterPlaceholder: '筛选开放房间列表（↑↓ 键快速浏览）',
      allLobbies: '全部房间',
      openRooms: '开放中',
      rankedOnly: '仅看排位',
      watchLive: '观战直播',
      runningQueue: '对局中（可排队）',
      colMap: '地图',
      colLobby: '房间名称',
      colHost: '房主',
      colPing: '延迟',
      noMatch: '没有符合筛选条件的开放房间。',
      tabMap: '地图',
      tabRules: '规则 / 模组',
      playersWord: '人图',
      rankedS4: '第 4 赛季排位',
      officialRuleset: '官方《尤里的复仇》1.001 规则',
      protocolPin: '协议 v4 已验证官方规则校验码',
      spawnsOn: '出生点：开',
      spawnsOff: '出生点：关',
      lobbyHeading: '房间成员',
      openSlot: '空位',
      returnToLobby: '返回房间',
      joinLobby: '加入房间',
      requiresMod: '需要对应模组',
      watchStream: '进入观战直播',
      leaveQueue: '取消排队',
      queueForMatch: '预约排队加入',
      createLobby: '创建房间',
      spectate: '观战',
      kbdHint: '↑↓ 浏览 · 回车加入',
      badgeLive: '直播',
      badgeQueued: '排队中',
      badgeSeated: '已入座',
    },
    room: {
      visitLobbies: '← 浏览开放大厅',
      teams2: '2 支队伍',
      teams3: '3 支队伍',
      teams4: '4 支队伍',
      ffa: '自由混战',
      maxN: (n) => `最多 ${n} 人`,
      balanceOs: '⚖ 按 OS 平衡队伍',
      teamStarts: '按队分配位置',
      teamColors: '队伍配色',
      avgOs: '平均 OS',
      joinTeam: (title) => `加入${title}`,
      openSlot: '空位',
      takeSeat: '入座',
      hostBadge: '房主',
      autoStart: '自动',
      spectators: '观战席：',
      none: '无',
      moveToSpec: '移至观战席',
      takeOpenSeat: '进入空位',
      startsHint: '点击编号分配出生点',
      changeMap: '更换地图',
      matchOptions: '对局选项',
      allVerified: (n) => `全部 ${n} 人校验通过 ✓`,
      gameSpeed: '游戏速度',
      credits: '初始资金',
      optShortGame: '快速游戏',
      optSuperweapons: '超级武器',
      optMcvRepacks: '基地车重新部署',
      optNoHarv: '矿车不被自动攻击',
      optExtraUpgradeCrates: '额外升级宝箱',
      upgradeCrateLimit: '升级宝箱上限',
      upgradeCrateLimitOff: '关闭',
      optTerrainDeform: '地形变形',
      optBuildingQueue: '建筑生产队列',
      startMatch: '开始对局',
      leaveLobby: '离开房间',
      relayReady: '中欧中继节点 · 19ms · VERA20K -SPAWN 就绪',
      teamTitle: (n) => `队伍 ${n}`,
      tabOptions: '选项',
      tabRules: '禁用与规则',
      bansHeading: 'VERA 房间禁用',
      banNoYuri: '禁用尤里',
      banNoFrance: '禁用法国',
      banNoSpy: '禁用间谍',
      banNoStolenTech: '禁用偷取科技',
      hostRulesHeading: 'VERA 房主规则',
      superweaponLimit: '超武上限',
      swLimitOff: '不限',
      allowSpectators: '允许观战席',
      watchingLabel: '对外观战',
      watchLive: '实时 (0s)',
      watchDelayed: '延迟 (2m)',
      watchOff: '关闭',
      joinQueue: '排队等位',
      leaveQueue: '退出排队',
      queueLabel: '排队：',
      kick: '踢出房间',
      kickBan5m: '踢出并封禁 5 分钟',
      sharedBases: '共享出生基地',
      tooManyStarts: (needed, mapCap) => `需 ${needed} 个出生点（地图仅 ${mapCap} 个）`,
    },
    quickMatch: {
      title: '排位快速匹配',
      subtitle: '1v1 自动天梯匹配 · 官方《尤里的复仇》1.001 规则',
      seasonBadge: '天梯 · 1v1 排位',
      osHeading: 'OpenSkill (OS) 智能匹配',
      osDesc: '优先匹配 60% 胜率窗口内实力相近的对手，等待满 60 秒后逐步放宽范围。',
      yourOs: '你的 OS 评分',
      preferredCountry: '首选国家/阵营',
      preferredColor: '首选颜色',
      change: '切换',
      searching: (p) => (p != null ? `正在天梯匹配池中搜索对手（当前 ${p} 人排队）…` : '正在天梯匹配池中搜索对手…'),
      cancel: '取消匹配',
      simulateFound: '模拟匹配成功',
      findMatch: '开始排位匹配',
      poolTitle: '官方 1v1 天梯地图池',
      poolMaps: '官方锦标赛地图 B · 埃及之旅 · 乡村乐',
      installCheck: '游戏文件校验',
      inQueue: '当前队列人数',
      searchingCount: (n) => `${n} 人搜索中`,
      streamDelay: '观战数据流延迟',
      delayRanked: '120 秒（排位赛）',
    },
    watch: {
      title: '观战直播对局',
      subtitle: '由 VERA20K 对战中继服务器直推的确定性指令流观战',
      live0s: '● 实时 0 秒',
      delay2m: '● 延迟 2 分钟',
      watchersWord: '人观战',
      watchBtn: '进入观战',
    },
    leaderboard: {
      title: '天梯排行榜',
      subtitle: '快速匹配与排位团队房的全球 OpenSkill（OS = μ − σ）积分排名',
      searchPlaceholder: '搜索指挥官…',
      trend: '近 13 场走势',
      colRank: '排名',
      colCommander: '指挥官',
      colOs: 'OS 评分',
      colWl: '胜 – 负',
      colWinPct: '胜率',
    },
    library: {
      mapsTitle: '在线地图库',
      mapsSubtitle: '经 SHA-256 校验的社区与官方地图，一键下载至 VERA 地图目录',
      mapsSearch: '搜索地图或战场气候…',
      useInRoom: '应用到房间',
      download: '下载',
      modsTitle: '模组与规则校验',
      modsSubtitle: '切换已安装模组并实时查看 vera20k --probe 兼容性摘要',
      activeBadge: '● 已启用',
      activeBtn: '当前使用',
      selectBtn: '切换启用',
      probeOutputTitle: 'vera20k --probe 探测输出',
      rerunProbe: '重新探测',
      probeLiveTag: '实时引擎',
      probeDemoTag: '示例输出',
    },
    replays: {
      title: '近期对局录像',
      subtitle: '附带校验规则快照的本地录像，点击以观战模式回放',
      watchBtn: '回放录像',
      victory: '胜利',
      defeat: '失利',
    },
    campaign: {
      title: '单人战役',
      subtitle: '在全球战场体验《尤里的复仇》盟军与苏军经典战役（通过 vera20k -SPAWN 启动）',
      alliedTag: '盟军阵营',
      alliedTitle: '时间机器与盟军行动',
      alliedDesc: '保卫恶魔岛、摧毁尤里的心灵支配仪，指挥光棱与超时空部队转战全球。',
      alliedBtn: '启动盟军战役',
      sovietTag: '苏军阵营',
      sovietTitle: '红色革命与苏军行动',
      sovietDesc: '夺取时间机器，率领基洛夫空艇与天启坦克集群在全球粉碎尤里军团。',
      sovietBtn: '启动苏军战役',
    },
    skirmish: {
      title: '单机遭遇战',
      subtitle: '离线支持最高 120 支势力混战，可选自适应 VERA AI 或原版经典 AI',
      cardTitle: '本地遭遇战对局',
      cardDesc: '自动生成 spawn.ini 并通过 vera20k -SPAWN 直接启动本地对战，或直接进入 VERA20k 完整客户端。',
      launchSkirmishBtn: '开始遭遇战',
      launchDirectBtn: '直接启动 VERA20K',
      goLobbiesBtn: '前往开放大厅',
    },
    chat: {
      lobbyTab: 'VERA20K 大厅',
      roomTab: '房间聊天',
      prefixLobby: '[大厅]',
      prefixRoom: '[房间]',
      placeholder: '按回车发送消息，或输入 / 使用命令',
      transLabel: (l) => `翻译：${l}`,
      onlineCommanders: '在线指挥官',
      filterCommanders: '筛选指挥官…',
      seatedPrefix: '已入座：',
      returnLink: '返回房间 →',
    },
    settings: {
      title: '账号与 VERA20k 引擎设置',
      guestSession: '当前为访客模式',
      signIn: '登录账号',
      guestMode: '切换访客',
      veraBinLabel: 'VERA20k 可执行文件 (vera20k / vera20k.exe)',
      ra2DirLabel: '原版《尤里的复仇》游戏目录 (ra2_dir)',
      browse: '浏览…',
      autoDetect: '自动检测',
      engineStatusReady: '引擎路径就绪，可直接运行 -SPAWN 与 --probe ✓',
      engineStatusMissing: '配置 vera20k 程序路径与 ra2_dir 即可启动真实对局',
      launchDirect: '直接启动游戏',
      done: '保存并关闭',
    },
    modals: {
      createTitle: '创建多人房间',
      lobbyName: '房间名称',
      mode: '游戏模式',
      maxPlayers: '最大人数',
      watching: '观战设置',
      passwordOpt: '房间密码（可选）',
      publicPlaceholder: '公开房间',
      rankedCheck: '队伍人数平衡时计入天梯排位',
      cancel: '取消',
      createBtn: '创建房间',
      chooseMapTitle: '选择地图',
      shareCode: '分享码：',
      randomMapBtn: '随机生成地图',
      close: '关闭',
      cmdPlaceholder: '快速跳转至房间、视图或执行命令…',
    },
    countries: {
      Random: '随机',
      America: '美国',
      Korea: '韩国',
      France: '法国',
      Germany: '德国',
      'Great Britain': '英国',
      Iraq: '伊拉克',
      Libya: '利比亚',
      Cuba: '古巴',
      Russia: '苏俄',
      Yuri: '尤里',
    },
    colors: {
      Gold: '金黄',
      Crimson: '深红',
      Azure: '湛蓝',
      Emerald: '翠绿',
      Orange: '橙色',
      Cyan: '青色',
      Violet: '紫罗兰',
      Rose: '玫红',
    },
    badges: {
      'Commander in Chief': '总司令',
      'Commander-in-Chief': '总司令',
      'Five-Star General': '五星上将',
      General: '上将',
      'Brigadier General': '准将',
      Brigadier: '准将',
      Colonel: '上校',
      Major: '少校',
      Lieutenant: '中尉',
      Sergeant: '中士',
      Corporal: '下士',
      Private: '列兵',
      AI: 'AI',
    },
    theaters: {
      Snow: '雪地',
      Urban: '城市',
      NewUrban: '新城市',
      Desert: '沙漠',
      Lunar: '月球',
      Temperate: '温带',
    },
    gameModes: {
      1: '作战模式',
      2: '自由混战',
      3: '合作模式',
      4: '邪恶联盟',
      5: '巨富模式',
      6: '决斗',
      7: '绞肉机',
      8: '海战',
      9: '组队战',
    },
    engineUi: {
      runningLabel: (pid) => `VERA20k 运行中 · PID ${pid}`,
      stopBtn: '结束进程',
      difficulty: '难度',
      diffEasy: '简单',
      diffNormal: '中等',
      diffBrutal: '冷酷',
      missionBriefing: '任务简报',
      launchMissionBtn: '启动关卡',
      noProbeCampaignHint: '请在设置中运行 --probe 以从原版文件读取全部战役关卡与简报。',
      seatsHeading: '指挥官与 AI 席位',
      addAiBtn: '+ 添加 AI',
      humanTag: '玩家',
      aiTag: '电脑',
      gameModeLabel: '模式',
      unitsLabel: '初始单位',
      techLabel: '科技等级',
      optBases: '初始基地',
      optCrates: '随机宝箱',
      optBridgeDestroy: '可摧毁桥梁',
      optBuildOffAlly: '盟友旁建造',
      optFogOfWar: '战争迷雾',
      optMultiEngineer: '多工程师占领',
      optHarvesterTruce: '矿车休战',
      optAlliesAllowed: '允许结盟',
      favoritesOnly: '仅收藏',
      needAiToLaunch: '请先至少添加一名 AI 对手再启动遭遇战。',
      selectMapHeading: '遭遇战地图',
      filterLocalMaps: '筛选本地地图…',
      browseMapBtn: '浏览 .map…',
      generateMapBtn: '生成随机地图',
      noMapSelected: '请先选择或生成一张本地地图再启动遭遇战。',
      noLocalMapsFound: '暂未扫描到本地 .map/.yrm 地图，可点击“生成随机地图”或手动浏览文件。',
      sourceGenerated: '随机生成',
      sourceVeraMaps: 'VERA 地图',
      sourceRetail: '原版目录',
      sourceCustom: '自定义目录',
      randomMapTitle: '随机地图生成器',
      tabOptions: '参数生成',
      tabShareCode: 'VR1 分享码',
      seedLabel: '种子 (0–65535)',
      playersLabel: '玩家人数',
      sizeLabel: '地图尺寸',
      mapTypeLabel: '地形类型',
      theaterLabel: '战场气候',
      fairStartsLabel: '公平出生点',
      generateActionBtn: '立即生成地图',
      generatingBtn: '正在生成…',
      stockYrName: '官方原版《尤里的复仇》（无模组）',
      stockYrDesc: '未修改的原版 rulesmd.ini / artmd.ini，用于官方排位赛与标准对战。',
      modsUnavailable: '当前 Mods 目录不可用（未创建或外置磁盘未挂载）：',
      rulesBreakdownTitle: '规则文件逐项校验 (rules_parts)',
      retailStatus: '原版',
      changedStatus: '已修改',
      rawProbeToggle: '原始 --probe JSON',
      localMapsTab: '本地地图',
      featuredMapsTab: '精选地图',
      playInSkirmish: '进入遭遇战',
      refreshBtn: '刷新',
      openReplayFileBtn: '打开录像文件…',
      playableBadge: '可回放',
      diagnosticBadge: '仅诊断日志',
      noReplaysFound: '暂未在 VERA20k 录像目录中发现本地录像文件。',
      customMapsDirLabel: '自定义地图目录（可选）',
      reprobeBtn: '重新探测',
      ra2Verified: '已验证 ra2md.mix ✓',
      ra2Missing: '未检测到 ra2md.mix',
      appBundleTag: 'macOS 应用包',
      exitDiagTitle: 'VERA20k 运行诊断信息',
      exitReasonLabel: '引擎返回原因',
      exitLogTailLabel: '最新引擎日志',
      resultWon: '胜利',
      resultLost: '失利',
      resultDraw: '平局',
      resultQuit: '已退出',
      resultFailed: '启动失败',
      teamNone: '无队伍',
      teamLabel: (n) => `队伍 ${String.fromCharCode(65 + n)}`,
      hideOnLaunchLabel: '游戏运行时自动隐藏启动器窗口',
      launchingTitle: '正在启动 VERA20K',
      launchingSub: '正在加载游戏资源并无缝切换至 VERA20k 窗口…',
      launchingHandoff: '正在交接画面至 VERA20k…',
      cancelLaunchBtn: '取消启动',
      renderingHdPreview: '正在渲染高清地图预览…',
      hdPreviewTag: '引擎高清预览',
      expandHdBtn: '高清放大',
    },
    onlineUi: {
      signInBtn: '登录在线',
      signOutBtn: '退出登录',
      playAsGuestBtn: '游客快速进入',
      connectingLabel: '正在连接…',
      connectedWs: '实时 WS',
      connectedPoll: '实时轮询',
      offlineLabel: '未登录',
      serverUrlLabel: 'VERA 20000 Online 大厅地址 (Cloudflare)',
      authTitle: 'VERA 20000 Online — Cloudflare 大厅协议 v4',
      tabSignIn: '账号登录',
      tabRegister: '注册账号',
      tabForgot: '找回密码',
      usernameLabel: '指挥官昵称',
      emailLabel: '电子邮箱',
      passwordLabel: '密码',
      newPasswordLabel: '新密码',
      codeLabel: '6 位邮箱验证码',
      rememberLabel: '在此电脑记住登录状态',
      rememberedBtn: (name) => `以 ${name} 继续登录`,
      forgetBtn: '清除记住',
      sendCodeBtn: '发送验证码',
      verifyBtn: '验证并创建',
      resetBtn: '重置密码',
      chatSignInPrompt: '登录 VERA 20000 Online (lobby.vera20k.org) 即可加入实时全球大厅聊天。',
      onlineLibraryTab: '官方在线图库',
      loadingCatalog: '正在从 lobby.vera20k.org 加载在线地图目录…',
      installedTag: '已安装 ✓',
      downloadingTag: '下载中…',
      noLiveRooms: '当前版本下暂无开放中的在线房间。',
      noWatchMatches: '当前没有正在进行的可观战公开对局。',
      noActiveSeason: 'lobby.vera20k.org 当前暂无正在进行的排位赛季。',
      addBuddy: '添加好友',
      removeBuddy: '移除好友',
      games24h: (n) => `24小时 ${n} 局`,
    },
    teamTools: {
      quickTeamSetup: '快速分队',
      bulkSeatActions: '批量位置操作',
      quickTeamsHeading: '快速队伍',
      teamStarts: '按队分配出生点',
      teamColors: '按队分配颜色',
      balanceTeams: '均衡分队',
      playersVsAi: '玩家对抗 AI',
      aiTeamsN: (n) => `AI 分成 ${n} 队`,
      freeForAll: '自由混战',
      fillEasyAi: '用简单 AI 填满',
      fillNormalAi: '用中等 AI 填满',
      fillHardAi: '用冷酷 AI 填满',
      fillRandomAi: '用随机难度 AI 填满',
      add4Ai: '+4 名 AI（自动点位）',
      add8Ai: '+8 名 AI（自动点位）',
      closeAllOpen: '关闭所有空位',
      openClosed: '打开已关闭的位置',
      removeAllAi: '移除全部 AI',
      closedSeatsBadge: (n) => `已关 ${n} 位`,
      refusals: {
        twoTeamsNeeded: '至少需要 2 队',
        noPlayers: '无玩家',
        noAi: '无 AI',
        fewAi: (n) => `至少需要 ${n} 名 AI`,
        noFreeTeam: '可用队伍不足',
        modeNeedsTeams: '当前模式需要队伍',
      },
    },
    maps: {
      heck: {
        name: '冰天雪地',
        author: 'Westwood · 官方尤里的复仇',
        desc: '经典对称 8 人高山冰原盆地，冰封山脊分隔各路防线，中央富集宝石矿区。最受欢迎的 4v4 竞技战场。',
      },
      bayofpigs: {
        name: '猪湾',
        author: 'Westwood · 官方尤里的复仇',
        desc: '暮色沿海港口，由钢铁悬索桥与深水航道交错分隔。争夺码头与中央油井控制权。',
      },
      tourofegypt: {
        name: '埃及之旅',
        author: 'Westwood · 官方尤里的复仇',
        desc: '烈日炙烤的峡谷高地环绕中央绿洲与富矿山谷。节奏明快的坦克推进与侧翼包抄对决。',
      },
      tourneyb: {
        name: '官方锦标赛地图 B',
        author: 'VERA20k 天梯地图池',
        desc: '高度平衡的 1v1 赛事对战图，具备对称油井、清晰的分矿路线与沿海骚扰通道。',
      },
      arctic30: {
        name: '北极圈 30人',
        author: 'VERA20k 玩家社区',
        desc: '环绕冰封内海的史诗级 30 人环形战场，拥有 16 座冰桥通道。专为 VERA20k 两万单位引擎打造。',
      },
      survival5: {
        name: '生存要塞 5.0',
        author: 'FlyingZ · 在线地图库',
        desc: '死守中央要塞，抵御残酷级 VERA AI 源源不断的装甲集群、基洛夫空艇编队与超级武器打击。',
      },
      countryswing: {
        name: '乡村乐',
        author: 'Westwood · 官方尤里的复仇',
        desc: '节奏紧凑的 4 人经典地图，围绕中路宝石矿区展开开阔地带的闪电装甲拉锯战。',
      },
      southpacific: {
        name: '南太平洋',
        author: 'Westwood · 官方尤里的复仇',
        desc: '六人群岛海战格局，融合两栖抢滩登陆、航母舰队与富矿环礁争夺。',
      },
    },
  },

  th: {
    langButton: 'ไทย',
    orbitHint: 'ลากลูกโลกเพื่อหมุน · เลื่อนล้อเมาส์เพื่อซูม · ดับเบิลคลิกเพื่อรีเซ็ตมุมมอง',
    orbitView: 'มุมมองวงโคจร',
    showUi: 'แสดงหน้าจอ',
    online: 'ออนไลน์',
    euRelay: 'รีเลย์ยุโรป',
    officialPin: 'ยืนยันกฎทางการ ✓',
    nav: {
      campaign: 'แคมเปญ',
      skirmish: 'ศึกประลอง',
      multiplayer: 'ผู้เล่นหลายคน',
      custom: 'ห้องกำหนดเอง',
      library: 'คลังข้อมูล',
      replays: 'รีเพลย์',
    },
    subNav: {
      lobbies: 'ห้องที่เปิดอยู่',
      quickmatch: 'จับคู่ด่วน',
      watch: 'ชมสด (2)',
      leaderboard: 'ตารางอันดับ',
      profile: 'โปรไฟล์',
      activeRoom: 'ห้องปัจจุบัน',
      maps: 'แผนที่',
      badges: 'เหรียญตรา',
      mods: 'ม็อด & --PROBE',
      replays: 'รีเพลย์ล่าสุด',
      campaign: 'แคมเปญสัมพันธมิตร & โซเวียต',
      skirmish: 'ศึกประลองออฟไลน์',
    },
    openLobbies: {
      title: 'ห้องที่เปิดอยู่',
      subtitle: 'เลือกดูห้องเล่น VERA20K ที่เปิดอยู่ สตรีมรีเลย์สด และแมตช์ที่กำลังแข่งขัน',
      hideFull: 'ซ่อนห้องเต็ม',
      hideLocked: 'ซ่อนห้องล็อก',
      filterPlaceholder: 'กรองรายชื่อห้องที่เปิดอยู่ (กด ↑↓ เพื่อเลื่อนดู)',
      allLobbies: 'ทุกห้อง',
      openRooms: 'ห้องว่าง',
      rankedOnly: 'จัดอันดับเท่านั้น',
      watchLive: 'ชมสด',
      runningQueue: 'กำลังแข่ง (ต่อคิวได้)',
      colMap: 'แผนที่',
      colLobby: 'ชื่อห้อง',
      colHost: 'เจ้าของห้อง',
      colPing: 'ปิง',
      noMatch: 'ไม่พบห้องที่ตรงกับตัวกรองของคุณ',
      tabMap: 'แผนที่',
      tabRules: 'กฎ / ม็อด',
      playersWord: 'ผู้เล่น',
      rankedS4: 'จัดอันดับ ซีซัน 4',
      officialRuleset: 'กฎทางการ YR 1.001',
      protocolPin: 'ยืนยันกฎการเล่นด้วยโปรโตคอล v4',
      spawnsOn: 'จุดเกิด: เปิด',
      spawnsOff: 'จุดเกิด: ปิด',
      lobbyHeading: 'ผู้เล่นในห้อง',
      openSlot: 'ที่นั่งว่าง',
      returnToLobby: 'กลับเข้าห้อง',
      joinLobby: 'เข้าร่วมห้อง',
      requiresMod: 'ต้องใช้ม็อด',
      watchStream: 'ชมสตรีมสด',
      leaveQueue: 'ออกจากคิว',
      queueForMatch: 'ต่อคิวรอเล่น',
      createLobby: 'สร้างห้อง',
      spectate: 'ชมการแข่ง',
      kbdHint: '↑↓ เลื่อนดู · ENTER เข้าร่วม',
      badgeLive: 'สด',
      badgeQueued: 'ในคิว',
      badgeSeated: 'อยู่ในห้อง',
    },
    room: {
      visitLobbies: '← ดูห้องที่เปิดอยู่',
      teams2: '2 ทีม',
      teams3: '3 ทีม',
      teams4: '4 ทีม',
      ffa: 'ตะลุมบอน',
      maxN: (n) => `สูงสุด ${n}`,
      balanceOs: '⚖ จัดสมดุลตาม OS',
      teamStarts: 'จุดเกิดตามทีม',
      teamColors: 'สีประจำทีม',
      avgOs: 'OS เฉลี่ย',
      joinTeam: (title) => `เข้าร่วม ${title}`,
      openSlot: 'ที่นั่งว่าง',
      takeSeat: 'นั่งที่นี้',
      hostBadge: 'เจ้าของห้อง',
      autoStart: 'ออโต้',
      spectators: 'ผู้ชม:',
      none: 'ไม่มี',
      moveToSpec: 'ย้ายไปที่นั่งผู้ชม',
      takeOpenSeat: 'เข้าที่นั่งว่าง',
      startsHint: 'คลิกตัวเลขเพื่อเลือกจุดเกิด',
      changeMap: 'เปลี่ยนแผนที่',
      matchOptions: 'ตัวเลือกแมตช์',
      allVerified: (n) => `ตรวจสอบครบ ${n} คน ✓`,
      gameSpeed: 'ความเร็วเกม',
      credits: 'เงินเริ่มต้น',
      optShortGame: 'เกมสั้น',
      optSuperweapons: 'อาวุธพิเศษ',
      optMcvRepacks: 'พับรถฐานทัพได้',
      optNoHarv: 'ไม่โจมตีรถเก็บแร่อัตโนมัติ',
      optExtraUpgradeCrates: 'กล่องอัปเกรดเพิ่มเติม',
      upgradeCrateLimit: 'ขีดจำกัดกล่องอัปเกรด',
      upgradeCrateLimitOff: 'ปิด',
      optTerrainDeform: 'การเปลี่ยนรูปภูมิประเทศ',
      optBuildingQueue: 'คิวสร้างสิ่งก่อสร้าง',
      startMatch: 'เริ่มแมตช์',
      leaveLobby: 'ออกจากห้อง',
      relayReady: 'รีเลย์ยุโรปกลาง · 19ms · VERA20K -SPAWN พร้อม',
      teamTitle: (n) => `ทีม ${n}`,
      tabOptions: 'ตัวเลือก',
      tabRules: 'แบน & กฎ',
      bansHeading: 'การแบนในห้อง VERA',
      banNoYuri: 'แบนยูริ',
      banNoFrance: 'แบนฝรั่งเศส',
      banNoSpy: 'แบนสายลับ',
      banNoStolenTech: 'แบนขโมยเทค',
      hostRulesHeading: 'กฎของเจ้าของห้อง VERA',
      superweaponLimit: 'ขีดจำกัดอาวุธพิเศษ',
      swLimitOff: 'ปิด',
      allowSpectators: 'อนุญาตผู้ชม',
      watchingLabel: 'การชมสด',
      watchLive: 'สด (0 วินาที)',
      watchDelayed: 'ดีเลย์ (2 นาที)',
      watchOff: 'ปิด',
      joinQueue: 'เข้าคิวรอ',
      leaveQueue: 'ออกจากคิว',
      queueLabel: 'คิวรอ:',
      kick: 'เตะออก',
      kickBan5m: 'เตะ & แบน (5 นาที)',
      sharedBases: 'ฐานทัพร่วมกัน',
      tooManyStarts: (needed, mapCap) => `ต้องใช้ ${needed} จุดเกิด (แผนที่มี ${mapCap})`,
    },
    quickMatch: {
      title: 'จับคู่ด่วนจัดอันดับ',
      subtitle: "ระบบจัดอันดับ 1v1 อัตโนมัติ · กฎทางการ Yuri's Revenge 1.001",
      seasonBadge: 'จัดอันดับ · 1v1',
      osHeading: 'ระบบจับคู่ OpenSkill (OS)',
      osDesc: 'จับคู่ในช่วงโอกาสชนะ 60% และขยายช่วงค้นหาอย่างนุ่มนวลหลังผ่านไป 60 วินาที',
      yourOs: 'OS ของคุณ',
      preferredCountry: 'ประเทศที่ต้องการ',
      preferredColor: 'สีที่ต้องการ',
      change: 'เปลี่ยน',
      searching: (p) => (p != null ? `กำลังค้นหาในคิวจัดอันดับ (${p} คนรอคิว)…` : 'กำลังค้นหาในคิวจัดอันดับ…'),
      cancel: 'ยกเลิก',
      simulateFound: 'จำลองการจับคู่',
      findMatch: 'ค้นหาแมตช์จัดอันดับ',
      poolTitle: 'ชุดแผนที่ทางการ 1v1',
      poolMaps: 'Tournament Map B · Tour of Egypt · Country Swing',
      installCheck: 'ตรวจไฟล์เกม',
      inQueue: 'ผู้เล่นในคิว',
      searchingCount: (n) => `กำลังค้นหา ${n} คน`,
      streamDelay: 'ดีเลย์สตรีมผู้ชม',
      delayRanked: '120 วินาที (จัดอันดับ)',
    },
    watch: {
      title: 'ชมแมตช์สด',
      subtitle: 'สตรีมคำสั่งแบบจำลองแม่นยำส่งตรงจากเซิร์ฟเวอร์รีเลย์ของ VERA20K',
      live0s: '● สด 0 วินาที',
      delay2m: '● ดีเลย์ 2 นาที',
      watchersWord: 'ผู้ชม',
      watchBtn: 'เข้าชม',
    },
    leaderboard: {
      title: 'ตารางอันดับ',
      subtitle: 'อันดับคะแนน OpenSkill (OS = μ − σ) ทั่วโลกจากจับคู่ด่วนและห้องทีมจัดอันดับ',
      searchPlaceholder: 'ค้นหาผู้บัญชาการ…',
      trend: 'แนวโน้ม 13 เกมล่าสุด',
      colRank: 'อันดับ',
      colCommander: 'ผู้บัญชาการ',
      colOs: 'คะแนน OS',
      colWl: 'ชนะ – แพ้',
      colWinPct: 'อัตราชนะ',
    },
    library: {
      mapsTitle: 'คลังแผนที่ออนไลน์',
      mapsSubtitle: 'แผนที่ที่ผ่านการตรวจ SHA-256 ดาวน์โหลดลงโฟลเดอร์ Maps ของ VERA โดยตรง',
      mapsSearch: 'ค้นหาแผนที่หรือสภาพภูมิประเทศ…',
      useInRoom: 'ใช้ในห้อง',
      download: 'ดาวน์โหลด',
      modsTitle: 'ม็อด & การตรวจสอบกฎ',
      modsSubtitle: 'สลับม็อดที่ติดตั้งและตรวจสอบค่าความเข้ากันได้จาก vera20k --probe แบบสด',
      activeBadge: '● ใช้งานอยู่',
      activeBtn: 'ใช้งานอยู่',
      selectBtn: 'เลือกใช้',
      probeOutputTitle: 'ผลลัพธ์ vera20k --probe',
      rerunProbe: 'ตรวจสอบใหม่',
      probeLiveTag: 'เอนจินจริง',
      probeDemoTag: 'ข้อมูลตัวอย่าง',
    },
    replays: {
      title: 'รีเพลย์ล่าสุด',
      subtitle: 'บันทึกแมตช์ในเครื่องพร้อมสแนปชอตกฎ INI ที่ตรวจสอบแล้ว — เปิดในโหมดผู้ชม',
      watchBtn: 'ดูรีเพลย์',
      victory: 'ชนะ',
      defeat: 'แพ้',
    },
    campaign: {
      title: 'แคมเปญ',
      subtitle: "ปฏิบัติการสัมพันธมิตรและโซเวียตใน Yuri's Revenge ทั่วโลก (เริ่มผ่าน vera20k -SPAWN)",
      alliedTag: 'กองกำลังสัมพันธมิตร',
      alliedTitle: 'ย้อนเวลา & ปฏิบัติการสัมพันธมิตร',
      alliedDesc: 'ปกป้องอัลคาทราซ ทำลายเครื่องสะกดจิตของยูริ และบัญชาการกองพลพริซึมและโครโนทั่วโลก',
      alliedBtn: 'เริ่มแคมเปญสัมพันธมิตร',
      sovietTag: 'สหภาพโซเวียต',
      sovietTitle: 'ปฏิวัติแดง & ปฏิบัติการโซเวียต',
      sovietDesc: 'ยึดเครื่องย้อนเวลาและบดขยี้กองทัพยูริด้วยเรือเหาะคิรอฟและรถถังอะพอคคาลิปส์ทั่วโลก',
      sovietBtn: 'เริ่มแคมเปญโซเวียต',
    },
    skirmish: {
      title: 'ศึกประลองออฟไลน์',
      subtitle: 'รองรับสูงสุด 120 ฝ่ายแบบออฟไลน์ พบกับ VERA AI อัจฉริยะหรือ AI ต้นฉบับดั้งเดิม',
      cardTitle: 'ศึกประลองในเครื่อง',
      cardDesc: 'เขียนไฟล์ spawn.ini และเริ่มเกมโดยตรงผ่าน vera20k -SPAWN พร้อมกฎกำหนดเองและคู่ต่อสู้ AI',
      launchSkirmishBtn: 'เริ่มศึกประลอง',
      launchDirectBtn: 'เปิด VERA20K โดยตรง',
      goLobbiesBtn: 'ดูห้องออนไลน์',
    },
    chat: {
      lobbyTab: 'VERA20K ออนไลน์',
      roomTab: 'แชตห้อง',
      prefixLobby: '[ล็อบบี้]',
      prefixRoom: '[ห้อง]',
      placeholder: 'กด Enter เพื่อแชต หรือพิมพ์ / สำหรับคำสั่ง',
      transLabel: (l) => `แปล: ${l}`,
      onlineCommanders: 'ผู้บัญชาการออนไลน์',
      filterCommanders: 'กรองรายชื่อ…',
      seatedPrefix: 'อยู่ในห้อง:',
      returnLink: 'กลับเข้าห้อง →',
    },
    settings: {
      title: 'บัญชี & ตั้งค่าเอนจิน VERA20k',
      guestSession: 'เซสชันผู้เยี่ยมชม',
      signIn: 'เข้าสู่ระบบ',
      guestMode: 'โหมดผู้เยี่ยมชม',
      veraBinLabel: 'ไฟล์โปรแกรม VERA20k (vera20k / vera20k.exe)',
      ra2DirLabel: "โฟลเดอร์เกมต้นฉบับ Yuri's Revenge (ra2_dir)",
      browse: 'เลือกไฟล์…',
      autoDetect: 'ตรวจหาอัตโนมัติ',
      engineStatusReady: 'เอนจินพร้อมสำหรับ -SPAWN และ --probe ✓',
      engineStatusMissing: 'ตั้งค่าไฟล์ vera20k และ ra2_dir เพื่อเริ่มแมตช์จริง',
      launchDirect: 'เปิด VERA20k',
      done: 'บันทึก & ปิด',
    },
    modals: {
      createTitle: 'สร้างห้องผู้เล่นหลายคน',
      lobbyName: 'ชื่อห้อง',
      mode: 'โหมดเกม',
      maxPlayers: 'ผู้เล่นสูงสุด',
      watching: 'การชมสด',
      passwordOpt: 'รหัสผ่าน (ไม่บังคับ)',
      publicPlaceholder: 'สาธารณะ',
      rankedCheck: 'นับคะแนนจัดอันดับเมื่อทีมสมดุล',
      cancel: 'ยกเลิก',
      createBtn: 'สร้างห้อง',
      chooseMapTitle: 'เลือกแผนที่',
      shareCode: 'รหัสแชร์:',
      randomMapBtn: 'สุ่มสร้างแผนที่',
      close: 'ปิด',
      cmdPlaceholder: 'ไปยังห้อง มุมมอง หรือคำสั่ง…',
    },
    countries: {
      Random: 'สุ่ม',
      America: 'อเมริกา',
      Korea: 'เกาหลี',
      France: 'ฝรั่งเศส',
      Germany: 'เยอรมนี',
      'Great Britain': 'อังกฤษ',
      Iraq: 'อิรัก',
      Libya: 'ลิเบีย',
      Cuba: 'คิวบา',
      Russia: 'รัสเซีย',
      Yuri: 'ยูริ',
    },
    colors: {
      Gold: 'ทอง',
      Crimson: 'แดงเข้ม',
      Azure: 'ฟ้าคราม',
      Emerald: 'เขียวมรกต',
      Orange: 'ส้ม',
      Cyan: 'ฟ้าอมเขียว',
      Violet: 'ม่วง',
      Rose: 'ชมพูกุหลาบ',
    },
    badges: {
      'Commander in Chief': 'ผู้บัญชาการสูงสุด',
      'Commander-in-Chief': 'ผู้บัญชาการสูงสุด',
      'Five-Star General': 'นายพลห้าดาว',
      General: 'พลเอก',
      'Brigadier General': 'พลจัตวา',
      Brigadier: 'พลจัตวา',
      Colonel: 'พันเอก',
      Major: 'พันตรี',
      Lieutenant: 'ร้อยโท',
      Sergeant: 'สิบเอก',
      Corporal: 'สิบโท',
      Private: 'พลทหาร',
      AI: 'AI',
    },
    theaters: {
      Snow: 'หิมะ',
      Urban: 'เมือง',
      NewUrban: 'เมืองใหม่',
      Desert: 'ทะเลทราย',
      Lunar: 'ดวงจันทร์',
      Temperate: 'อบอุ่น',
    },
    gameModes: {
      1: 'การรบ',
      2: 'ตะลุมบอน',
      3: 'ร่วมมือ',
      4: 'พันธมิตรมืด',
      5: 'มหาเศรษฐี',
      6: 'แย่งชิงดินแดน',
      7: 'บดขยี้',
      8: 'สงครามนาวี',
      9: 'พันธมิตรทีม',
    },
    engineUi: {
      runningLabel: (pid) => `VERA20k กำลังทำงาน · PID ${pid}`,
      stopBtn: 'หยุด',
      difficulty: 'ความยาก',
      diffEasy: 'ง่าย',
      diffNormal: 'ปกติ',
      diffBrutal: 'โหดเหี้ยม',
      missionBriefing: 'สรุปภารกิจ',
      launchMissionBtn: 'เริ่มภารกิจ',
      noProbeCampaignHint: 'รัน --probe ในหน้าตั้งค่าเพื่อโหลดภารกิจและรายละเอียดทั้งหมดจากไฟล์เกมต้นฉบับ',
      seatsHeading: 'ผู้บัญชาการ & ที่นั่ง AI',
      addAiBtn: '+ เพิ่ม AI',
      humanTag: 'คุณ',
      aiTag: 'AI',
      gameModeLabel: 'โหมด',
      unitsLabel: 'ยูนิตเริ่มต้น',
      techLabel: 'ระดับเทค',
      optBases: 'ฐานทัพ',
      optCrates: 'กล่องสุ่ม',
      optBridgeDestroy: 'ทำลายสะพานได้',
      optBuildOffAlly: 'สร้างต่อจากพันธมิตร',
      optFogOfWar: 'หมอกสงคราม',
      optMultiEngineer: 'วิศวกรหลายคน',
      optHarvesterTruce: 'สงบศึกรถเก็บแร่',
      optAlliesAllowed: 'อนุญาตพันธมิตร',
      favoritesOnly: 'รายการโปรด',
      needAiToLaunch: 'โปรดเพิ่มคู่ต่อสู้ AI อย่างน้อย 1 ฝ่ายก่อนเริ่มศึกประลอง',
      selectMapHeading: 'แผนที่ศึกประลอง',
      filterLocalMaps: 'กรองแผนที่ในเครื่อง…',
      browseMapBtn: 'เลือกไฟล์ .map…',
      generateMapBtn: 'สุ่มสร้างแผนที่',
      noMapSelected: 'โปรดเลือกหรือสุ่มสร้างแผนที่ในเครื่องก่อนเริ่มศึกประลอง',
      noLocalMapsFound: 'ยังไม่พบไฟล์ .map/.yrm ในเครื่อง กดสุ่มสร้างแผนที่หรือเลือกไฟล์ด้วยตนเอง',
      sourceGenerated: 'สุ่มสร้าง',
      sourceVeraMaps: 'แผนที่ VERA',
      sourceRetail: 'ต้นฉบับ',
      sourceCustom: 'กำหนดเอง',
      randomMapTitle: 'สุ่มสร้างแผนที่',
      tabOptions: 'ตัวเลือกการสร้าง',
      tabShareCode: 'รหัสแชร์ VR1',
      seedLabel: 'ค่า Seed (0–65535)',
      playersLabel: 'จำนวนผู้เล่น',
      sizeLabel: 'ขนาดแผนที่',
      mapTypeLabel: 'ประเภทภูมิประเทศ',
      theaterLabel: 'สภาพภูมิอากาศ',
      fairStartsLabel: 'จุดเกิดสมดุล',
      generateActionBtn: 'สร้างแผนที่',
      generatingBtn: 'กำลังสร้าง…',
      stockYrName: "Yuri's Revenge ต้นฉบับ (ไม่ใช้ม็อด)",
      stockYrDesc: 'ไฟล์ rulesmd.ini / artmd.ini ต้นฉบับไม่ดัดแปลง — จำเป็นสำหรับห้องจัดอันดับทางการ',
      modsUnavailable: 'โฟลเดอร์ Mods ไม่พร้อมใช้งานในขณะนี้ (ไม่พบโฟลเดอร์หรือไดรฟ์ไม่ได้เชื่อมต่อ):',
      rulesBreakdownTitle: 'ตรวจสอบไฟล์กฎของเกม',
      retailStatus: 'ต้นฉบับ',
      changedStatus: 'ดัดแปลง',
      rawProbeToggle: 'JSON ดิบจาก --probe',
      localMapsTab: 'แผนที่ในเครื่อง',
      featuredMapsTab: 'แนะนำ',
      playInSkirmish: 'เล่นในศึกประลอง',
      refreshBtn: 'รีเฟรช',
      openReplayFileBtn: 'เปิดไฟล์รีเพลย์…',
      playableBadge: 'เล่นซ้ำได้',
      diagnosticBadge: 'ข้อมูลวินิจฉัยเท่านั้น',
      noReplaysFound: 'ยังไม่พบไฟล์รีเพลย์ VERA20k ในโฟลเดอร์รีเพลย์ของคุณ',
      customMapsDirLabel: 'โฟลเดอร์แผนที่กำหนดเอง (ไม่บังคับ)',
      reprobeBtn: 'ตรวจสอบใหม่',
      ra2Verified: 'ตรวจสอบ ra2md.mix แล้ว ✓',
      ra2Missing: 'ไม่พบ ra2md.mix',
      appBundleTag: 'แอป macOS',
      exitDiagTitle: 'ข้อมูลวินิจฉัยการทำงาน VERA20k',
      exitReasonLabel: 'สาเหตุที่รายงาน',
      exitLogTailLabel: 'บันทึกเอนจินล่าสุด',
      resultWon: 'ชนะ',
      resultLost: 'แพ้',
      resultDraw: 'เสมอ',
      resultQuit: 'ออกจากเกม',
      resultFailed: 'เริ่มเกมไม่สำเร็จ',
      teamNone: 'ไม่มีทีม',
      teamLabel: (n) => `ทีม ${String.fromCharCode(65 + n)}`,
      hideOnLaunchLabel: 'ซ่อนหน้าต่างลอนเชอร์ขณะเล่น VERA20k',
      launchingTitle: 'กำลังเริ่ม VERA20K',
      launchingSub: 'กำลังโหลดข้อมูลเกมและสลับไปยังหน้าต่าง VERA20k…',
      launchingHandoff: 'กำลังส่งต่อหน้าจอไปยัง VERA20k…',
      cancelLaunchBtn: 'ยกเลิกการเริ่มเกม',
      renderingHdPreview: 'กำลังวาดตัวอย่างแผนที่ HD…',
      hdPreviewTag: 'ตัวอย่างแผนที่ HD',
      expandHdBtn: 'ซูม HD',
    },
    onlineUi: {
      signInBtn: 'เข้าสู่ระบบ',
      signOutBtn: 'ออกจากระบบ',
      playAsGuestBtn: 'เล่นแบบผู้เยี่ยมชม',
      connectingLabel: 'กำลังเชื่อมต่อ…',
      connectedWs: 'เชื่อมต่อสด WS',
      connectedPoll: 'เชื่อมต่อ POLL',
      offlineLabel: 'ออฟไลน์',
      serverUrlLabel: 'URL เซิร์ฟเวอร์ VERA 20000 Online (Cloudflare)',
      authTitle: 'VERA 20000 Online — Cloudflare ล็อบบี้ v4',
      tabSignIn: 'เข้าสู่ระบบ',
      tabRegister: 'สร้างบัญชี',
      tabForgot: 'กู้คืนรหัสผ่าน',
      usernameLabel: 'ชื่อผู้บัญชาการ',
      emailLabel: 'อีเมล',
      passwordLabel: 'รหัสผ่าน',
      newPasswordLabel: 'รหัสผ่านใหม่',
      codeLabel: 'รหัสยืนยัน 6 หลัก',
      rememberLabel: 'จำการเข้าสู่ระบบบนคอมพิวเตอร์เครื่องนี้',
      rememberedBtn: (name) => `ดำเนินการต่อในชื่อ ${name}`,
      forgetBtn: 'ลืมบัญชีนี้',
      sendCodeBtn: 'ส่งรหัส',
      verifyBtn: 'ยืนยัน & สร้างบัญชี',
      resetBtn: 'ตั้งรหัสผ่านใหม่',
      chatSignInPrompt: 'เข้าสู่ระบบ VERA 20000 Online (lobby.vera20k.org) เพื่อร่วมแชตสดกับผู้เล่นทั่วโลก',
      onlineLibraryTab: 'คลังออนไลน์',
      loadingCatalog: 'กำลังโหลดรายการแผนที่ออนไลน์จาก lobby.vera20k.org…',
      installedTag: 'ติดตั้งแล้ว ✓',
      downloadingTag: 'กำลังดาวน์โหลด…',
      noLiveRooms: 'ยังไม่มีห้องที่เปิดอยู่ในรุ่น VERA20k ของคุณขณะนี้',
      noWatchMatches: 'ยังไม่มีแมตช์สาธารณะที่เปิดให้ชมสดในขณะนี้',
      noActiveSeason: 'ยังไม่มีซีซันจัดอันดับที่กำลังดำเนินการบน lobby.vera20k.org',
      addBuddy: 'เพิ่มเพื่อน',
      removeBuddy: 'ลบเพื่อน',
      games24h: (n) => `${n} เกม / 24 ชม.`,
    },
    teamTools: {
      quickTeamSetup: 'จัดทีมด่วน',
      bulkSeatActions: 'จัดการที่นั่งทั้งหมด',
      quickTeamsHeading: 'ทีมสำเร็จรูป',
      teamStarts: 'จุดเกิดตามทีม',
      teamColors: 'สีตามทีม',
      balanceTeams: 'เกลี่ยทีมให้สมดุล',
      playersVsAi: 'ผู้เล่น ปะทะ AI',
      aiTeamsN: (n) => `แบ่ง AI เป็น ${n} ทีม`,
      freeForAll: 'ตะลุมบอน',
      fillEasyAi: 'เติม AI ง่ายจนเต็ม',
      fillNormalAi: 'เติม AI ปกติจนเต็ม',
      fillHardAi: 'เติม AI โหดเหี้ยมจนเต็ม',
      fillRandomAi: 'เติม AI สุ่มระดับจนเต็ม',
      add4Ai: '+4 AI (จุดเกิดอัตโนมัติ)',
      add8Ai: '+8 AI (จุดเกิดอัตโนมัติ)',
      closeAllOpen: 'ปิดที่นั่งว่างทั้งหมด',
      openClosed: 'เปิดที่นั่งที่ปิดไว้',
      removeAllAi: 'ลบ AI ทั้งหมด',
      closedSeatsBadge: (n) => `ปิด ${n} ที่นั่ง`,
      refusals: {
        twoTeamsNeeded: 'ต้องมีอย่างน้อย 2 ทีม',
        noPlayers: 'ไม่มีผู้เล่น',
        noAi: 'ไม่มี AI',
        fewAi: (n) => `ต้องมี AI อย่างน้อย ${n}`,
        noFreeTeam: 'จำนวนทีมไม่พอ',
        modeNeedsTeams: 'โหมดนี้ต้องแบ่งทีม',
      },
    },
    maps: {
      heck: {
        name: 'Heck Freezes Over',
        author: 'Westwood · YR ทางการ',
        desc: 'แอ่งน้ำแข็งสมมาตรสำหรับ 8 ผู้เล่น คั่นด้วยสันเขาหิมะและแหล่งแร่เพชรตรงกลาง สมรภูมิ 4v4 ยอดนิยม',
      },
      bayofpigs: {
        name: 'อ่าวหมู (Bay of Pigs)',
        author: 'Westwood · YR ทางการ',
        desc: 'ท่าเรือชายฝั่งยามพลบค่ำ เชื่อมด้วยสะพานแขวนเหล็กและร่องน้ำลึก ชิงความได้เปรียบที่ท่าเรือและแท่นขุดน้ำมันกลางแผนที่',
      },
      tourofegypt: {
        name: 'ทัวร์อียิปต์ (Tour of Egypt)',
        author: 'Westwood · YR ทางการ',
        desc: 'ที่ราบสูงหุบเขาและโอเอซิสกลางทะเลทรายพร้อมหุบเขาแร่คริสตัล เกมบุกรถถังรวดเร็วและการโอบล้อมด้านข้าง',
      },
      tourneyb: {
        name: 'แผนที่ทัวร์นาเมนต์ทางการ B',
        author: 'ชุดแผนที่จัดอันดับ VERA20k',
        desc: 'สมรภูมิทัวร์นาเมนต์ 1v1 ที่สมดุล พร้อมแท่นขุดน้ำมันสมมาตร เส้นทางขยายฐานชัดเจน และแนวโจมตีชายฝั่ง',
      },
      arctic30: {
        name: 'อาร์กติกเซอร์เคิล 30',
        author: 'ชุมชน VERA20k',
        desc: 'สมรภูมิวงแหวนขนาดยักษ์สำหรับผู้บัญชาการ 30 ฝ่ายรอบทะเลน้ำแข็งและสะพานน้ำแข็ง 16 แห่ง สร้างเพื่อเอนจิน 20,000 ยูนิตของ VERA20k',
      },
      survival5: {
        name: 'ป้อมปราการเอาชีวิตรอด 5.0',
        author: 'FlyingZ · คลังแผนที่',
        desc: 'ป้องกันป้อมปราการกลางจากคลื่นกองพลยานเกราะ VERA AI ระดับโหดเหี้ยม ฝูงเรือเหาะคิรอฟ และอาวุธพิเศษอย่างไม่หยุดยั้ง',
      },
      countryswing: {
        name: 'Country Swing',
        author: 'Westwood · YR ทางการ',
        desc: 'แผนที่คลาสสิก 4 ผู้เล่นจังหวะเร็ว ชิงทุ่งแร่เพชรกลางแผนที่และโอบล้อมด้วยยานเกราะในพื้นที่เปิด',
      },
      southpacific: {
        name: 'แปซิฟิกใต้ (South Pacific)',
        author: 'Westwood · YR ทางการ',
        desc: 'หมู่เกาะสำหรับผู้บัญชาการ 6 ฝ่าย ผสานการยกพลขึ้นบก กองเรือบรรทุกเครื่องบิน และการชิงเกาะแร่สำคัญ',
      },
    },
  },

  vi: {
    langButton: 'VI',
    orbitHint: 'Kéo địa cầu để xoay · Cuộn chuột để thu phóng · Nhấp đúp để đặt lại',
    orbitView: 'Góc Nhìn Quỹ Đạo',
    showUi: 'Hiện Giao Diện',
    online: 'TRỰC TUYẾN',
    euRelay: 'TRẠM EU',
    officialPin: 'CHUẨN CHÍNH THỨC ✓',
    nav: {
      campaign: 'CHIẾN DỊCH',
      skirmish: 'GIAO TRANH',
      multiplayer: 'NHIỀU NGƯỜI CHƠI',
      custom: 'PHÒNG TÙY CHỌN',
      library: 'THƯ VIỆN',
      replays: 'PHÁT LẠI',
    },
    subNav: {
      lobbies: 'PHÒNG MỞ',
      quickmatch: 'ĐẤU NHANH',
      watch: 'XEM TRỰC TIẾP (2)',
      leaderboard: 'BẢNG XẾP HẠNG',
      profile: 'HỒ SƠ',
      activeRoom: 'PHÒNG HIỆN TẠI',
      maps: 'BẢN ĐỒ',
      badges: 'HUY HIỆU',
      mods: 'BẢN MOD & --PROBE',
      replays: 'PHÁT LẠI GẦN ĐÂY',
      campaign: 'CHIẾN DỊCH ĐỒNG MINH & XÔ VIẾT',
      skirmish: 'GIAO TRANH NGOẠI TUYẾN',
    },
    openLobbies: {
      title: 'DANH SÁCH PHÒNG MỞ',
      subtitle: 'Duyệt các phòng chơi VERA20K đang mở, luồng phát trực tiếp và những trận chiến đang diễn ra',
      hideFull: 'Ẩn phòng đầy',
      hideLocked: 'Ẩn phòng khóa',
      filterPlaceholder: 'Lọc danh sách phòng mở (↑↓ để duyệt)',
      allLobbies: 'Tất cả phòng',
      openRooms: 'Phòng trống',
      rankedOnly: 'Chỉ xếp hạng',
      watchLive: 'Xem trực tiếp',
      runningQueue: 'Đang đấu (Hàng chờ)',
      colMap: 'BẢN ĐỒ',
      colLobby: 'PHÒNG',
      colHost: 'CHỦ PHÒNG',
      colPing: 'PING',
      noMatch: 'Không có phòng mở nào khớp với bộ lọc của bạn.',
      tabMap: 'BẢN ĐỒ',
      tabRules: 'LUẬT / MOD',
      playersWord: 'người chơi',
      rankedS4: 'Xếp hạng Mùa 4',
      officialRuleset: 'Bộ luật YR 1.001 chính thức',
      protocolPin: 'Mã kiểm chứng luật chơi Giao thức v4',
      spawnsOn: 'Vị trí xuất phát: Bật',
      spawnsOff: 'Vị trí xuất phát: Tắt',
      lobbyHeading: 'PHÒNG CHỜ',
      openSlot: 'Chỗ trống',
      returnToLobby: 'QUAY LẠI PHÒNG',
      joinLobby: 'VÀO PHÒNG',
      requiresMod: 'YÊU CẦU MOD',
      watchStream: 'XEM TRỰC TIẾP',
      leaveQueue: 'RỜI HÀNG CHỜ',
      queueForMatch: 'XẾP HÀNG CHỜ ĐẤU',
      createLobby: 'TẠO PHÒNG',
      spectate: 'XEM ĐẤU',
      kbdHint: '↑↓ DUYỆT · ENTER VÀO PHÒNG',
      badgeLive: 'TRỰC TIẾP',
      badgeQueued: 'ĐANG CHỜ',
      badgeSeated: 'ĐÃ VÀO CHỖ',
    },
    room: {
      visitLobbies: '← Xem danh sách phòng mở',
      teams2: '2 Đội',
      teams3: '3 Đội',
      teams4: '4 Đội',
      ffa: 'Trận Chiến Tự Do',
      maxN: (n) => `Tối đa ${n}`,
      balanceOs: '⚖ Cân bằng theo OS',
      teamStarts: 'Vị trí theo đội',
      teamColors: 'Màu theo đội',
      avgOs: 'OS TB',
      joinTeam: (title) => `Vào ${title}`,
      openSlot: 'Chỗ trống',
      takeSeat: 'Ngồi vào chỗ',
      hostBadge: 'CHỦ PHÒNG',
      autoStart: 'Auto',
      spectators: 'Khán giả:',
      none: 'Không có',
      moveToSpec: 'Chuyển sang khán giả',
      takeOpenSeat: 'Vào chỗ trống',
      startsHint: 'Nhấp số trên bản đồ để chọn vị trí',
      changeMap: 'Đổi bản đồ',
      matchOptions: 'Tùy chọn trận đấu',
      allVerified: (n) => `Đã xác minh cả ${n} người ✓`,
      gameSpeed: 'Tốc độ trận',
      credits: 'Ngân quỹ',
      optShortGame: 'Trận đánh nhanh',
      optSuperweapons: 'Siêu vũ khí',
      optMcvRepacks: 'Thu gọn xe MCV',
      optNoHarv: 'Không tự tấn công xe khai thác',
      optExtraUpgradeCrates: 'Thùng nâng cấp thêm',
      upgradeCrateLimit: 'Giới hạn thùng nâng cấp',
      upgradeCrateLimitOff: 'Tắt',
      optTerrainDeform: 'Biến dạng địa hình',
      optBuildingQueue: 'Hàng chờ xây công trình',
      startMatch: 'BẮT ĐẦU TRẬN',
      leaveLobby: 'RỜI PHÒNG',
      relayReady: 'TRẠM TRUNG ÂU · 19ms · VERA20K -SPAWN SẴN SÀNG',
      teamTitle: (n) => `Đội ${n}`,
      tabOptions: 'Tùy chọn',
      tabRules: 'Cấm & Luật',
      bansHeading: 'Lệnh cấm trong phòng VERA',
      banNoYuri: 'Cấm Yuri',
      banNoFrance: 'Cấm Pháp',
      banNoSpy: 'Cấm Gián điệp',
      banNoStolenTech: 'Cấm ăn cắp công nghệ',
      hostRulesHeading: 'Luật chủ phòng VERA',
      superweaponLimit: 'Giới hạn siêu vũ khí',
      swLimitOff: 'Tắt',
      allowSpectators: 'Cho phép khán giả',
      watchingLabel: 'Xem trực tiếp',
      watchLive: 'Trực tiếp (0s)',
      watchDelayed: 'Trễ (2 phút)',
      watchOff: 'Tắt',
      joinQueue: 'Vào hàng chờ',
      leaveQueue: 'Rời hàng chờ',
      queueLabel: 'Hàng chờ:',
      kick: 'Đuổi khỏi phòng',
      kickBan5m: 'Đuổi & cấm (5 phút)',
      sharedBases: 'Căn cứ chung',
      tooManyStarts: (needed, mapCap) => `Cần ${needed} vị trí (bản đồ có ${mapCap})`,
    },
    quickMatch: {
      title: 'ĐẤU NHANH XẾP HẠNG',
      subtitle: "Đấu hạng 1v1 tự động · Bộ luật Yuri's Revenge 1.001 chính thức",
      seasonBadge: 'ĐẤU HẠNG · 1v1',
      osHeading: 'Ghép Trận OpenSkill (OS)',
      osDesc: 'Ghép cặp trong ngưỡng 60% cơ hội thắng, mở rộng dần sau 60 giây tìm kiếm.',
      yourOs: 'OS CỦA BẠN',
      preferredCountry: 'Quốc gia ưu tiên',
      preferredColor: 'Màu sắc ưu tiên',
      change: 'Đổi',
      searching: (p) => (p != null ? `Đang tìm đối thủ xếp hạng (${p} người đang chờ)…` : 'Đang tìm đối thủ xếp hạng…'),
      cancel: 'Hủy',
      simulateFound: 'Mô phỏng ghép trận',
      findMatch: 'TÌM TRẬN XẾP HẠNG',
      poolTitle: 'BẢN ĐỒ 1v1 CHÍNH THỨC',
      poolMaps: 'Tournament Map B · Tour of Egypt · Country Swing',
      installCheck: 'Kiểm tra cài đặt',
      inQueue: 'Người chơi trong hàng chờ',
      searchingCount: (n) => `${n} đang tìm`,
      streamDelay: 'Độ trễ luồng khán giả',
      delayRanked: '120 giây (Xếp hạng)',
    },
    watch: {
      title: 'XEM TRẬN ĐẤU TRỰC TIẾP',
      subtitle: 'Luồng lệnh tất định truyền trực tiếp từ máy chủ tiếp vận VERA20K',
      live0s: '● TRỰC TIẾP 0s',
      delay2m: '● TRỄ 2 PHÚT',
      watchersWord: 'người xem',
      watchBtn: 'XEM',
    },
    leaderboard: {
      title: 'BẢNG XẾP HẠNG',
      subtitle: 'Xếp hạng OpenSkill toàn cầu (OS = μ − σ) cho Đấu Nhanh & phòng đội xếp hạng',
      searchPlaceholder: 'Tìm chỉ huy…',
      trend: 'Xu hướng 13 trận',
      colRank: 'HẠNG',
      colCommander: 'CHỈ HUY',
      colOs: 'ĐIỂM OS',
      colWl: 'THẮNG – THUA',
      colWinPct: 'TỈ LỆ THẮNG',
    },
    library: {
      mapsTitle: 'THƯ VIỆN BẢN ĐỒ TRỰC TUYẾN',
      mapsSubtitle: 'Bản đồ xác thực SHA-256 tải thẳng vào thư mục Maps của VERA',
      mapsSearch: 'Tìm bản đồ hoặc địa hình…',
      useInRoom: 'Dùng trong phòng',
      download: 'Tải xuống',
      modsTitle: 'BẢN MOD & XÁC MINH LUẬT',
      modsSubtitle: 'Chuyển đổi bản mod đã cài và kiểm tra mã tương thích trực tiếp qua vera20k --probe',
      activeBadge: '● ĐANG BẬT',
      activeBtn: 'Đang dùng',
      selectBtn: 'Chọn',
      probeOutputTitle: 'Kết quả vera20k --probe',
      rerunProbe: 'Chạy lại Probe',
      probeLiveTag: 'ENGINE THỰC TẾ',
      probeDemoTag: 'DỮ LIỆU MẪU',
    },
    replays: {
      title: 'PHÁT LẠI GẦN ĐÂY',
      subtitle: 'Bản ghi trận đấu trên máy kèm bản chụp luật INI đã xác thực — mở ở chế độ Quan sát',
      watchBtn: 'Xem phát lại',
      victory: 'Chiến thắng',
      defeat: 'Thất bại',
    },
    campaign: {
      title: 'CHIẾN DỊCH',
      subtitle: "Chiến dịch Đồng Minh & Xô Viết trong Yuri's Revenge trên toàn cầu (khởi chạy qua vera20k -SPAWN)",
      alliedTag: 'QUÂN ĐỒNG MINH',
      alliedTitle: 'Dịch Chuyển Thời Gian & Chiến Dịch Đồng Minh',
      alliedDesc: 'Bảo vệ đảo Alcatraz, phá hủy Tháp Tâm Linh của Yuri và chỉ huy sư đoàn Lăng Kính & Thời Không trên toàn thế giới.',
      alliedBtn: 'BẮT ĐẦU CHIẾN DỊCH ĐỒNG MINH',
      sovietTag: 'LIÊN XÔ',
      sovietTitle: 'Cách Mạng Đỏ & Chiến Dịch Xô Viết',
      sovietDesc: 'Chiếm Cỗ Máy Thời Gian và nghiền nát quân đoàn Yuri bằng Khinh Khí Cầu Kirov và Xe Tăng Tận Thế khắp hoàn cầu.',
      sovietBtn: 'BẮT ĐẦU CHIẾN DỊCH XÔ VIẾT',
    },
    skirmish: {
      title: 'GIAO TRANH NGOẠI TUYẾN',
      subtitle: 'Hỗ trợ tới 120 phe ngoại tuyến đấu với VERA AI thích ứng hoặc AI gốc cổ điển',
      cardTitle: 'Trận Giao Tranh Trên Máy',
      cardDesc: 'Tạo tệp spawn.ini và khởi chạy trực tiếp qua vera20k -SPAWN với luật tùy chỉnh và đối thủ máy.',
      launchSkirmishBtn: 'BẮT ĐẦU GIAO TRANH',
      launchDirectBtn: 'MỞ TRỰC TIẾP VERA20K',
      goLobbiesBtn: 'DANH SÁCH PHÒNG MỞ',
    },
    chat: {
      lobbyTab: 'VERA20K Trực Tuyến',
      roomTab: 'Chat Phòng',
      prefixLobby: '[Sảnh]',
      prefixRoom: '[Phòng]',
      placeholder: 'Nhấn Enter để chat hoặc / để nhập lệnh',
      transLabel: (l) => `Dịch: ${l}`,
      onlineCommanders: 'Chỉ huy trực tuyến',
      filterCommanders: 'Lọc chỉ huy…',
      seatedPrefix: 'Trong phòng:',
      returnLink: 'Quay lại →',
    },
    settings: {
      title: 'Tài Khoản & Cài Đặt Engine VERA20k',
      guestSession: 'Phiên khách',
      signIn: 'Đăng nhập',
      guestMode: 'Chế độ khách',
      veraBinLabel: 'Tệp thực thi VERA20k (vera20k / vera20k.exe)',
      ra2DirLabel: "Thư mục Yuri's Revenge gốc (ra2_dir)",
      browse: 'Chọn…',
      autoDetect: 'Tự động dò',
      engineStatusReady: 'Engine sẵn sàng cho -SPAWN & --probe ✓',
      engineStatusMissing: 'Hãy chọn tệp vera20k và thư mục ra2_dir để vào trận thật',
      launchDirect: 'Mở VERA20k',
      done: 'Lưu & Đóng',
    },
    modals: {
      createTitle: 'Tạo Phòng Nhiều Người Chơi',
      lobbyName: 'Tên phòng',
      mode: 'Chế độ',
      maxPlayers: 'Số người tối đa',
      watching: 'Khán giả xem',
      passwordOpt: 'Mật khẩu (tùy chọn)',
      publicPlaceholder: 'Công khai',
      rankedCheck: 'Tính điểm xếp hạng khi các đội cân bằng',
      cancel: 'Hủy',
      createBtn: 'Tạo phòng',
      chooseMapTitle: 'Chọn Bản Đồ',
      shareCode: 'Mã chia sẻ:',
      randomMapBtn: 'Tạo bản đồ ngẫu nhiên',
      close: 'Đóng',
      cmdPlaceholder: 'Chuyển nhanh tới phòng, màn hình hoặc lệnh…',
    },
    countries: {
      Random: 'Ngẫu nhiên',
      America: 'Mỹ',
      Korea: 'Hàn Quốc',
      France: 'Pháp',
      Germany: 'Đức',
      'Great Britain': 'Anh Quốc',
      Iraq: 'Irắc',
      Libya: 'Libya',
      Cuba: 'Cuba',
      Russia: 'Nga',
      Yuri: 'Yuri',
    },
    colors: {
      Gold: 'Vàng kim',
      Crimson: 'Đỏ thẫm',
      Azure: 'Xanh thiên thanh',
      Emerald: 'Xanh ngọc lục bảo',
      Orange: 'Cam',
      Cyan: 'Xanh lơ',
      Violet: 'Tím',
      Rose: 'Hồng',
    },
    badges: {
      'Commander in Chief': 'Tổng Tư Lệnh',
      'Commander-in-Chief': 'Tổng Tư Lệnh',
      'Five-Star General': 'Thống Tướng',
      General: 'Tướng',
      'Brigadier General': 'Chuẩn Tướng',
      Brigadier: 'Chuẩn Tướng',
      Colonel: 'Đại Tá',
      Major: 'Thiếu Tá',
      Lieutenant: 'Trung Úy',
      Sergeant: 'Trung Sĩ',
      Corporal: 'Hạ Sĩ',
      Private: 'Binh Nhì',
      AI: 'AI',
    },
    theaters: {
      Snow: 'Tuyết',
      Urban: 'Đô thị',
      NewUrban: 'Đô thị mới',
      Desert: 'Sa mạc',
      Lunar: 'Mặt Trăng',
      Temperate: 'Ôn đới',
    },
    gameModes: {
      1: 'Trận Chiến',
      2: 'Trận Chiến Tự Do',
      3: 'Hợp Tác',
      4: 'Đại Liên Minh',
      5: 'Chiếm Của Cải',
      6: 'Chiếm Đất',
      7: 'Cối Xay Thịt',
      8: 'Hải Chiến',
      9: 'Liên Minh Đồng Đội',
    },
    engineUi: {
      runningLabel: (pid) => `VERA20k đang chạy · PID ${pid}`,
      stopBtn: 'Dừng',
      difficulty: 'Độ khó',
      diffEasy: 'Dễ',
      diffNormal: 'Bình thường',
      diffBrutal: 'Tàn khốc',
      missionBriefing: 'CHỈ THỊ NHIỆM VỤ',
      launchMissionBtn: 'BẮT ĐẦU NHIỆM VỤ',
      noProbeCampaignHint: 'Chạy --probe trong Cài đặt để tải toàn bộ màn chơi và chỉ thị từ tệp game gốc.',
      seatsHeading: 'CHỈ HUY & VỊ TRÍ MÁY (AI)',
      addAiBtn: '+ Thêm AI',
      humanTag: 'BẠN',
      aiTag: 'MÁY',
      gameModeLabel: 'Chế độ',
      unitsLabel: 'Quân đầu trận',
      techLabel: 'Cấp công nghệ',
      optBases: 'Căn cứ',
      optCrates: 'Hòm tiếp tế',
      optBridgeDestroy: 'Phá hủy cầu',
      optBuildOffAlly: 'Xây cạnh đồng minh',
      optFogOfWar: 'Sương mù chiến tranh',
      optMultiEngineer: 'Nhiều kỹ sư',
      optHarvesterTruce: 'Đình chiến xe khai thác',
      optAlliesAllowed: 'Cho phép liên minh',
      favoritesOnly: 'Yêu thích',
      needAiToLaunch: 'Hãy thêm ít nhất một đối thủ AI trước khi bắt đầu Giao tranh.',
      selectMapHeading: 'BẢN ĐỒ GIAO TRANH',
      filterLocalMaps: 'Lọc bản đồ trên máy…',
      browseMapBtn: 'Chọn tệp .map…',
      generateMapBtn: 'Tạo bản đồ ngẫu nhiên',
      noMapSelected: 'Hãy chọn hoặc tạo một bản đồ trên máy để bắt đầu Giao tranh.',
      noLocalMapsFound: 'Chưa tìm thấy tệp .map/.yrm trên máy. Hãy tạo bản đồ ngẫu nhiên hoặc chọn tệp.',
      sourceGenerated: 'Tự tạo',
      sourceVeraMaps: 'Bản đồ VERA',
      sourceRetail: 'Bản gốc',
      sourceCustom: 'Tùy chỉnh',
      randomMapTitle: 'Tạo Bản Đồ Ngẫu Nhiên',
      tabOptions: 'Tùy chọn tạo',
      tabShareCode: 'Mã chia sẻ VR1',
      seedLabel: 'Hạt giống (0–65535)',
      playersLabel: 'Số người chơi',
      sizeLabel: 'Kích thước bản đồ',
      mapTypeLabel: 'Địa hình',
      theaterLabel: 'Khí hậu chiến trường',
      fairStartsLabel: 'Vị trí xuất phát cân bằng',
      generateActionBtn: 'Tạo bản đồ',
      generatingBtn: 'Đang tạo…',
      stockYrName: "Yuri's Revenge Gốc (Không Mod)",
      stockYrDesc: 'Tệp rulesmd.ini / artmd.ini gốc nguyên bản — bắt buộc cho các phòng xếp hạng chính thức.',
      modsUnavailable: 'Thư mục Mods hiện không khả dụng (chưa có hoặc ổ đĩa chưa gắn):',
      rulesBreakdownTitle: 'XÁC MINH TỆP LUẬT TRÒ CHƠI',
      retailStatus: 'Nguyên bản',
      changedStatus: 'Đã sửa đổi',
      rawProbeToggle: 'JSON gốc từ --probe',
      localMapsTab: 'Bản đồ trên máy',
      featuredMapsTab: 'Nổi bật',
      playInSkirmish: 'Chơi Giao tranh',
      refreshBtn: 'Làm mới',
      openReplayFileBtn: 'Mở tệp phát lại…',
      playableBadge: 'Xem được',
      diagnosticBadge: 'Chỉ chẩn đoán',
      noReplaysFound: 'Chưa có tệp phát lại VERA20k nào trong thư mục replays.',
      customMapsDirLabel: 'Thư mục bản đồ riêng (tùy chọn)',
      reprobeBtn: 'Quét lại',
      ra2Verified: 'Đã xác minh ra2md.mix ✓',
      ra2Missing: 'Không tìm thấy ra2md.mix',
      appBundleTag: 'Gói ứng dụng macOS',
      exitDiagTitle: 'Chẩn Đoán Khởi Chạy VERA20k',
      exitReasonLabel: 'Nguyên nhân ghi nhận',
      exitLogTailLabel: 'Nhật ký Engine gần nhất',
      resultWon: 'Chiến thắng',
      resultLost: 'Thất bại',
      resultDraw: 'Hòa',
      resultQuit: 'Đã thoát',
      resultFailed: 'Khởi chạy thất bại',
      teamNone: 'Không đội',
      teamLabel: (n) => `Đội ${String.fromCharCode(65 + n)}`,
      hideOnLaunchLabel: 'Ẩn cửa sổ trình khởi chạy khi VERA20k đang chạy',
      launchingTitle: 'ĐANG KHỞI CHẠY VERA20K',
      launchingSub: 'Đang nạp tài nguyên trò chơi và chuyển sang cửa sổ VERA20k…',
      launchingHandoff: 'Đang chuyển tiêu điểm sang VERA20k…',
      cancelLaunchBtn: 'Hủy khởi chạy',
      renderingHdPreview: 'Đang dựng ảnh xem trước HD…',
      hdPreviewTag: 'XEM TRƯỚC HD TỪ ENGINE',
      expandHdBtn: 'Phóng to HD',
    },
    onlineUi: {
      signInBtn: 'Đăng nhập',
      signOutBtn: 'Đăng xuất',
      playAsGuestBtn: 'Chơi với tư cách khách',
      connectingLabel: 'Đang kết nối…',
      connectedWs: 'TRỰC TIẾP WS',
      connectedPoll: 'TRỰC TIẾP POLL',
      offlineLabel: 'NGOẠI TUYẾN',
      serverUrlLabel: 'Địa chỉ máy chủ VERA 20000 Online (Cloudflare)',
      authTitle: 'VERA 20000 Online — Sảnh Cloudflare v4',
      tabSignIn: 'Đăng nhập',
      tabRegister: 'Tạo tài khoản',
      tabForgot: 'Khôi phục',
      usernameLabel: 'Tên chỉ huy',
      emailLabel: 'Địa chỉ Email',
      passwordLabel: 'Mật khẩu',
      newPasswordLabel: 'Mật khẩu mới',
      codeLabel: 'Mã xác nhận 6 chữ số',
      rememberLabel: 'Ghi nhớ đăng nhập trên máy tính này',
      rememberedBtn: (name) => `Tiếp tục với tên ${name}`,
      forgetBtn: 'Xóa ghi nhớ',
      sendCodeBtn: 'Gửi mã',
      verifyBtn: 'Xác minh & Tạo',
      resetBtn: 'Đặt lại mật khẩu',
      chatSignInPrompt: 'Đăng nhập VERA 20000 Online (lobby.vera20k.org) để tham gia kênh chat toàn cầu trực tiếp.',
      onlineLibraryTab: 'Thư viện trực tuyến',
      loadingCatalog: 'Đang tải danh mục bản đồ trực tuyến từ lobby.vera20k.org…',
      installedTag: 'Đã cài đặt ✓',
      downloadingTag: 'Đang tải…',
      noLiveRooms: 'Hiện không có phòng mở nào khớp phiên bản VERA20k của bạn.',
      noWatchMatches: 'Hiện không có trận đấu công khai nào đang diễn ra để xem.',
      noActiveSeason: 'Hiện chưa có mùa giải xếp hạng nào đang mở trên lobby.vera20k.org.',
      addBuddy: 'Kết bạn',
      removeBuddy: 'Xóa bạn',
      games24h: (n) => `${n} trận / 24h`,
    },
    teamTools: {
      quickTeamSetup: 'Chia đội nhanh',
      bulkSeatActions: 'Tất cả chỗ',
      quickTeamsHeading: 'Đội có sẵn',
      teamStarts: 'Vị trí theo đội',
      teamColors: 'Màu theo đội',
      balanceTeams: 'Cân bằng các đội',
      playersVsAi: 'Người chơi đấu AI',
      aiTeamsN: (n) => `Chia AI thành ${n} đội`,
      freeForAll: 'Trận chiến tự do',
      fillEasyAi: 'Lấp đầy bằng AI Dễ',
      fillNormalAi: 'Lấp đầy bằng AI Bình thường',
      fillHardAi: 'Lấp đầy bằng AI Tàn khốc',
      fillRandomAi: 'Lấp đầy bằng AI Ngẫu nhiên',
      add4Ai: '+4 AI (Vị trí tự động)',
      add8Ai: '+8 AI (Vị trí tự động)',
      closeAllOpen: 'Đóng mọi chỗ trống',
      openClosed: 'Mở lại chỗ đã đóng',
      removeAllAi: 'Xóa toàn bộ AI',
      closedSeatsBadge: (n) => `Đã đóng ${n}`,
      refusals: {
        twoTeamsNeeded: 'cần ít nhất 2 đội',
        noPlayers: 'không có người chơi',
        noAi: 'không có AI',
        fewAi: (n) => `cần ít nhất ${n} AI`,
        noFreeTeam: 'không đủ số đội',
        modeNeedsTeams: 'chế độ này cần chia đội',
      },
    },
    maps: {
      heck: {
        name: 'Heck Freezes Over',
        author: 'Westwood · YR Chính thức',
        desc: 'Lòng chảo băng giá đối xứng cho 8 người chơi, ngăn cách bởi các sườn núi tuyết và mỏ đá quý trung tâm. Chiến trường 4v4 kinh điển.',
      },
      bayofpigs: {
        name: 'Vịnh Con Lợn (Bay of Pigs)',
        author: 'Westwood · YR Chính thức',
        desc: 'Bến cảng ven biển lúc hoàng hôn chia cắt bởi cầu treo thép và luồng hải quân sâu. Giành quyền kiểm soát bến tàu và giàn khoan dầu trung tâm.',
      },
      tourofegypt: {
        name: 'Hành Trình Ai Cập (Tour of Egypt)',
        author: 'Westwood · YR Chính thức',
        desc: 'Cao nguyên hẻm núi nắng cháy bao quanh ốc đảo trung tâm và thung lũng quặng pha lê. Đấu tăng tốc độ cao và bọc sườn chớp nhoáng.',
      },
      tourneyb: {
        name: 'Bản Đồ Giải Đấu Chính Thức B',
        author: 'Nhóm Bản Đồ Xếp Hạng VERA20k',
        desc: 'Chiến trường giải đấu 1v1 cân bằng với giàn khoan dầu đối xứng, tuyến mở rộng mỏ rõ ràng và hành lang quấy rối ven biển.',
      },
      arctic30: {
        name: 'Vòng Bắc Cực 30',
        author: 'Cộng Đồng VERA20k',
        desc: 'Chiến trường vòng tròn khổng lồ cho 30 chỉ huy quanh biển băng với 16 cầu băng. Thiết kế riêng cho engine 20.000 đơn vị của VERA20k.',
      },
      survival5: {
        name: 'Pháo Đài Sinh Tồn 5.0',
        author: 'FlyingZ · Thư viện',
        desc: 'Tử thủ thành trì trung tâm trước từng đợt tấn công dồn dập của sư đoàn thiết giáp VERA AI Tàn khốc, hạm đội Kirov và siêu vũ khí.',
      },
      countryswing: {
        name: 'Country Swing',
        author: 'Westwood · YR Chính thức',
        desc: 'Bản đồ cổ điển 4 người nhịp độ nhanh với bãi đá quý giữa bản đồ và những pha cơ giới bọc sườn trên địa hình mở.',
      },
      southpacific: {
        name: 'Nam Thái Bình Dương (South Pacific)',
        author: 'Westwood · YR Chính thức',
        desc: 'Quần đảo cho 6 chỉ huy kết hợp đổ bộ đường biển, tàu sân bay và tranh chấp các đảo san hô giàu tài nguyên.',
      },
    },
  },
};
