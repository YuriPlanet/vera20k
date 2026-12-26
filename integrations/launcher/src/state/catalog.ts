import type { AiDifficultyCode } from '../features/teamTools';

export const ONLINE_COVER_ASSETS = {
  us: '/assets/vera-online-cover-us.webp',
  cn: '/assets/vera-online-cover-cn.webp',
  de: '/assets/vera-online-cover-de.webp',
  th: '/assets/vera-online-cover-th.webp',
  vn: '/assets/vera-online-cover-vn.webp',
} as const;

export function getOnlineCoverForLang(lang: string | null | undefined): string {
  const normalized = (lang || '').trim().toLowerCase().replace(/_/g, '-');
  if (normalized === 'en' || normalized.startsWith('en-')) return ONLINE_COVER_ASSETS.us;
  if (
    normalized === 'zh-cn' ||
    normalized === 'zh-hans' ||
    normalized === 'zh' ||
    normalized.startsWith('zh-cn-') ||
    normalized.startsWith('zh-hans-')
  ) {
    return ONLINE_COVER_ASSETS.cn;
  }
  if (normalized === 'de' || normalized.startsWith('de-')) return ONLINE_COVER_ASSETS.de;
  if (normalized === 'th' || normalized.startsWith('th-')) return ONLINE_COVER_ASSETS.th;
  if (normalized === 'vi' || normalized.startsWith('vi-')) return ONLINE_COVER_ASSETS.vn;
  return ONLINE_COVER_ASSETS.de;
}

export const ART = {
  snow: '/assets/maps/snow.webp',
  urban: '/assets/maps/urban.webp',
  desert: '/assets/maps/desert.webp',
  veralive: '/assets/maps/veralive.webp',
  avatar: '/assets/avatar.jpg',
  onlineCoverLogo: '/assets/vera-online-logo.png',
};

export const COUNTRIES = [
  'Random',
  'America',
  'Korea',
  'France',
  'Germany',
  'Great Britain',
  'Libya',
  'Iraq',
  'Cuba',
  'Russia',
  'Yuri',
] as const;

export type CountryName = (typeof COUNTRIES)[number];

export const PLAYER_COLORS = [
  { name: 'Gold', hex: '#FACC15' },
  { name: 'Crimson', hex: '#EF4444' },
  { name: 'Azure', hex: '#3B82F6' },
  { name: 'Emerald', hex: '#22C55E' },
  { name: 'Orange', hex: '#F97316' },
  { name: 'Cyan', hex: '#22D3EE' },
  { name: 'Violet', hex: '#A855F7' },
  { name: 'Rose', hex: '#F472B6' },
];

export const PROBE_COLOR_HEX: Record<string, string> = {
  Gold: '#FACC15',
  DarkRed: '#EF4444',
  DarkBlue: '#3B82F6',
  DarkGreen: '#22C55E',
  Orange: '#F97316',
  DarkSky: '#22D3EE',
  Purple: '#A855F7',
  Magenta: '#F472B6',
  VeraBurgundy: '#78000E',
  VeraRose: '#FC7789',
  VeraHotPink: '#FF00A8',
  VeraPlum: '#AA0068',
  VeraBrown: '#904E00',
  VeraTan: '#C38150',
  VeraBronze: '#BEB80B',
  VeraLime: '#ABEB00',
  VeraOlive: '#7F8C35',
  VeraNeonGreen: '#06FF00',
  VeraForest: '#027805',
  VeraMint: '#87FFC5',
  VeraSeaGreen: '#23C890',
  VeraTeal: '#009182',
  VeraAzure: '#00A2D7',
  VeraRoyalBlue: '#000AD7',
  VeraNavy: '#16227D',
  VeraSteelBlue: '#075D7D',
  VeraPeriwinkle: '#8792FF',
  VeraViolet: '#6C00FF',
  VeraLavender: '#7A5DAF',
  VeraOrchid: '#DE5AFF',
};

export interface MapEntry {
  id: string;
  scenario: string;
  theater: string;
  capacity: number;
  version: string;
  art: string;
  size: string;
  digest: string;
  installed: boolean;
  spawns: { n: number; x: number; y: number }[];
}

