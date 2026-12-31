export type UiLang =
  | 'en'
  | 'zh-CN'
  | 'zh-TW'
  | 'de'
  | 'es'
  | 'pt-BR'
  | 'ru'
  | 'ko'
  | 'ar'
  | 'th'
  | 'vi'
  | 'tr'
  | 'sv';

export const DEFAULT_UI_LANG: UiLang = 'en';

export const UI_LANG_OPTIONS: ReadonlyArray<{
  code: UiLang;
  shortLabel: string;
  nativeLabel: string;
  englishName: string;
}> = [
  { code: 'en', shortLabel: 'EN', nativeLabel: 'English', englishName: 'English' },
  { code: 'zh-CN', shortLabel: '简中', nativeLabel: '简体中文', englishName: 'Simplified Chinese' },
  { code: 'zh-TW', shortLabel: '繁中', nativeLabel: '繁體中文', englishName: 'Traditional Chinese' },
  { code: 'de', shortLabel: 'DE', nativeLabel: 'Deutsch', englishName: 'German' },
  { code: 'es', shortLabel: 'ES', nativeLabel: 'Español', englishName: 'Spanish' },
  { code: 'pt-BR', shortLabel: 'PT', nativeLabel: 'Português (Brasil)', englishName: 'Portuguese (Brazil)' },
  { code: 'ru', shortLabel: 'RU', nativeLabel: 'Русский', englishName: 'Russian' },
  { code: 'ko', shortLabel: 'KO', nativeLabel: '한국어', englishName: 'Korean' },
  { code: 'ar', shortLabel: 'AR', nativeLabel: 'العربية', englishName: 'Arabic' },
  { code: 'th', shortLabel: 'ไทย', nativeLabel: 'ไทย', englishName: 'Thai' },
  { code: 'vi', shortLabel: 'VI', nativeLabel: 'Tiếng Việt', englishName: 'Vietnamese' },
  { code: 'tr', shortLabel: 'TR', nativeLabel: 'Türkçe', englishName: 'Turkish' },
  { code: 'sv', shortLabel: 'SV', nativeLabel: 'Svenska', englishName: 'Swedish' },
];

export function normalizeUiLang(raw: string | null | undefined): UiLang | null {
  const s = (raw || '')
    .trim()
    .split(/[.@]/, 1)[0]
    .toLowerCase()
    .replace(/_/g, '-');
  if (!s) return null;
  if (s === 'en' || s.startsWith('en-')) return 'en';
  if (
    s === 'zh-tw' ||
    s === 'zh-hk' ||
    s === 'zh-mo' ||
    s === 'zh-hant' ||
    s.startsWith('zh-hant-') ||
    s.startsWith('zh-tw-') ||
    s.startsWith('zh-hk-') ||
    s.startsWith('zh-mo-')
  ) {
    return 'zh-TW';
  }
  if (s === 'zh' || s === 'zh-cn' || s.startsWith('zh-')) return 'zh-CN';
  if (s === 'de' || s.startsWith('de-')) return 'de';
  if (s === 'es' || s.startsWith('es-')) return 'es';
  if (s === 'pt' || s === 'pt-br' || s.startsWith('pt-')) return 'pt-BR';
  if (s === 'ru' || s.startsWith('ru-')) return 'ru';
  if (s === 'ko' || s.startsWith('ko-')) return 'ko';
  if (s === 'ar' || s.startsWith('ar-')) return 'ar';
  if (s === 'th' || s.startsWith('th-')) return 'th';
  if (s === 'vi' || s.startsWith('vi-')) return 'vi';
  if (s === 'tr' || s.startsWith('tr-')) return 'tr';
  if (s === 'sv' || s.startsWith('sv-')) return 'sv';
  return null;
}

/**
 * Detects the best matching supported UI language from the OS / WebView
 * locale list (`navigator.languages` / `navigator.language`), falling back to
 * `DEFAULT_UI_LANG` (`'en'`) when no preferred locale matches.
 */
export function detectSystemUiLang(locales?: readonly string[] | string | null): UiLang {
  const candidates: string[] = [];
  if (locales !== undefined) {
    if (typeof locales === 'string') {
      candidates.push(locales);
    } else if (Array.isArray(locales)) {
      for (const item of locales) {
        if (typeof item === 'string') candidates.push(item);
      }
    }
  } else if (typeof navigator !== 'undefined') {
    if (Array.isArray(navigator.languages)) {
      for (const item of navigator.languages) {
        if (typeof item === 'string') candidates.push(item);
      }
    }
    if (typeof navigator.language === 'string') {
      candidates.push(navigator.language);
    }
  }
  for (const cand of candidates) {
    const matched = normalizeUiLang(cand);
    if (matched) return matched;
  }
  return DEFAULT_UI_LANG;
}

export interface ExtraLocaleBundle {
  translations: Translations;
  phrases: Record<string, string>;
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
    optComputerTakeover: string;
    computerTakeoverHelp: string;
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
    loading: string;
    unavailable: string;
    seasonLive: (season: number) => string;
    firstMatch: string;
    emptyArchive: string;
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
    skirmishRulesMismatch: string;
    skirmishRulesRefreshing: string;
    skirmishRulesRefreshed: string;
    skirmishRulesRefreshFailed: string;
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
    westEast: string;
    northSouth: string;
    fillEasyAi: string;
    fillNormalAi: string;
    fillHardAi: string;
    fillVeraAi: string;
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
      mapStartsNeeded: string;
      startsAligned: string;
    };
  };
  maps: Record<string, { name: string; author: string; desc: string }>;
}
