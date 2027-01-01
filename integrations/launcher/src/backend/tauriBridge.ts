import { Channel, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { open, save } from '@tauri-apps/plugin-dialog';
import type { UiLang } from '../i18n/translations';

export type BackdropMode = 'full' | 'low-power' | 'static';

export interface EngineSettings {
  extraAnimations: boolean;
  translucentFog: boolean;
  highTerrainBuildingLift: boolean;
  pauseOnFocusLoss: boolean;
  inputDelayTicks: number;
}

export const DEFAULT_ENGINE_SETTINGS: EngineSettings = {
  extraAnimations: true,
  translucentFog: false,
  highTerrainBuildingLift: false,
  pauseOnFocusLoss: false,
  inputDelayTicks: 15,
};

export interface SkirmishPreset {
  id: string;
  name: string;
  gameMode: number;
  gameSpeed: number;
  credits: number;
  unitCount: number;
  techLevel: number;
  shortGame: boolean;
  superweapons: boolean;
  mcvRepacks: boolean;
  bases: boolean;
  crates: boolean;
  bridgeDestroy: boolean;
  buildOffAlly: boolean;
  fogOfWar: boolean;
  multiEngineer: boolean;
  harvesterTruce: boolean;
  alliesAllowed: boolean;
}

export interface SavedMapSeed {
  code: string;
  label: string;
  players: number;
  seed: number;
  mapPath?: string | null;
  createdEpochMs: number;
}

export interface SavedSkirmishSeat {
  id: string;
  name: string;
  isAi: boolean;
  sideIndex: number;
  colorIndex: number;
  team: number;
  start: number;
  aiDifficulty: number;
}

export interface SavedSkirmishSetup {
  mapPath: string;
  teamsCount: number;
  gameMode: number;
  gameSpeed?: number;
  credits: number;
  unitCount: number;
  techLevel: number;
  shortGame: boolean;
  superweapons: boolean;
  mcvRepacks: boolean;
  bases: boolean;
  crates: boolean;
  bridgeDestroy: boolean;
  buildOffAlly: boolean;
  fogOfWar: boolean;
  multiEngineer: boolean;
  harvesterTruce: boolean;
  alliesAllowed: boolean;
  seats: SavedSkirmishSeat[];
}

export interface AudioCueEvents {
  matchFound: boolean;
  matchStarting: boolean;
  playerJoined: boolean;
  allReady: boolean;
  whisper: boolean;
  roomAlert: boolean;
}

export const DEFAULT_AUDIO_CUE_EVENTS: AudioCueEvents = {
  matchFound: true,
  matchStarting: true,
  playerJoined: true,
  allReady: true,
  whisper: true,
  roomAlert: true,
};

export interface PlayPreferences {
  campaignSpeed?: number | null;
  campaignDifficulty?: number | null;
  campaignCheats?: boolean | null;
  campaignScenario?: string | null;
  skirmishCheats?: boolean | null;
  quickMatchCountry?: string | null;
  quickMatchColor?: number | null;
  hostRules?: unknown;
  lastPage?: string | null;
}

export interface LauncherConfig {
  veraBin: string | null;
  ra2Dir: string | null;
  playerName: string;
  avatarId?: string;
  uiLang?: UiLang | string | null;
  translateLang: string;
  activeMod: string | null;
  originalGame?: boolean;
  customMapsDir: string | null;
  hideOnLaunch: boolean;
  lobbyUrl?: string;
  backdropMode?: BackdropMode;
  pauseBackdropInGame?: boolean;
  uiScale?: number;
  engineSettings?: EngineSettings;
  skirmishPresets?: SkirmishPreset[];
  skirmishSetup?: SavedSkirmishSetup | null;
  playPreferences?: PlayPreferences;
  favoriteMaps?: string[];
  recentMaps?: string[];
  favoriteReplays?: string[];
  savedMapSeeds?: SavedMapSeed[];
  autoCheckUpdates?: boolean;
  shareLauncherCounts?: boolean;
  skippedEngineVersion?: string | null;
  skippedLauncherVersion?: string | null;
  discordRpcEnabled?: boolean;
  discordAppId?: string | null;
  audioCuesEnabled?: boolean;
  audioCuesVolume?: number;
  audioCuesOnlyWhenUnfocused?: boolean;
  desktopAlertsEnabled?: boolean;
  uiClickSoundsEnabled?: boolean;
  audioCueEvents?: Partial<AudioCueEvents>;
  menuMusicEnabled?: boolean;
  menuMusicVolume?: number;
  menuMusicExtraTracks?: boolean;
}

export interface DiscordPresencePayload {
  details: string;
  state: string;
  startTimestamp?: number | null;
  partyId?: string | null;
  partySize?: number | null;
  partyMax?: number | null;
  largeImage?: string | null;
  largeText?: string | null;
}

export interface DiscordRpcStatus {
  enabled: boolean;
  connected: boolean;
  hasAppId: boolean;
  appIdSource: 'config' | 'env' | 'none' | string;
  lastError: string | null;
}

export type DeepLinkAction =
  | { kind: 'join'; roomName: string; password?: string | null; raw: string }
  | { kind: 'watch'; matchId: string; raw: string }
  | { kind: 'seed'; shareCode: string; raw: string };

export interface EngineUpdateInfo {
  currentVersion: string | null;
  latestVersion: string | null;
  latestTag: string | null;
  updateAvailable: boolean;
  verified: boolean;
  verificationStatus: 'verified' | 'manual' | 'new_key' | 'unavailable' | string;
  notes: string[];
  installerName: string | null;
  installerUrl: string | null;
  installerSha256: string | null;
  installerSize: number | null;
  releasePageUrl: string;
  error: string | null;
}

export interface LauncherUpdateInfo {
  currentVersion: string;
  latestVersion: string | null;
  latestTag: string | null;
  updateAvailable: boolean;
  verified?: boolean;
  verificationStatus?: 'verified' | 'github' | 'manual' | 'new_key' | 'none' | 'unavailable' | string;
  notes: string[];
  assetName: string | null;
  assetUrl: string | null;
  installerSha256?: string | null;
  installerSize?: number | null;
  releasePageUrl: string;
  publishedAt: string | null;
  error: string | null;
}

export interface UpdateCheckResult {
  checkedEpochMs: number;
  platform: string;
  engine: EngineUpdateInfo;
  launcher: LauncherUpdateInfo;
}

export interface InstallerDownloadProgress {
  target?: 'engine' | 'launcher' | string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  filename: string;
  phase: 'downloading' | 'verifying' | 'done' | string;
}

export interface InstallerDownloadResult {
  path: string;
  filename: string;
  sha256: string;
  sizeBytes: number;
  reusedCached: boolean;
}

export interface InstallApplyResult {
  mode: 'installed' | 'restarting' | 'launched_installer' | string;
  installedBin: string | null;
}

export interface RetailArchiveStatus {
  filename: string;
  required: boolean;
  present: boolean;
}

export interface DetectedInstall {
  veraBin: string | null;
  ra2Dir: string | null;
  ra2Valid: boolean;
  platform: string;
  isAppBundle: boolean;
  veraDataDir: string;
  retailArchives?: RetailArchiveStatus[];
}

export interface DiagnosticsExportRequest {
  pid?: number | null;
  veraBin?: string | null;
  runDir?: string | null;
  destPath?: string | null;
  exitSummary?: unknown;
  probeSummary?: unknown;
}

export interface DiagnosticsExportResult {
  zipPath: string;
  fileCount: number;
  sizeBytes: number;
}

export interface BuildIdentity {
  package_version: string;
  network_build: string;
  phobos: boolean;
  npatch: boolean;
  target: string;
  commit?: string | null;
}

export interface VeraVersionReport {
  version: string;
  build_identity?: BuildIdentity;
  [key: string]: unknown;
}

export interface ProbeCountry {
  index: number;
  name: string;
  label: string;
  side: number | null;
  selectable: boolean;
}

export interface ProbeMapInfo {
  file?: string | null;
  name?: string | null;
  byte_length?: number | null;
  digest?: string | null;
  source_sha256?: string | null;
  effective_digest?: string | null;
  max_start_waypoints?: number | null;
  [key: string]: unknown;
}

export interface ProbeRoomAgreement {
  rules_digest: string;
  official_rules_version: string;
  official_rules_digest: string;
}

export interface ProbeColor {
  index: number;
  name: string;
}

export interface ProbeRulesFile {
  id: string;
  name: string;
  digest: string;
  source: string;
  changed: boolean;
  sections?: string[];
  sections_more?: number;
}

export interface RulesParts {
  v: number;
  digest: string;
  files: ProbeRulesFile[];
  settings?: Record<string, unknown>;
  mod_check?: Record<string, unknown> | null;
}

export interface ProbeGameMode {
  id: number;
  name?: string | null;
  rules_digest: string;
  offline_rules_digest?: string;
  rules_parts?: RulesParts;
}

export interface ProbeCampaignMission {
  scenario: string;
  name: string;
  briefing: string;
}

export interface ProbeCampaign {
  id: string;
  scenario: string;
  name: string;
  description?: string;
  debug_only?: boolean;
  missions?: ProbeCampaignMission[];
}

export interface ProbeResult {
  version: string;
  replay_version?: number;
  build_identity?: BuildIdentity;
  rules_digest: string;
  rules_parts?: RulesParts;
  game_modes?: ProbeGameMode[];
  map?: ProbeMapInfo | null;
  countries?: ProbeCountry[];
  colors?: ProbeColor[];
  max_start_waypoints?: number | null;
  campaigns?: ProbeCampaign[];
  quick_match_maps?: { file: string; name: string }[];
  generate_map?: boolean;
  max_offline_houses?: number;
  shared_starts?: boolean;
  cooperative_shared_starts?: boolean;
  spectators_alone?: boolean;
  house_bots?: boolean;
  bots?: { file: string; sha256: string }[];
  room?: ProbeRoomAgreement;
  [key: string]: unknown;
}

export interface LocalMapEntry {
  dimensions?: [number, number] | null;
  author?: string | null;
  name: string;
  filename: string;
  path: string;
  theater: string;
  maxPlayers: number;
  sizeBytes: number;
  modifiedEpochMs: number;
  source: 'generated' | 'vera-maps' | 'network-maps' | 'retail-loose' | 'custom' | string;
  quickMatchEligible?: boolean;
}

export interface LocalMapCatalog {
  maps: LocalMapEntry[];
  dirsScanned: string[];
}

export interface LocalModEntry {
  folder: string;
  title: string;
  version: string;
  description: string;
  requiresAres: boolean;
  path: string;
}

export interface LocalModCatalog {
  modsDir: string;
  available: boolean;
  mods: LocalModEntry[];
}

export interface LocalReplayEntry {
  filename: string;
  path: string;
  mapName: string;
  tickHz: number;
  version: number;
  ticksHint: number | null;
  playable: boolean;
  compressed: boolean;
  sizeBytes: number;
  modifiedEpochMs: number;
}

export interface LocalReplayCatalog {
  replaysDir: string;
  replays: LocalReplayEntry[];
}

export interface MapPreviewMarker {
  n: number;
  x: number;
  y: number;
}

export interface HdMapPreview {
  sha256: string;
  dataUrl: string;
  thumbDataUrl?: string | null;
  markers: MapPreviewMarker[];
  cached: boolean;
}

export interface MapCardPreview {
  path: string;
  sha256: string;
  kind: 'hd' | 'preview-pack' | 'none' | string;
  dataUrl: string | null;
  markers: MapPreviewMarker[];
}

export interface EngineRunningState {
  pid: number;
  mode: string;
  label: string;
  runDir: string;
  startedEpochMs: number;
}

export interface EngineHandoffEvent {
  pid: number;
  phase: 'starting' | 'hidden' | 'visible' | string;
}

export interface EngineExitEvent {
  pid: number;
  mode: string;
  label: string;
  exitCode: number;
  result: string;
  reason: string | null;
  failure: string | null;
  rulesParts: RulesParts | null;
  durationSeconds: number;
  frames: number;
  watch: boolean;
  /** The player left the match for now, and can reconnect to it. */
  canReturn?: boolean;
  logTail: string | null;
  runDir: string;
}

export interface SkirmishSeatPayload {
  name: string;
  isAi: boolean;
  /** `-1` for Random, or concrete country index from `--probe`. */
  sideIndex: number;
  colorIndex: number;
  team: number;
  start: number;
  /** `0` = Brutal, `1` = Medium, `2` = Easy, `3` = VERA AI. */
  aiDifficulty: number;
}

export interface SkirmishLaunchPayload {
  veraBin: string;
  ra2Dir: string;
  mapPath: string;
  scenario: string;
  playerName: string;
  gameMode: number;
  gameSpeed: number;
  offlineCheats?: boolean;
  credits: number;
  unitCount: number;
  techLevel: number;
  shortGame: boolean;
  superweapons: boolean;
  mcvRepacks: boolean;
  bases: boolean;
  crates: boolean;
  bridgeDestroy: boolean;
  buildOffAlly: boolean;
  fogOfWar: boolean;
  multiEngineer: boolean;
  harvesterTruce: boolean;
  alliesAllowed: boolean;
  modFolder: string | null;
  selectableCountryIndices: number[];
  expectedVersion?: string | null;
  expectedRulesDigest?: string | null;
  expectedMapDigest?: string | null;
  seats: SkirmishSeatPayload[];
}

export interface CampaignLaunchPayload {
  veraBin: string;
  ra2Dir: string;
  scenario: string;
  difficulty: number;
  gameSpeed?: number | null;
  offlineCheats?: boolean;
  modFolder: string | null;
}

export interface RandomMapOptionsPayload {
  seed: number;
  players: number;
  size: number;
  mapType: number;
  theater: number;
  fairStarts: boolean;
  time?: number;
  resources?: number;
  waterAmount?: number;
  ruggedness?: number;
  vegetation?: number;
  tiberium?: number;
  regionSize?: number;
  accessibility?: number;
  techBuildings?: number;
  derelicts?: number;
  damage?: number;
  civilians?: number;
  animals?: number;
  wild?: number;
}

export interface GenerateMapRequest {
  veraBin: string;
  ra2Dir: string;
  modFolder?: string | null;
  shareCode?: string | null;
  options?: RandomMapOptionsPayload | null;
}

export interface GeneratedMapResult {
  code: string;
  sha256: string;
  byte_length: number;
  seed: number;
  players: number;
  outputPath: string;
  filename: string;
}

export interface LaunchResponse {
  pid: number;
  runDir: string;
  spawnIniPath: string;
  commandPreview: string;
  usedBundleDir: boolean;
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function isSimulatedLobby(): boolean {
  const env = (import.meta as { env?: { DEV?: boolean; VITE_SIMULATE_LOBBY?: string } }).env;
  return Boolean(env?.DEV && env?.VITE_SIMULATE_LOBBY === '1');
}

export async function loadConfig(): Promise<LauncherConfig | null> {
  if (!isTauriRuntime()) return null;
  return invoke<LauncherConfig>('get_config');
}

export async function saveConfig(cfg: LauncherConfig): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('save_config', { cfg });
}

export async function detectInstall(
  currentBin: string | null,
  currentRa2Dir: string | null
): Promise<DetectedInstall | null> {
  if (!isTauriRuntime()) return null;
  return invoke<DetectedInstall>('detect_install', {
    currentBin,
    currentRa2Dir,
  });
}

export async function queryVeraVersion(veraBin: string): Promise<VeraVersionReport> {
  return invoke<VeraVersionReport>('vera_version', { veraBin });
}

export async function runVeraProbe(
  veraBin: string,
  ra2Dir: string | null,
  modFolder: string | null,
  mapFile: string | null = null,
  lang: string | null = null
): Promise<ProbeResult> {
  return invoke<ProbeResult>('vera_probe', {
    veraBin,
    ra2Dir,
    modFolder,
    mapFile,
    lang,
  });
}

export async function runVeraGenerateMap(req: GenerateMapRequest): Promise<GeneratedMapResult> {
  return invoke<GeneratedMapResult>('vera_generate_map', { req });
}

export async function listLocalMaps(
  veraBin: string | null,
  ra2Dir: string | null,
  customMapsDir: string | null
): Promise<LocalMapCatalog | null> {
  if (!isTauriRuntime()) return null;
  return invoke<LocalMapCatalog>('list_local_maps', {
    veraBin,
    ra2Dir,
    customMapsDir,
  });
}

export async function importMod(veraBin: string | null, directory: boolean): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  return invoke<string | null>('import_mod', { veraBin, directory });
}