export const MAPS: Record<string, MapEntry> = {
  heck: {
    id: 'heck',
    scenario: 'HECK.MAP',
    theater: 'Snow',
    capacity: 8,
    version: 'v0.4.6',
    art: ART.snow,
    size: '184 KB',
    digest: 'a84c91f0e21b3d4a',
    installed: true,
    spawns: [
      { n: 1, x: 18, y: 24 },
      { n: 2, x: 38, y: 18 },
      { n: 3, x: 64, y: 20 },
      { n: 4, x: 82, y: 28 },
      { n: 5, x: 18, y: 74 },
      { n: 6, x: 38, y: 80 },
      { n: 7, x: 64, y: 80 },
      { n: 8, x: 82, y: 72 },
    ],
  },
  bayofpigs: {
    id: 'bayofpigs',
    scenario: 'BAYOFPG.MAP',
    theater: 'Urban',
    capacity: 8,
    version: 'v0.4.6',
    art: ART.urban,
    size: '158 KB',
    digest: '4d92f8a10c6e55a1',
    installed: true,
    spawns: [
      { n: 1, x: 18, y: 22 },
      { n: 2, x: 32, y: 18 },
      { n: 3, x: 68, y: 18 },
      { n: 4, x: 84, y: 24 },
      { n: 5, x: 18, y: 76 },
      { n: 6, x: 34, y: 82 },
      { n: 7, x: 66, y: 82 },
      { n: 8, x: 84, y: 76 },
    ],
  },
  tourofegypt: {
    id: 'tourofegypt',
    scenario: 'EGYPT.MAP',
    theater: 'Desert',
    capacity: 4,
    version: 'v0.4.6',
    art: ART.desert,
    size: '134 KB',
    digest: '52fe8920a11b64c8',
    installed: true,
    spawns: [
      { n: 1, x: 22, y: 26 },
      { n: 2, x: 78, y: 26 },
      { n: 3, x: 22, y: 74 },
      { n: 4, x: 78, y: 74 },
    ],
  },
  tourneyb: {
    id: 'tourneyb',
    scenario: 'TN02T2.MAP',
    theater: 'Temperate',
    capacity: 2,
    version: 'v0.4.6',
    art: ART.veralive,
    size: '96 KB',
    digest: 'c192d04e771f09b2',
    installed: true,
    spawns: [
      { n: 1, x: 24, y: 30 },
      { n: 2, x: 76, y: 70 },
    ],
  },
  arctic30: {
    id: 'arctic30',
    scenario: 'ARCTIC30.MAP',
    theater: 'Snow',
    capacity: 30,
    version: 'v1.4',
    art: ART.snow,
    size: '612 KB',
    digest: '7f11b20c884a1e09',
    installed: true,
    spawns: [
      { n: 1, x: 50, y: 14 },
      { n: 2, x: 74, y: 20 },
      { n: 3, x: 86, y: 42 },
      { n: 4, x: 82, y: 70 },
      { n: 5, x: 56, y: 86 },
      { n: 6, x: 26, y: 80 },
      { n: 7, x: 14, y: 54 },
      { n: 8, x: 24, y: 24 },
    ],
  },
  survival5: {
    id: 'survival5',
    scenario: 'SURVIVAL5.MAP',
    theater: 'Urban',
    capacity: 8,
    version: 'v5.02',
    art: ART.urban,
    size: '428 KB',
    digest: '99e0a41b2c71d803',
    installed: false,
    spawns: [
      { n: 1, x: 40, y: 42 },
      { n: 2, x: 60, y: 42 },
      { n: 3, x: 40, y: 58 },
      { n: 4, x: 60, y: 58 },
      { n: 5, x: 15, y: 18 },
      { n: 6, x: 85, y: 18 },
      { n: 7, x: 15, y: 82 },
      { n: 8, x: 85, y: 82 },
    ],
  },
  countryswing: {
    id: 'countryswing',
    scenario: 'COUNTRY.MAP',
    theater: 'Temperate',
    capacity: 4,
    version: 'v0.4.6',
    art: ART.veralive,
    size: '112 KB',
    digest: '30ab4419d2ef0c17',
    installed: true,
    spawns: [
      { n: 1, x: 24, y: 24 },
      { n: 2, x: 76, y: 24 },
      { n: 3, x: 24, y: 76 },
      { n: 4, x: 76, y: 76 },
    ],
  },
  southpacific: {
    id: 'southpacific',
    scenario: 'SPACIFIC.MAP',
    theater: 'Desert',
    capacity: 6,
    version: 'v0.4.6',
    art: ART.desert,
    size: '164 KB',
    digest: '61d4029cb33a10ee',
    installed: true,
    spawns: [
      { n: 1, x: 20, y: 24 },
      { n: 2, x: 50, y: 18 },
      { n: 3, x: 80, y: 24 },
      { n: 4, x: 20, y: 76 },
      { n: 5, x: 50, y: 82 },
      { n: 6, x: 80, y: 76 },
    ],
  },
};

export interface PreviewSlot {
  name: string;
  os: number | null;
  color: string;
  badge?: string | number | null;
}

export interface RoomSummary {
  id: string;
  roomId?: string | null;
  status: 'open' | 'watch' | 'running';
  mapId: string;
  rawMapName?: string;
  name: string;
  nameZh: string;
  nameDe?: string;
  host: string;
  format: string;
  mode: string;
  users: number;
  maxUsers: number;
  watchers?: number;
  maxWatchers?: number;
  delaySeconds?: number;
  elapsed?: string;
  ping: number | null;
  region: string;
  locked: boolean;
  ranked: boolean;
  watching: string;
  otherVersion?: boolean;
  version?: string | null;
  mod: string | null;
  odds: string;
  oddsZh: string;
  oddsDe?: string;
  rules: string[];
  rulesZh: string[];
  rulesDe?: string[];
  previewTeams: { title: string; titleZh: string; titleDe?: string; slots: (PreviewSlot | null)[] }[];
  isBotTakeover?: boolean;
}

export const STANDING_BOT_LOBBY_ID = '__verabot-open-lobby__';

export interface StockRoomMode {
  id: number;
  name: string;
  class: 'Battle' | 'FreeForAll' | 'Cooperative' | 'Unholy' | 'ManBattle';
  ui_name_key: string;
  tooltip_key: string;
  override_file: string;
  map_filter: string;
  random_maps_allowed: boolean;
  allies_allowed: boolean;
  must_ally: boolean;
  observers_allowed: boolean;
  shared_start_positions: boolean;
  setup_player_limit: number | null;
  requires_bases: boolean;
}