export async function listLocalMods(veraBin: string | null): Promise<LocalModCatalog | null> {
  if (!isTauriRuntime()) return null;
  return invoke<LocalModCatalog>('list_local_mods', { veraBin });
}

export async function listLocalReplays(
  veraBin: string | null
): Promise<LocalReplayCatalog | null> {
  if (!isTauriRuntime()) return null;
  return invoke<LocalReplayCatalog>('list_local_replays', { veraBin });
}

export async function renderMapPreview(
  veraBin: string,
  ra2Dir: string,
  mapPath: string,
  maxWidth = 1600,
  maxHeight = 1200,
  thumbnailOnly = false
): Promise<HdMapPreview> {
  return invoke<HdMapPreview>('render_map_preview', {
    veraBin,
    ra2Dir,
    mapPath,
    maxWidth,
    maxHeight,
    thumbnailOnly,
  });
}

export async function inspectMapCardPreviews(
  veraBin: string | null,
  mapPaths: string[]
): Promise<MapCardPreview[]> {
  if (!isTauriRuntime() || mapPaths.length === 0) return [];
  return invoke<MapCardPreview[]>('inspect_map_card_previews', {
    veraBin,
    mapPaths,
  });
}

export async function getCachedMapPreviewPaths(
  veraBin: string | null,
  mapPaths: string[]
): Promise<string[]> {
  if (!isTauriRuntime() || mapPaths.length === 0) return [];
  return invoke<string[]>('get_cached_map_preview_paths', {
    veraBin,
    mapPaths,
  });
}