export const STOCK_ROOM_MODES: readonly StockRoomMode[] = [
  {
    id: 1,
    name: 'Battle',
    class: 'Battle',
    ui_name_key: 'GUI:Battle',
    tooltip_key: 'STT:ModeBattle',
    override_file: 'MPBattleMD.ini',
    map_filter: 'standard',
    random_maps_allowed: true,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 2,
    name: 'FFA',
    class: 'FreeForAll',
    ui_name_key: 'GUI:FreeForAll',
    tooltip_key: 'STT:ModeFreeForAll',
    override_file: 'MPFreeForAllMD.ini',
    map_filter: 'standard',
    random_maps_allowed: true,
    allies_allowed: false,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 3,
    name: 'Cooperative',
    class: 'Cooperative',
    ui_name_key: 'GUI:Cooperative',
    tooltip_key: 'STT:ModeCooperative',
    override_file: 'MPCoopMD.ini',
    map_filter: 'cooperative',
    random_maps_allowed: false,
    allies_allowed: false,
    must_ally: false,
    observers_allowed: false,
    shared_start_positions: true,
    setup_player_limit: 2,
    requires_bases: false,
  },
  {
    id: 4,
    name: 'Unholy Alliance',
    class: 'Unholy',
    ui_name_key: 'GUI:UnholyAlliance',
    tooltip_key: 'STT:ModeUnholyAlliance',
    override_file: 'MPUnholyMD.ini',
    map_filter: 'standard',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: true,
  },
  {
    id: 5,
    name: 'Megawealth',
    class: 'ManBattle',
    ui_name_key: 'GUI:Megawealth',
    tooltip_key: 'STT:ModeMegawealth',
    override_file: 'MPMWMD.ini',
    map_filter: 'megawealth',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 6,
    name: 'Duel',
    class: 'ManBattle',
    ui_name_key: 'GUI:Duel',
    tooltip_key: 'STT:ModeDuel',
    override_file: 'MPDuelMD.ini',
    map_filter: 'duel',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 7,
    name: 'Meat Grinder',
    class: 'ManBattle',
    ui_name_key: 'GUI:MeatGrind',
    tooltip_key: 'STT:ModeMeatGrind',
    override_file: 'MPMeatMD.ini',
    map_filter: 'meatgrind',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 8,
    name: 'Naval War',
    class: 'ManBattle',
    ui_name_key: 'GUI:NavalWar',
    tooltip_key: 'STT:ModeNavalWar',
    override_file: 'MPNavalMD.ini',
    map_filter: 'navalwar',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 9,
    name: 'Team Game',
    class: 'Battle',
    ui_name_key: 'GUI:TeamGame',
    tooltip_key: 'STT:ModeTeamGame',
    override_file: 'MPTeamMD.ini',
    map_filter: 'teamgame',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: true,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
];

export function getStockRoomModeById(id: number): StockRoomMode {
  return STOCK_ROOM_MODES.find((m) => m.id === id) || STOCK_ROOM_MODES[0];
}

export function getStockRoomModeByName(name: string): StockRoomMode {
  const clean = name.trim().toLowerCase();
  if (clean === 'ffa' || clean === 'free for all' || clean === 'freeforall') return STOCK_ROOM_MODES[1];
  return (
    STOCK_ROOM_MODES.find(
      (m) => m.name.toLowerCase() === clean || m.class.toLowerCase() === clean
    ) || STOCK_ROOM_MODES[0]
  );
}

export interface RoomBotSeat {
  file: string;
  sha256: string;
}

export interface RoomAiSeatMetadata {
  botSeat?: RoomBotSeat;
  modAi?: boolean;
  originalAi?: boolean;
  legacyCommander?: boolean;
  previousVera?: boolean;
}

export interface RoomSeat {
  id: string;
  name: string;
  isHost: boolean;
  isMe: boolean;
  isAi: boolean;
  os: number | null;
  badge: string;
  team: number;
  country: string;
  colorIdx: number;
  colorRandom?: boolean;
  start: number;
  ready: boolean;
  aiDifficulty?: AiDifficultyCode;
  aiMetadata?: RoomAiSeatMetadata;
  /** A human's last admitted row can differ from their network source index. */
  rawSlotIndex?: number;
  /** Native /hc applied to this occupant, independent of launcher row compaction. */
  seatCredits?: { player?: string; credits: number };
}

export interface RoomSpectator {
  id: string;
  name: string;
  os: number;
  isMe: boolean;
}

export interface RoomQueueItem {
  id: string;
  name: string;
  os: number;
  isMe: boolean;
}

export interface ChatMessage {
  time: string;
  from: string;
  system?: boolean;
  notice?: 'transfer' | 'warning' | 'ready' | 'change';
  details?: string;
  text: string;
  translated?: string;
}

export interface HostMapDraft {
  path: string;
  name: string;
  maxPlayers?: number;
  theater?: string;
  onlineSha?: string;
}

export interface SkirmishSeat {
  id: string;
  name: string;
  isAi: boolean;
  /** Country index, Random (-1), Random Allies (-2), or Random Soviets (-3). */
  sideIndex: number;
  colorIndex: number;
  team: number;
  start: number;
  aiDifficulty: number;
}

export interface OnlineMemberEntry {
  player_id: string;
  name: string;
  flags: number;
  squad?: string;
  clan_tag?: string;
}

export interface OnlineRoomMember {
  player_id: string;
  name: string;
  flags: number;
  squad?: string;
  clan_tag?: string;
}

export interface LadderPlayerEntry {
  os: number;
  rank: number;
  wins: number;
  losses: number;
  badge: string;
}

export interface ResumableMatchInfo {
  matchId: string;
  gameStarted: Record<string, unknown>;
  hostOptions: Record<string, unknown>;
  pings: number[];
  pingsConfirmed: boolean;
  mapPath: string | null;
  mapName: string;
  backToRoom?: boolean;
  tournament?: number;
}

export interface QuickMatchPairing {
  seed: number;
  host: { name: string; country: number; color: number };
  guest: { name: string; country: number; color: number };
}

export interface DemoOnlinePlayer {
  name: string;
  os: number;
  badge: string;
  rank: number;
  wins: number;
  losses: number;
  status: string;
  region: string;
  buddy: boolean;
}

export interface DemoModEntry {
  id: string | null;
  name: string;
  nameZh: string;
  nameDe: string;
  version: string;
  ares: string;
  phobos: string;
  digest: string;
  desc: string;
  descZh: string;
  descDe: string;
}

export interface DemoReplayEntry {
  id: string;
  date: string;
  mapId: string;
  format: string;
  mode: string;
  duration: string;
  victory: boolean;
  osDelta: string | null;
  players: string;
}

export type AppRevealState = 'booting' | 'revealing' | 'revealed';