export async function launchSkirmish(req: SkirmishLaunchPayload): Promise<LaunchResponse> {
  return invoke<LaunchResponse>('launch_skirmish', { req });
}

export async function launchCampaign(req: CampaignLaunchPayload): Promise<LaunchResponse> {
  return invoke<LaunchResponse>('launch_campaign', { req });
}

export async function launchVeraDirect(
  veraBin: string,
  ra2Dir: string,
  modFolder: string | null,
  opts?: { exitLauncher?: boolean }
): Promise<LaunchResponse> {
  return invoke<LaunchResponse>('launch_vera_game', {
    veraBin,
    ra2Dir,
    modFolder,
    ...(opts?.exitLauncher ? { exitLauncher: true } : {}),
  });
}

export async function launchReplay(
  veraBin: string,
  ra2Dir: string,
  replayPath: string,
  replayVersion?: number,
): Promise<LaunchResponse> {
  return invoke<LaunchResponse>('launch_replay', {
    veraBin,
    ra2Dir,
    replayPath,
    replayVersion,
  });
}

export async function getEngineStatus(): Promise<EngineRunningState | null> {
  if (!isTauriRuntime()) return null;
  return invoke<EngineRunningState | null>('get_engine_status');
}

export async function stopRunningEngine(): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>('stop_running_engine');
}

export async function onEngineStarted(
  cb: (state: EngineRunningState) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<EngineRunningState>('engine-started', (ev) => cb(ev.payload));
}

export async function onEngineHandoff(
  cb: (ev: EngineHandoffEvent) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<EngineHandoffEvent>('engine-handoff', (ev) => cb(ev.payload));
}

export async function onEngineExited(cb: (ev: EngineExitEvent) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<EngineExitEvent>('engine-exited', (ev) => cb(ev.payload));
}

export async function pickVeraBinaryDialog(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const picked = await open({
    multiple: false,
    directory: false,
    title: 'Select VERA20k executable (VERA20K / vera20k / vera20k.exe)',
  });
  return typeof picked === 'string' ? picked : null;
}

export async function pickRa2FolderDialog(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const picked = await open({
    multiple: false,
    directory: true,
    title: "Select Retail Yuri's Revenge Folder (containing ra2md.mix)",
  });
  return typeof picked === 'string' ? picked : null;
}

export async function pickCustomMapsFolderDialog(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const picked = await open({
    multiple: false,
    directory: true,
    title: 'Select Custom Maps Folder (.map / .mpr / .yrm)',
  });
  return typeof picked === 'string' ? picked : null;
}

export async function pickMapFileDialog(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const picked = await open({
    multiple: false,
    directory: false,
    title: 'Choose Map File (.map / .mpr / .yrm)',
    filters: [{ name: 'RA2 / YR Maps', extensions: ['map', 'mpr', 'yrm'] }],
  });
  return typeof picked === 'string' ? picked : null;
}

export async function pickReplayFileDialog(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const picked = await open({
    multiple: false,
    directory: false,
    title: 'Open VERA20k Replay (.vrep / .json / .json.gz)',
    filters: [{ name: 'VERA20k Replays', extensions: ['vrep', 'json', 'gz'] }],
  });
  return typeof picked === 'string' ? picked : null;
}

// =========================================================================
// VERA Online Cloudflare Backend (Lobby Protocol v4 — lobby.vera20k.org)
// =========================================================================

export interface LobbyStatsResponse {
  ok: boolean;
  lobbyUrl: string;
  protocol: number;
  workerVersion: string | null;
  rttMs: number;
  online: number;
  inGame: number;
  openGames: number;
  games24h: number;
  gamesTotal: number;
}

export interface RememberedInfo {
  name: string;
  hasToken: boolean;
}

export interface LobbySignInRequest {
  lobbyUrl?: string | null;
  mode: 'guest' | 'password' | 'remembered';
  nickname?: string | null;
  password?: string | null;
  remember?: boolean;
  veraVersion?: string | null;
  veraBuild?: string | null;
  uiLang?: string | null;
  /** Optional JSON object (or already percent-encoded JSON) for `Vera-Changes`. */
  veraChanges?: string | null;
}

export interface SessionStatusEvent {
  connected: boolean;
  streamMode: 'ws' | 'poll' | 'connecting' | 'offline' | string;
  lobbyUrl: string;
  playerId: string | null;
  nickname: string | null;
  account: boolean;
  features: string[];
  motd: string | null;
  error: string | null;
}

export interface LobbyProtocolEvent {
  sequence?: number;
  kind: string;
  payload: Record<string, unknown>;
}

export interface LobbyEventsPayload {
  events: LobbyProtocolEvent[];
  cursor: number;
}

export interface LobbyChannelSummary {
  id: string;
  kind: number;
  max_users: number;
  users: number;
  tournament: number;
  flags: number;
  game_flags: number;
  ping: number;
  name: string;
  ex_info: string;
  other_version?: boolean;
  version?: string | null;
  room_summary?: {
    map?: string;
    teams?: number[];
    forming?: boolean;
    observers?: number;
    computers?: number;
  };
}

export interface LobbyMatchSummary {
  match_id: string;
  name: string;
  room_id?: string | null;
  map?: string;
  mode?: string;
  players?: number;
  observers?: number;
  computers?: number;
  since?: number;
  names?: string[];
  watchers?: number;
  max_watchers?: number;
  delay_seconds?: number;
  keyed?: boolean;
  other_version?: boolean;
  version?: string | null;
  room_summary?: {
    map?: string;
    teams?: number[];
    forming?: boolean;
    observers?: number;
    computers?: number;
  };
}

export interface LobbySnapshotEvent {
  channels: LobbyChannelSummary[];
  matches: LobbyMatchSummary[];
  running: LobbyMatchSummary[];
  stats: LobbyStatsResponse | null;
}

export interface OnlineCatalogMap {
  dimensions?: [number, number] | null;
  author?: string | null;
  sha256: string;
  name: string;
  fileName: string;
  players: number;
  byteLength: number;
  categories: string[];
  installed: boolean;
  installedPath?: string | null;
  previewUrl?: string | null;
}

export interface OnlineMapCatalogResponse {
  revision: number;
  total: number;
  maps: OnlineCatalogMap[];
}

export interface LobbyLeaderboardPlayer {
  name: string;
  os: number;
  rank: number;
  wins: number;
  losses: number;
  badge: number | null;
}

export interface LobbyLeaderboardResponse {
  season: number | null;
  started_at: number | null;
  ends_at: number | null;
  updated_at: number | null;
  total: number;
  players: LobbyLeaderboardPlayer[];
  seasons: { number: number; started_at: number; ended_at: number }[];
  running: number | null;
}

export interface LobbyPlayerProfile {
  name: string;
  os: number | null;
  badge: number | null;
  season: number | null;
  rank: number | null;
  ranked: number;
  wins: number;
  losses: number;
  disconnects: number;
  games: {
    ended: number;
    season: number;
    sides: number;
    size: number;
    map: string;
    mode: string;
    teams: (string | null)[][];
    won: boolean;
    os: number;
    change: number;
  }[];
  trend: { ended: number; season: number; os: number }[];
  seasons: {
    season: number;
    rank: number;
    total: number;
    os: number;
    badge: number | null;
    wins: number;
    losses: number;
    disconnects: number;
  }[];
}

export async function fetchLobbyStats(lobbyUrl?: string | null): Promise<LobbyStatsResponse | null> {
  if (!isTauriRuntime()) return null;
  return invoke<LobbyStatsResponse>('lobby_stats', { lobbyUrl: lobbyUrl ?? null });
}

export async function fetchLobbyStatus(lobbyUrl?: string | null): Promise<SessionStatusEvent | null> {
  if (!isTauriRuntime()) return null;
  return invoke<SessionStatusEvent>('lobby_status', { lobbyUrl: lobbyUrl ?? null });
}

/** Native storage owns the original session and launch data. */
export interface RejoinOffer {
  matchId: string;
  mapName: string;
  expiresEpochMs: number;
}

export async function fetchRejoinOffer(): Promise<RejoinOffer | null> {
  return invoke<RejoinOffer | null>('lobby_rejoin_offer');
}

export async function forgetRejoin(matchId: string): Promise<void> {
  return invoke('lobby_forget_rejoin', { matchId });
}

export interface RejoinedGame {
  pid: number;
  backToRoom: boolean;
  hostOptions: Record<string, unknown>;
  officialRuleset: Record<string, unknown> | null;
  mapPath: string | null;
}

export async function rejoinSavedMatch(veraBin: string, ra2Dir: string, matchId: string): Promise<RejoinedGame> {
  return invoke<RejoinedGame>('lobby_rejoin_saved', { veraBin, ra2Dir, matchId });
}

export async function fetchRememberedAccount(lobbyUrl?: string | null): Promise<RememberedInfo | null> {
  if (!isTauriRuntime()) return null;
  return invoke<RememberedInfo | null>('lobby_remembered', { lobbyUrl: lobbyUrl ?? null });
}

export async function forgetRememberedAccount(lobbyUrl?: string | null): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('lobby_forget_remembered', { lobbyUrl: lobbyUrl ?? null });
}

export async function signInLobby(req: LobbySignInRequest): Promise<SessionStatusEvent> {
  return invoke<SessionStatusEvent>('lobby_sign_in', { req });
}

export async function signOutLobby(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('lobby_sign_out');
}

export async function registerLobbyAccount(
  lobbyUrl: string | null,
  name: string,
  email: string,
  password: string
): Promise<Record<string, unknown>> {
  return invoke<Record<string, unknown>>('lobby_register', { lobbyUrl, name, email, password });
}

export async function verifyLobbyAccount(
  lobbyUrl: string | null,
  name: string,
  code: string
): Promise<Record<string, unknown>> {
  return invoke<Record<string, unknown>>('lobby_verify_account', { lobbyUrl, name, code });
}

export async function forgotLobbyPassword(
  lobbyUrl: string | null,
  identifier: string
): Promise<Record<string, unknown>> {
  return invoke<Record<string, unknown>>('lobby_forgot_password', {
    lobbyUrl,
    identifier,
    name: identifier,
  });
}

export async function resetLobbyPassword(
  lobbyUrl: string | null,
  identifier: string,
  code: string,
  password: string
): Promise<Record<string, unknown>> {
  return invoke<Record<string, unknown>>('lobby_reset_password', {
    lobbyUrl,
    identifier,
    name: identifier,
    code,
    password,
  });
}

export async function requestDeleteAccountCode(
  lobbyUrl: string | null,
  identifier: string
): Promise<Record<string, unknown>> {
  return invoke<Record<string, unknown>>('lobby_request_delete_code', {
    lobbyUrl,
    identifier,
  });
}

export async function deleteLobbyAccount(
  lobbyUrl: string | null,
  identifier: string,
  auth: string | { password?: string; code?: string }
): Promise<Record<string, unknown>> {
  const payload =
    typeof auth === 'string'
      ? { lobbyUrl, identifier, password: auth, code: null }
      : {
          lobbyUrl,
          identifier,
          password: auth.password ?? null,
          code: auth.code ?? null,
        };
  return invoke<Record<string, unknown>>('lobby_delete_account', payload);
}

export async function renameLobbyAccount(
  lobbyUrl: string | null,
  name: string,
  password: string,
  newName: string
): Promise<Record<string, unknown>> {
  return invoke<Record<string, unknown>>('lobby_rename_account', {
    lobbyUrl,
    name,
    password,
    newName,
  });
}

export async function sendLobbyChat(
  text: string,
  to: string[] = [],
  action = false,
  visit = false
): Promise<LobbyEventsPayload> {
  return invoke<LobbyEventsPayload>('lobby_send_chat', { text, to, action, visit });
}

export async function sendLobbyCommand(
  operation: string,
  payload: Record<string, unknown> = {}
): Promise<LobbyEventsPayload> {
  return invoke<LobbyEventsPayload>('lobby_command', { operation, payload });
}

export async function translateLobbyText(
  text: string,
  target: string
): Promise<{ text: string; source?: string }> {
  return invoke<{ text: string; source?: string }>('lobby_translate', { text, target });
}

export async function refreshLobbySnapshot(): Promise<LobbySnapshotEvent> {
  return invoke<LobbySnapshotEvent>('lobby_refresh_snapshot');
}

export async function fetchLobbyLeaderboard(
  lobbyUrl?: string | null,
  season?: number | null
): Promise<LobbyLeaderboardResponse | null> {
  if (!isTauriRuntime()) return null;
  return invoke<LobbyLeaderboardResponse>('lobby_leaderboard', {
    lobbyUrl: lobbyUrl ?? null,
    season: season ?? null,
  });
}

export async function fetchLobbyPlayerProfile(
  lobbyUrl: string | null,
  name: string
): Promise<LobbyPlayerProfile> {
  return invoke<LobbyPlayerProfile>('lobby_player_profile', { lobbyUrl, name });
}

export async function fetchOnlineMapCatalog(
  lobbyUrl: string | null,
  veraBin: string | null
): Promise<OnlineMapCatalogResponse | null> {
  if (!isTauriRuntime()) return null;
  return invoke<OnlineMapCatalogResponse>('lobby_map_catalog', { lobbyUrl, veraBin });
}

export async function downloadOnlineMap(
  lobbyUrl: string | null,
  veraBin: string | null,
  sha256: string,
  fileName: string
): Promise<string> {
  return invoke<string>('lobby_download_map', { lobbyUrl, veraBin, sha256, fileName });
}

export interface RoomMapUploadResult {
  sha256: string;
  byteLength: number;
  chunksUploaded: number;
  skippedByLibrary: boolean;
}

export interface RoomMapDownloadResult {
  path: string;
  sha256: string;
  byteLength: number;
}

export interface RoomMapProbeResult {
  version: string;
  rulesDigest: string;
  sourceSha256: string;
  effectiveDigest: string;
  /** The map's `[Digest]` entry as the game reads it: the room's `map_metadata.digest`. */
  mapDigest: string;
  byteLength: number;
  maxStartWaypoints: number;
  displayName: string;
  mapFileName: string;
  /** The room's official ruleset as the game reports it, when probed with the room; else empty. */
  officialRulesVersion: string;
  officialRulesDigest: string;
}

/** The room the game probes and plays: its official ruleset and options as the lobby sent them. */
export interface ProbeRoom {
  official_ruleset: Record<string, unknown>;
  options: Record<string, unknown>;
}

export async function watchLiveMatch(
  veraBin: string,
  ra2Dir: string,
  matchId: string,
  modFolder: string | null = null,
  password: string | null = null
): Promise<LaunchResponse> {
  return invoke<LaunchResponse>('lobby_watch_match', {
    veraBin,
    ra2Dir,
    modFolder,
    matchId,
    ...(password ? { password } : {}),
  });
}

export async function createLobbyRoom(
  name: string,
  maxUsers: number,
  password = '',
  ranked = true,
  tournament = 0,
  quickMatch = false
): Promise<LobbyEventsPayload> {
  return invoke<LobbyEventsPayload>('lobby_create_room', {
    name,
    maxUsers,
    password,
    ranked,
    tournament,
    quickMatch,
  });
}

export async function joinLobbyRoom(
  channel: string,
  key = ''
): Promise<LobbyEventsPayload> {
  return invoke<LobbyEventsPayload>('lobby_join_room', { channel, key });
}

export async function leaveLobbyRoom(): Promise<LobbyEventsPayload> {
  return invoke<LobbyEventsPayload>('lobby_leave_room');
}

export async function startQuickMatchQueue(
  countryIdx: number,
  colorIdx: number
): Promise<LobbyEventsPayload> {
  return invoke<LobbyEventsPayload>('lobby_start_quick_match', { countryIdx, colorIdx });
}

export async function cancelQuickMatchQueue(): Promise<LobbyEventsPayload> {
  return invoke<LobbyEventsPayload>('lobby_cancel_quick_match');
}

export async function joinPairedQuickMatch(targetRoom: string): Promise<LobbyEventsPayload> {
  return invoke<LobbyEventsPayload>('lobby_join_paired_qm', { targetRoom });
}

export async function probeRoomMap(
  veraBin: string,
  ra2Dir: string | null,
  modFolder: string | null,
  mapPath: string,
  gameModeId: number | null = 1,
  room: ProbeRoom | null = null
): Promise<RoomMapProbeResult> {
  return invoke<RoomMapProbeResult>('lobby_probe_room_map', {
    veraBin,
    ra2Dir,
    modFolder,
    mapPath,
    gameModeId,
    room,
  });
}

export async function uploadRoomMap(mapPath: string): Promise<RoomMapUploadResult> {
  return invoke<RoomMapUploadResult>('lobby_upload_room_map', { mapPath });
}

export async function downloadRoomMap(
  veraBin: string | null,
  sha256: string,
  fileName: string,
  onTransfer: () => void
): Promise<RoomMapDownloadResult> {
  return invoke<RoomMapDownloadResult>('lobby_download_room_map', {
    veraBin,
    sha256,
    fileName,
    onTransfer: new Channel<void>(onTransfer),
  });
}

export interface RelayGrant {
  address?: string;
  ticket?: string;
  packet_key?: string;
  payload_key?: string;
  ordering_certificate?: string;
  federation?: string;
  source_index?: number;
  [key: string]: unknown;
}

export interface MatchResumeResponse {
  match_id: string;
  cursor: number;
  relay: RelayGrant;
  [key: string]: unknown;
}

export async function resumeLobbyMatch(matchId: string): Promise<MatchResumeResponse> {
  return invoke<MatchResumeResponse>('lobby_resume_match', { matchId });
}

export async function launchOnlineMatch(
  veraBin: string,
  ra2Dir: string,
  modFolder: string | null,
  gameStarted: Record<string, unknown>,
  hostOptions: Record<string, unknown>,
  mapPath: string | null,
  backToRoom = true,
  tournament?: number
): Promise<LaunchResponse> {
  return invoke<LaunchResponse>('lobby_launch_online_match', {
    veraBin,
    ra2Dir,
    modFolder,
    gameStarted,
    hostOptions,
    mapPath,
    backToRoom,
    tournament: typeof tournament === 'number' ? tournament : null,
  });
}

export async function resumeOnlineMatch(
  veraBin: string,
  ra2Dir: string,
  modFolder: string | null,
  matchId: string,
  gameStarted: Record<string, unknown>,
  hostOptions: Record<string, unknown>,
  pings: number[],
  mapPath: string | null,
  backToRoom = true,
  tournament?: number
): Promise<LaunchResponse> {
  return invoke<LaunchResponse>('lobby_resume_online_match', {
    veraBin,
    ra2Dir,
    modFolder,
    matchId,
    gameStarted,
    hostOptions,
    pings,
    mapPath,
    backToRoom,
    tournament: typeof tournament === 'number' ? tournament : null,
  });
}

export async function onLobbyStatus(
  cb: (status: SessionStatusEvent) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<SessionStatusEvent>('lobby-status', (ev) => cb(ev.payload));
}

export async function onLobbyEvents(
  cb: (payload: LobbyEventsPayload) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<LobbyEventsPayload>('lobby-events', (ev) => cb(ev.payload));
}

export async function onLobbySnapshot(
  cb: (snap: LobbySnapshotEvent) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<LobbySnapshotEvent>('lobby-snapshot', (ev) => cb(ev.payload));
}

export async function onLobbyUpgradeRequired(
  cb: (payload: { message: string }) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<{ message: string }>('lobby-upgrade-required', (ev) => cb(ev.payload));
}

export async function onLobbyMaintenance(
  cb: (payload: { message: string }) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<{ message: string }>('lobby-maintenance', (ev) => cb(ev.payload));
}

export async function openInFileManager(path: string, createDir = false): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('open_in_file_manager', { path, createDir });
}

export type NativeDragDropEvent =
  | { type: 'enter'; paths: string[] }
  | { type: 'over' }
  | { type: 'drop'; paths: string[] }
  | { type: 'leave' };

export async function onNativeDragDropEvent(
  cb: (ev: NativeDragDropEvent) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  try {
    return await getCurrentWebview().onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === 'enter') {
        cb({ type: 'enter', paths: Array.isArray(payload.paths) ? payload.paths : [] });
      } else if (payload.type === 'over') {
        cb({ type: 'over' });
      } else if (payload.type === 'drop') {
        cb({ type: 'drop', paths: Array.isArray(payload.paths) ? payload.paths : [] });
      } else if (payload.type === 'leave') {
        cb({ type: 'leave' });
      }
    });
  } catch {
    return () => {};
  }
}

export async function onNativeFileDrop(cb: (paths: string[]) => void): Promise<UnlistenFn> {
  return onNativeDragDropEvent((ev) => {
    if (ev.type === 'drop' && ev.paths.length > 0) {
      cb(ev.paths);
    }
  });
}

export async function exportDiagnosticsZip(
  req: DiagnosticsExportRequest
): Promise<DiagnosticsExportResult> {
  return invoke<DiagnosticsExportResult>('export_diagnostics_zip', { req });
}

export async function pickSaveDiagZipDialog(defaultName = 'vera20k-diagnostics.zip'): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const picked = await save({
    title: 'Save VERA20k Diagnostics Bundle (.zip)',
    defaultPath: defaultName,
    filters: [{ name: 'ZIP Archive', extensions: ['zip'] }],
  });
  return typeof picked === 'string' ? picked : null;
}

export async function importMapFiles(
  veraBin: string | null,
  srcPaths: string[]
): Promise<LocalMapEntry[]> {
  return invoke<LocalMapEntry[]>('import_maps', { veraBin, srcPaths });
}

export async function pickMapFilesMultiDialog(): Promise<string[]> {
  if (!isTauriRuntime()) return [];
  const picked = await open({
    multiple: true,
    directory: false,
    title: 'Import RA2 / YR Map Files (.map / .mpr / .yrm)',
    filters: [{ name: 'RA2 / YR Maps', extensions: ['map', 'mpr', 'yrm'] }],
  });
  if (Array.isArray(picked)) return picked.filter((x): x is string => typeof x === 'string');
  return typeof picked === 'string' ? [picked] : [];
}

export async function renameReplayFile(
  veraBin: string | null,
  replayPath: string,
  newName: string
): Promise<string> {
  return invoke<string>('rename_replay', { veraBin, replayPath, newName });
}

export async function deleteReplayFile(
  veraBin: string | null,
  replayPath: string
): Promise<void> {
  await invoke('delete_replay', { veraBin, replayPath });
}

export async function getClassicMenuPreview(ra2Dir: string): Promise<string | null> {
  if (!isTauriRuntime() || !ra2Dir.trim()) return null;
  return invoke<string | null>('get_classic_menu_preview', { ra2Dir });
}

export async function checkUpdates(
  currentEngineVersion: string | null
): Promise<UpdateCheckResult | null> {
  if (!isTauriRuntime()) return null;
  return invoke<UpdateCheckResult>('check_updates', { currentEngineVersion });
}

export async function downloadEngineInstaller(): Promise<InstallerDownloadResult> {
  return invoke<InstallerDownloadResult>('download_engine_installer');
}

export async function downloadLauncherInstaller(): Promise<InstallerDownloadResult> {
  return invoke<InstallerDownloadResult>('download_launcher_installer');
}

export async function cancelEngineDownload(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('cancel_engine_download');
}

export async function installEngineInstaller(
  path: string,
  veraBin: string | null,
  ra2Dir: string | null
): Promise<InstallApplyResult> {
  return invoke<InstallApplyResult>('install_engine_installer', {
    path,
    veraBin,
    ra2Dir,
  });
}

export async function installLauncherInstaller(path: string): Promise<InstallApplyResult> {
  return invoke<InstallApplyResult>('install_launcher_installer', { path });
}

export async function openDownloadedInstaller(path: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('open_downloaded_installer', { path });
}

export async function openExternalUrl(url: string): Promise<void> {
  if (!isTauriRuntime()) {
    window.open(url, '_blank', 'noopener,noreferrer');
    return;
  }
  await invoke('open_external_url', { url });
}

export async function onInstallerDownloadProgress(
  cb: (progress: InstallerDownloadProgress) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<InstallerDownloadProgress>('installer-download-progress', (ev) => cb(ev.payload));
}

export async function configureDiscordRpc(
  enabled: boolean,
  appId: string | null
): Promise<DiscordRpcStatus | null> {
  if (!isTauriRuntime()) return null;
  return invoke<DiscordRpcStatus>('configure_discord_rpc', { enabled, appId });
}

export async function setDiscordPresence(
  payload: DiscordPresencePayload | null
): Promise<DiscordRpcStatus | null> {
  if (!isTauriRuntime()) return null;
  return invoke<DiscordRpcStatus>('set_discord_presence', { payload });
}

export async function getDiscordRpcStatus(): Promise<DiscordRpcStatus | null> {
  if (!isTauriRuntime()) return null;
  return invoke<DiscordRpcStatus>('get_discord_rpc_status');
}

export async function takePendingDeepLinks(): Promise<DeepLinkAction[]> {
  if (!isTauriRuntime()) return [];
  return invoke<DeepLinkAction[]>('take_pending_deep_links');
}

export async function onDeepLink(cb: (action: DeepLinkAction) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<DeepLinkAction>('vera-deep-link', (ev) => cb(ev.payload));
}

export async function requestWindowAttention(critical = false): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>('request_window_attention', { critical });
}

/** Shows the launcher window, which starts hidden until the page has drawn its first full frame. */
export async function revealMainWindow(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('reveal_main_window');
}

/** Expands the window from the compact startup chooser to the full launcher bounds. */
export async function enterFullLauncher(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('enter_full_launcher');
}
