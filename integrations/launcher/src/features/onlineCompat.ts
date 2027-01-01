import type { ProbeResult } from '../backend/tauriBridge';
import type { RoomAiSeatMetadata, RoomBotSeat, RoomSeat } from '../state/catalog';

/**
 * All 30 selectable player colors in VERA20k (`docs/en/skirmish-colors.md`):
 * - Indices 0..7: Yuri's Revenge retail colors (exact order)
 * - Index 8: reserved for Observer (not a player swatch)
 * - Indices 9..30: VERA20k's 22 extended lobby colors (`src/rules/skirmish_colors.ini`)
 */
export interface LobbyColorDef {
  index: number;
  name: string;
  nameZh: string;
  nameDe: string;
  nameTh: string;
  nameVi: string;
  hex: string;
  retail: boolean;
}

export const OBSERVER_COLOR_INDEX = 8;

export const LOBBY_COLORS: readonly LobbyColorDef[] = [
  // Retail 0..7
  { index: 0, name: 'Gold', nameZh: '金色', nameDe: 'Gold', nameTh: 'ทอง', nameVi: 'Vàng kim', hex: '#FACC15', retail: true },
  { index: 1, name: 'Crimson', nameZh: '深红', nameDe: 'Karminrot', nameTh: 'แดงเข้ม', nameVi: 'Đỏ thẫm', hex: '#EF4444', retail: true },
  { index: 2, name: 'Azure', nameZh: '天蓝', nameDe: 'Azurblau', nameTh: 'ฟ้าคราม', nameVi: 'Xanh thiên thanh', hex: '#3B82F6', retail: true },
  { index: 3, name: 'Emerald', nameZh: '翠绿', nameDe: 'Smaragdgrün', nameTh: 'เขียวมรกต', nameVi: 'Xanh lục bảo', hex: '#22C55E', retail: true },
  { index: 4, name: 'Amber', nameZh: '橙色', nameDe: 'Orange', nameTh: 'ส้ม', nameVi: 'Cam', hex: '#F97316', retail: true },
  { index: 5, name: 'Cyan', nameZh: '青色', nameDe: 'Cyan', nameTh: 'ฟ้าอมเขียว', nameVi: 'Xanh lơ', hex: '#06B6D4', retail: true },
  { index: 6, name: 'Violet', nameZh: '紫罗兰', nameDe: 'Violett', nameTh: 'ม่วง', nameVi: 'Tím', hex: '#A855F7', retail: true },
  { index: 7, name: 'Magenta', nameZh: '品红', nameDe: 'Magenta', nameTh: 'ชมพูบานเย็น', nameVi: 'Hồng sẫm', hex: '#EC4899', retail: true },
  // VERA20k extended 9..30 (`src/rules/skirmish_colors.ini`, skipping 8 = Observer)
  { index: 9, name: 'Burgundy', nameZh: '酒红', nameDe: 'Burgunderrot', nameTh: 'แดงไวน์', nameVi: 'Đỏ rượu vang', hex: '#780014', retail: false },
  { index: 10, name: 'Rose', nameZh: '玫瑰粉', nameDe: 'Rosa', nameTh: 'ชมพูกุหลาบ', nameVi: 'Hồng phấn', hex: '#FC7693', retail: false },
  { index: 11, name: 'Hot Pink', nameZh: '亮粉', nameDe: 'Knallpink', nameTh: 'ชมพูสด', nameVi: 'Hồng rực', hex: '#FF00A8', retail: false },
  { index: 12, name: 'Plum', nameZh: '梅紫', nameDe: 'Pflaume', nameTh: 'ม่วงลูกพลัม', nameVi: 'Tím mận', hex: '#AA0067', retail: false },
  { index: 13, name: 'Brown', nameZh: '棕色', nameDe: 'Braun', nameTh: 'น้ำตาล', nameVi: 'Nâu', hex: '#904E00', retail: false },
  { index: 14, name: 'Tan', nameZh: '沙褐', nameDe: 'Sandbraun', nameTh: 'น้ำตาลทราย', nameVi: 'Nâu cát', hex: '#C38F50', retail: false },
  { index: 15, name: 'Bronze', nameZh: '古铜', nameDe: 'Bronze', nameTh: 'ทองแดง', nameVi: 'Đồng cổ', hex: '#BEB60B', retail: false },
  { index: 16, name: 'Lime', nameZh: '青柠', nameDe: 'Limette', nameTh: 'เขียวมะนาว', nameVi: 'Xanh chanh', hex: '#ABEB00', retail: false },
  { index: 17, name: 'Olive', nameZh: '橄榄绿', nameDe: 'Olivgrün', nameTh: 'เขียวมะกอก', nameVi: 'Xanh ô liu', hex: '#868C35', retail: false },
  { index: 18, name: 'Neon Green', nameZh: '荧光绿', nameDe: 'Neongrün', nameTh: 'เขียวนีออน', nameVi: 'Xanh neon', hex: '#08FF00', retail: false },
  { index: 19, name: 'Forest', nameZh: '森绿', nameDe: 'Waldgrün', nameTh: 'เขียวป่า', nameVi: 'Xanh rừng', hex: '#027808', retail: false },
  { index: 20, name: 'Mint', nameZh: '薄荷绿', nameDe: 'Mintgrün', nameTh: 'เขียวมิ้นต์', nameVi: 'Xanh bạc hà', hex: '#87FFC5', retail: false },
  { index: 21, name: 'Sea Green', nameZh: '海绿', nameDe: 'Seegrün', nameTh: 'เขียวน้ำทะเล', nameVi: 'Xanh biển', hex: '#23C899', retail: false },
  { index: 22, name: 'Teal', nameZh: '蓝绿', nameDe: 'Blaugrün', nameTh: 'เขียวนกเป็ดน้ำ', nameVi: 'Xanh mòng két', hex: '#009184', retail: false },
  { index: 23, name: 'Sky Azure', nameZh: '晴空蓝', nameDe: 'Himmelblau', nameTh: 'ฟ้าสดใส', nameVi: 'Xanh da trời', hex: '#22B6D7', retail: false },
  { index: 24, name: 'Royal Blue', nameZh: '皇家蓝', nameDe: 'Königsblau', nameTh: 'น้ำเงินรอยัลบลู', nameVi: 'Xanh hoàng gia', hex: '#222FD7', retail: false },
  { index: 25, name: 'Navy', nameZh: '海军蓝', nameDe: 'Marineblau', nameTh: 'กรมท่า', nameVi: 'Xanh hải quân', hex: '#16247D', retail: false },
  { index: 26, name: 'Steel Blue', nameZh: '钢蓝', nameDe: 'Stahlblau', nameTh: 'ฟ้าน้ำเงินเหล็ก', nameVi: 'Xanh thép', hex: '#07647D', retail: false },
  { index: 27, name: 'Periwinkle', nameZh: '长春花蓝', nameDe: 'Immergrünblau', nameTh: 'ฟ้าอมม่วง', nameVi: 'Xanh tím nhạt', hex: '#8796FF', retail: false },
  { index: 28, name: 'Electric Violet', nameZh: '电紫', nameDe: 'Elektroviolett', nameTh: 'ม่วงนีออน', nameVi: 'Tím điện quang', hex: '#6F00FF', retail: false },
  { index: 29, name: 'Lavender', nameZh: '薰衣草', nameDe: 'Lavendel', nameTh: 'ม่วงลาเวนเดอร์', nameVi: 'Tím oải hương', hex: '#7A5DAF', retail: false },
  { index: 30, name: 'Orchid', nameZh: '兰紫', nameDe: 'Orchidee', nameTh: 'ม่วงกล้วยไม้', nameVi: 'Tím phong lan', hex: '#E15AFF', retail: false },
] as const;

export function getLobbyColor(index: number): LobbyColorDef {
  return (
    LOBBY_COLORS.find((c) => c.index === index) ||
    LOBBY_COLORS[((index % 8) + 8) % 8]
  );
}

export function getLobbyColorHex(index: number): string {
  if (index === OBSERVER_COLOR_INDEX) return '#94A3B8';
  return getLobbyColor(index).hex;
}

export function isValidPlayerColorIndex(index: number): boolean {
  return Number.isInteger(index) && index >= 0 && index <= 30 && index !== OBSERVER_COLOR_INDEX;
}

/**
 * Canonical Yuri's Revenge `MPModesMD.ini` multiplayer modes plus dynamic mod mode fallback.
 */
export interface OnlineGameModeDef {
  id: number;
  label: string;
  labelZh: string;
  labelDe: string;
  class: 'Battle' | 'ManBattle' | 'Siege' | 'Unholy' | 'FreeForAll' | 'Cooperative';
  allies_allowed: boolean;
  must_ally: boolean;
  override_file: string;
  map_filter: string;
  random_maps_allowed: boolean;
  ui_name_key: string;
  tooltip_key: string;
  allowsAi: boolean;
}

export const RETAIL_ONLINE_MODES: readonly OnlineGameModeDef[] = [
  {
    id: 1,
    label: 'Battle',
    labelZh: '标准对战',
    labelDe: 'Schlacht',
    class: 'Battle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPBattleMD.ini',
    map_filter: 'standard',
    random_maps_allowed: true,
    ui_name_key: 'GUI:Battle',
    tooltip_key: 'STT:ModeBattle',
    allowsAi: true,
  },
  {
    id: 2,
    label: 'Free For All',
    labelZh: '自由混战',
    labelDe: 'Jeder gegen jeden',
    class: 'FreeForAll',
    allies_allowed: false,
    must_ally: false,
    override_file: 'MPFreeForAllMD.ini',
    map_filter: 'standard',
    random_maps_allowed: true,
    ui_name_key: 'GUI:FreeForAll',
    tooltip_key: 'STT:ModeFreeForAll',
    allowsAi: true,
  },
  {
    id: 4,
    label: 'Unholy Alliance',
    labelZh: '邪恶联盟',
    labelDe: 'Unheilige Allianz',
    class: 'Unholy',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPUnholyMD.ini',
    map_filter: 'standard',
    random_maps_allowed: false,
    ui_name_key: 'GUI:UnholyAlliance',
    tooltip_key: 'STT:ModeUnholyAlliance',
    allowsAi: false,
  },
  {
    id: 5,
    label: 'Megawealth',
    labelZh: '巨富模式',
    labelDe: 'Megareichtum',
    class: 'ManBattle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPMWMD.ini',
    map_filter: 'megawealth',
    random_maps_allowed: false,
    ui_name_key: 'GUI:Megawealth',
    tooltip_key: 'STT:ModeMegawealth',
    allowsAi: false,
  },
  {
    id: 6,
    label: 'Duel',
    labelZh: '决斗模式',
    labelDe: 'Duell',
    class: 'ManBattle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPDuelMD.ini',
    map_filter: 'duel',
    random_maps_allowed: false,
    ui_name_key: 'GUI:Duel',
    tooltip_key: 'STT:ModeDuel',
    allowsAi: false,
  },
  {
    id: 7,
    label: 'Meat Grinder',
    labelZh: '绞肉机',
    labelDe: 'Fleischwolf',
    class: 'ManBattle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPMeatMD.ini',
    map_filter: 'meatgrind',
    random_maps_allowed: false,
    ui_name_key: 'GUI:MeatGrind',
    tooltip_key: 'STT:ModeMeatGrind',
    allowsAi: false,
  },
  {
    id: 8,
    label: 'Naval War',
    labelZh: '海战模式',
    labelDe: 'Seekrieg',
    class: 'ManBattle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPNavalMD.ini',
    map_filter: 'navalwar',
    random_maps_allowed: false,
    ui_name_key: 'GUI:NavalWar',
    tooltip_key: 'STT:ModeNavalWar',
    allowsAi: false,
  },
  {
    id: 9,
    label: 'Team Game',
    labelZh: '团队对战',
    labelDe: 'Teamspiel',
    class: 'Battle',
    allies_allowed: true,
    must_ally: true,
    override_file: 'MPTeamMD.ini',
    map_filter: 'teamgame',
    random_maps_allowed: false,
    ui_name_key: 'GUI:TeamGame',
    tooltip_key: 'STT:ModeTeamGame',
    allowsAi: true,
  },
  {
    id: 3,
    label: 'Cooperative',
    labelZh: '合作任务',
    labelDe: 'Koop',
    class: 'Cooperative',
    allies_allowed: false,
    must_ally: false,
    override_file: 'MPCoopMD.ini',
    map_filter: 'cooperative',
    random_maps_allowed: false,
    ui_name_key: 'GUI:Cooperative',
    tooltip_key: 'STT:ModeCooperative',
    allowsAi: false,
  },
] as const;

export const RA2_ONLINE_MODES: readonly OnlineGameModeDef[] = [
  {
    id: 1,
    label: 'Battle',
    labelZh: '标准对战',
    labelDe: 'Schlacht',
    class: 'Battle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPBattle.ini',
    map_filter: 'standard',
    random_maps_allowed: true,
    ui_name_key: 'GUI:Battle',
    tooltip_key: 'STT:ModeBattle',
    allowsAi: true,
  },
  {
    id: 2,
    label: 'Free For All',
    labelZh: '自由混战',
    labelDe: 'Jeder gegen jeden',
    class: 'FreeForAll',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPFreeForAll.ini',
    map_filter: 'standard',
    random_maps_allowed: true,
    ui_name_key: 'GUI:FreeForAll',
    tooltip_key: 'STT:ModeFreeForAll',
    allowsAi: true,
  },
  {
    id: 4,
    label: 'Unholy Alliance',
    labelZh: '邪恶联盟',
    labelDe: 'Unheilige Allianz',
    class: 'Unholy',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPUnholy.ini',
    map_filter: 'standard',
    random_maps_allowed: false,
    ui_name_key: 'GUI:UnholyAlliance',
    tooltip_key: 'STT:ModeUnholyAlliance',
    allowsAi: false,
  },
  {
    id: 5,
    label: 'Megawealth',
    labelZh: '巨富模式',
    labelDe: 'Megareichtum',
    class: 'ManBattle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPMW.ini',
    map_filter: 'megawealth',
    random_maps_allowed: false,
    ui_name_key: 'GUI:Megawealth',
    tooltip_key: 'STT:ModeMegawealth',
    allowsAi: false,
  },
  {
    id: 6,
    label: 'Duel',
    labelZh: '决斗模式',
    labelDe: 'Duell',
    class: 'ManBattle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPDuel.ini',
    map_filter: 'duel',
    random_maps_allowed: false,
    ui_name_key: 'GUI:Duel',
    tooltip_key: 'STT:ModeDuel',
    allowsAi: false,
  },
  {
    id: 7,
    label: 'Meat Grinder',
    labelZh: '绞肉机',
    labelDe: 'Fleischwolf',
    class: 'ManBattle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPMeat.ini',
    map_filter: 'meatgrind',
    random_maps_allowed: false,
    ui_name_key: 'GUI:MeatGrind',
    tooltip_key: 'STT:ModeMeatGrind',
    allowsAi: false,
  },
  {
    id: 8,
    label: 'Naval War',
    labelZh: '海战模式',
    labelDe: 'Seekrieg',
    class: 'ManBattle',
    allies_allowed: true,
    must_ally: false,
    override_file: 'MPNaval.ini',
    map_filter: 'navalwar',
    random_maps_allowed: false,
    ui_name_key: 'GUI:NavalWar',
    tooltip_key: 'STT:ModeNavalWar',
    allowsAi: false,
  },
  {
    id: 3,
    label: 'Cooperative',
    labelZh: '合作任务',
    labelDe: 'Koop',
    class: 'Cooperative',
    allies_allowed: false,
    must_ally: false,
    override_file: 'MPCoop.ini',
    map_filter: 'cooperative',
    random_maps_allowed: false,
    ui_name_key: 'GUI:Cooperative',
    tooltip_key: 'STT:ModeCooperative',
    allowsAi: false,
  },
] as const;

export const UPGRADE_CRATE_LIMIT_VALUES = [2, 4, 8, 16, 32, 64, 128, 256, 512, 1024] as const;

export function normalizeUpgradeCrateLimit(raw: unknown): number {
  const n = Number(raw ?? 0);
  return Number.isInteger(n) && n >= 2 && n <= 1024 ? n : 0;
}

const WINDOWS_RESERVED_DEVICE_RE = /^(?:CON|CONIN\$|CONOUT\$|PRN|AUX|NUL|COM[0-9]|LPT[0-9])(?:\.|$)/i;

/**
 * Validates that a remote room `selected_map_file` is a safe bare retail map filename
 * (no directory separators, drive letters, UNC paths, control chars, `spawnmap.ini`,
 * or Windows reserved device names) before passing it to `probe_room_map`.
 */
export function isSafeBareLogicalMapName(name: string): boolean {
  if (!name || name !== name.trim()) return false;
  if (name === '.' || name === '..') return false;
  if (/[/\\:\u0000-\u001f\u007f]/.test(name)) return false;
  if (name.toLowerCase() === 'spawnmap.ini') return false;
  if (WINDOWS_RESERVED_DEVICE_RE.test(name)) return false;
  return true;
}

export function getAvailableOnlineModesForEdition(
  probe: ProbeResult | null,
  edition: 'yr' | 'ra2' = 'yr'
): OnlineGameModeDef[] {
  if (edition === 'ra2') {
    return RA2_ONLINE_MODES.filter((m) => m.class !== 'Cooperative');
  }
  return getAvailableOnlineModes(probe);
}

export function detectRoomEdition(
  officialRuleset: Record<string, unknown> | null | undefined,
  launchMode?: Record<string, unknown> | null
): 'yr' | 'ra2' {
  if (officialRuleset && typeof officialRuleset === 'object') {
    const files = Array.isArray(officialRuleset.files) ? officialRuleset.files : [];
    const firstName =
      files[0] && typeof files[0] === 'object'
        ? String((files[0] as Record<string, unknown>).name || '').toLowerCase()
        : '';
    if (firstName === 'rules.ini') return 'ra2';
    if (firstName === 'rulesmd.ini') return 'yr';
    const ver = String(officialRuleset.version || '').toLowerCase();
    if (ver.startsWith('ra2-')) return 'ra2';
    if (ver.startsWith('yr-')) return 'yr';
  }
  const overrideFile = String(launchMode?.override_file || '').toLowerCase();
  if (overrideFile && RA2_ONLINE_MODES.some((m) => m.override_file.toLowerCase() === overrideFile)) {
    return 'ra2';
  }
  return 'yr';
}

export function resolveOnlineGameModeForEdition(
  modeIdOrLabel: number | string,
  probe: ProbeResult | null,
  edition: 'yr' | 'ra2' = 'yr'
): OnlineGameModeDef {
  if (edition !== 'ra2') {
    return resolveOnlineGameMode(modeIdOrLabel, probe);
  }
  if (typeof modeIdOrLabel === 'number') {
    const byId = RA2_ONLINE_MODES.find((m) => m.id === modeIdOrLabel);
    if (byId) return byId;
  } else {
    const low = modeIdOrLabel.trim().toLowerCase();
    if (low === 'ffa' || low === 'free for all' || low === 'freeforall') {
      return RA2_ONLINE_MODES[1];
    }
    const byName = RA2_ONLINE_MODES.find(
      (m) => m.label.toLowerCase() === low || m.class.toLowerCase() === low
    );
    if (byName) return byName;
  }
  return RA2_ONLINE_MODES[0];
}

/**
 * Returns the selectable online room modes supported by both Protocol v4 and `-SPAWN`
 * network launches (`src/app/frontend/spawn_ini.rs` admits stock modes; Cooperative requires authored
 * `C0,...` campaign records and is excluded from room hosting until co-op authoring exists).
 */
export function getAvailableOnlineModes(probe: ProbeResult | null): OnlineGameModeDef[] {
  const hostableStock = RETAIL_ONLINE_MODES.filter((m) => m.class !== 'Cooperative');
  const probed = probe?.game_modes;
  if (!probed || probed.length === 0) {
    return [...hostableStock];
  }
  const byId = new Map<number, OnlineGameModeDef>();
  for (const m of hostableStock) {
    byId.set(m.id, m);
  }
  const out: OnlineGameModeDef[] = [];
  for (const pm of probed) {
    const known = byId.get(pm.id);
    if (known) {
      out.push(known);
    }
  }
  return out.length > 0 ? out : [...hostableStock];
}

export function resolveOnlineGameMode(
  modeIdOrLabel: number | string,
  probe: ProbeResult | null
): OnlineGameModeDef {
  const modes = getAvailableOnlineModes(probe);
  if (typeof modeIdOrLabel === 'number') {
    const byId = modes.find((m) => m.id === modeIdOrLabel) || RETAIL_ONLINE_MODES.find((m) => m.id === modeIdOrLabel);
    if (byId) return byId;
  } else {
    const low = modeIdOrLabel.trim().toLowerCase();
    if (low === 'ffa' || low === 'free for all' || low === 'freeforall') {
      return modes.find((m) => m.id === 2) || RETAIL_ONLINE_MODES[1];
    }
    const byName =
      modes.find((m) => m.label.toLowerCase() === low || m.class.toLowerCase() === low) ||
      RETAIL_ONLINE_MODES.find((m) => m.label.toLowerCase() === low || m.class.toLowerCase() === low);
    if (byName) return byName;
  }
  return modes[0] || RETAIL_ONLINE_MODES[0];
}

export function buildProtocolModeDescriptor(mode: OnlineGameModeDef): Record<string, unknown> {
  return {
    allies_allowed: mode.allies_allowed,
    class: mode.class,
    id: mode.id,
    map_filter: mode.map_filter,
    must_ally: mode.must_ally,
    override_file: mode.override_file,
    random_maps_allowed: mode.random_maps_allowed,
    tooltip_key: mode.tooltip_key,
    ui_name_key: mode.ui_name_key,
  };
}

/**
 * Builds the JSON object for the `Vera-Changes` Protocol v4 sign-in header
 * (`docs/en/lobby-protocol.md` § Sign-in headers & `agreement::changes_header`).
 * Returns `null` if no probe data is available yet (so we don't misreport stock retail).
 */
export function buildVeraChangesJson(
  probe: ProbeResult | null,
  activeModTitle: string | null = null
): string | null {
  const parts = probe?.rules_parts;
  if (!parts) return null;

  const utf8Encoder = new TextEncoder();
  const sanitizeText = (raw: string): string => {
    let out = '';
    let byteLen = 0;
    for (const ch of raw) {
      const code = ch.codePointAt(0) ?? 0;
      if (code < 0x20 || (code >= 0x7f && code <= 0x9f)) continue;
      if (/\p{Cf}/u.test(ch)) continue;
      const chBytes = utf8Encoder.encode(ch).length;
      if (byteLen + chBytes > 64) break;
      out += ch;
      byteLen += chBytes;
    }
    return out.trim();
  };

  const payload: Record<string, unknown> = {};
  const settings = (parts.settings || {}) as Record<string, unknown>;

  const modInfo = settings.mod as { title?: string } | null | undefined;
  const modTitle = sanitizeText((modInfo?.title || activeModTitle || '').trim());
  if (modTitle) {
    payload.mod = modTitle;
  }
  if (settings.ini_roots_stock === false || settings.ra2 === true) {
    payload.ini_roots = true;
  }
  if (settings.ares === 'on' || settings.ares === 'off') {
    payload.ares = settings.ares;
  }
  if (settings.kratos === true) {
    payload.kratos = true;
  }
  if (settings.phobos === true) {
    payload.phobos = true;
  }

  const changedFiles: string[] = [];
  for (const f of parts.files || []) {
    if (!f.changed) continue;
    const src = String(f.source || '');
    if (src === 'loose' || src.startsWith('mix:')) {
      const label = sanitizeText(src.startsWith('mix:') ? src.slice(4) : f.name);
      if (label && !changedFiles.some((x) => x.toLowerCase() === label.toLowerCase())) {
        changedFiles.push(label);
      }
    }
  }
  if (changedFiles.length > 0) {
    payload.files = changedFiles.slice(0, 32);
    payload.count = Math.min(65535, changedFiles.length);
  }

  return JSON.stringify(payload);
}

/**
 * Resolves a `/page` or `/r` recipient case-insensitively against room and visited-lobby
 * member rosters, returning the exact server-canonical nickname and whether `visit: true`
 * is needed to reach them (`docs/en/lobby-protocol.md:159-164`).
 */
export function resolvePageRecipient(
  rawName: string,
  inRoom: boolean,
  visitingLobby: boolean,
  roomMembers: readonly { name: string }[],
  lobbyMembers: readonly { name: string }[]
): { canonicalName: string; visit: boolean } | null {
  const targetLower = rawName.trim().toLowerCase();
  if (!targetLower) return null;
  if (inRoom) {
    const inRoomHit = roomMembers.find((m) => m.name.toLowerCase() === targetLower);
    if (inRoomHit) {
      return { canonicalName: inRoomHit.name, visit: false };
    }
    if (visitingLobby) {
      const inLobbyHit = lobbyMembers.find((m) => m.name.toLowerCase() === targetLower);
      if (inLobbyHit) {
        return { canonicalName: inLobbyHit.name, visit: true };
      }
    }
    return null;
  }
  const lobbyHit = lobbyMembers.find((m) => m.name.toLowerCase() === targetLower);
  if (lobbyHit) {
    return { canonicalName: lobbyHit.name, visit: false };
  }
  return null;
}

/**
 * Exact Weyl + mix32 hash matching VERA20k `src/app/shell_wol/quick_match.rs::seat_draw`.
 */
export function quickMatchSeatDraw(seed: number, k: number): number {
  let x = ((seed >>> 0) + Math.imul((k + 1) >>> 0, 0x9e3779b9)) >>> 0;
  x = Math.imul((x ^ (x >>> 16)) >>> 0, 0x7feb352d) >>> 0;
  x = Math.imul((x ^ (x >>> 15)) >>> 0, 0x846ca68b) >>> 0;
  return (x ^ (x >>> 16)) >>> 0;
}

export interface QuickMatchPlayerPick {
  name: string;
  country: number; // -2 for Random, else country index
  color: number; // -2 for Random, else 0..7
}

export interface ResolvedQuickMatchSeats {
  host: { name: string; country: number; color: number };
  guest: { name: string; country: number; color: number };
}

/**
 * Resolves Quick Match `COU`/`COL` requests identically to VERA20k's `resolve_pairing_picks`
 * + `draw_random_picks`: host first, colliding guest color becomes Random and draws from
 * remaining retail colors (0..7).
 */
export function resolveQuickMatchPicks(
  seed: number,
  host: QuickMatchPlayerPick,
  guest: QuickMatchPlayerPick,
  selectableCountries: readonly number[]
): ResolvedQuickMatchSeats {
  const countries = selectableCountries.length > 0 ? selectableCountries : [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
  const HOUSE_COLOR_COUNT = 8;

  const isValidCountry = (c: number) => countries.includes(c);
  const isValidColor = (c: number) => Number.isInteger(c) && c >= 0 && c < HOUSE_COLOR_COUNT;

  const seats = [
    {
      name: host.name,
      country: isValidCountry(host.country) ? host.country : countries[0],
      countryRandom: host.country === -2 || !isValidCountry(host.country),
      color: isValidColor(host.color) ? host.color : 0,
      colorRandom: host.color === -2 || !isValidColor(host.color),
    },
    {
      name: guest.name,
      country: isValidCountry(guest.country) ? guest.country : countries[0],
      countryRandom: guest.country === -2 || !isValidCountry(guest.country),
      color: isValidColor(guest.color) ? guest.color : 1,
      colorRandom: guest.color === -2 || !isValidColor(guest.color),
    },
  ];

  // Guest picking the host's concrete color turns Random (quick_match.rs:1611)
  if (!seats[0].colorRandom && !seats[1].colorRandom && seats[0].color === seats[1].color) {
    seats[1].colorRandom = true;
  }

  let drawIdx = 0;
  const nextDraw = () => quickMatchSeatDraw(seed, drawIdx++);

  for (let i = 0; i < seats.length; i++) {
    const held = new Set<number>();
    for (let j = 0; j < seats.length; j++) {
      if (j !== i && !seats[j].colorRandom) held.add(seats[j].color);
    }
    if (seats[i].countryRandom) {
      seats[i].country = countries[nextDraw() % countries.length];
      seats[i].countryRandom = false;
    }
    if (seats[i].colorRandom) {
      const free: number[] = [];
      for (let c = 0; c < HOUSE_COLOR_COUNT; c++) {
        if (!held.has(c)) free.push(c);
      }
      seats[i].color = free[nextDraw() % free.length];
      seats[i].colorRandom = false;
    }
  }

  return {
    host: { name: seats[0].name, country: seats[0].country, color: seats[0].color },
    guest: { name: seats[1].name, country: seats[1].country, color: seats[1].color },
  };
}

export function pickQuickMatchMapIndex(seed: number, poolSize: number): number {
  if (poolSize <= 0) return 0;
  return (seed >>> 0) % poolSize;
}

export type ParsedChatCommand =
  | { kind: 'chat'; text: string }
  | { kind: 'action'; text: string }
  | { kind: 'page'; to: string; text: string }
  | { kind: 'reply'; to: string | null; text: string }
  | { kind: 'balance' }
  | { kind: 'locate'; name: string };

export function parseLobbyChatCommand(
  rawInput: string,
  lastPageSender: string | null
): ParsedChatCommand {
  const trimmed = rawInput.trim();
  if (!trimmed.startsWith('/')) {
    return { kind: 'chat', text: trimmed };
  }
  const low = trimmed.toLowerCase();
  if (low === '/balance') {
    return { kind: 'balance' };
  }
  const meMatch = /^\/me\s+(.+)$/i.exec(trimmed);
  if (meMatch) {
    return { kind: 'action', text: meMatch[1].trim() };
  }
  const pageMatch = /^\/(?:page|msg|w|whisper)\s+(\S+)\s+(.+)$/i.exec(trimmed);
  if (pageMatch) {
    return { kind: 'page', to: pageMatch[1].trim(), text: pageMatch[2].trim() };
  }
  const replyMatch = /^\/(?:r|reply)\s+(.+)$/i.exec(trimmed);
  if (replyMatch) {
    return { kind: 'reply', to: lastPageSender, text: replyMatch[1].trim() };
  }
  const locateMatch = /^\/locate\s+(\S+)$/i.exec(trimmed);
  if (locateMatch) {
    return { kind: 'locate', name: locateMatch[1].trim() };
  }
  return { kind: 'chat', text: trimmed };
}

export function classifyLobbyError(errorMessage: string): 'upgrade_required' | 'maintenance' | 'other' {
  const low = errorMessage.toLowerCase();
  if (low.includes('(upgrade_required)') || low.includes('http 426')) {
    return 'upgrade_required';
  }
  if (low.includes('(maintenance)')) {
    return 'maintenance';
  }
  return 'other';
}

export function hasNewReleasePhrase(phrases: unknown): boolean {
  if (!Array.isArray(phrases)) return false;
  return phrases.some(
    (entry) =>
      entry &&
      typeof entry === 'object' &&
      (entry as Record<string, unknown>).key === 'NewRelease'
  );
}

/**
 * Computes lowercase SHA-256 hex digest of `start_staging` for random-map rooms (`staging_digest`),
 * or `""` for authored maps.
 */
export async function computeStagingDigestHex(startStaging: unknown): Promise<string> {
  if (typeof startStaging !== 'string' || !startStaging) return '';
  if (typeof crypto !== 'undefined' && crypto.subtle?.digest) {
    const bytes = new TextEncoder().encode(startStaging);
    const buf = await crypto.subtle.digest('SHA-256', bytes);
    return Array.from(new Uint8Array(buf))
      .map((b) => b.toString(16).padStart(2, '0'))
      .join('');
  }
  return '';
}

const KNOWN_BOOLEAN_HOST_RULES = new Set([
  'unit_rebalance',
  'dropship_loadout',
  'fix_original_bugs',
  'retail_pathfinding',
  'automation_allowed',
]);

/**
 * Extracts active `launch.options.host_rules` entries that the Desktop Launcher does not
 * directly edit so host handover and subsequent host publishes keep them intact.
 * Whitelists known `HostRules` schema fields (because the engine uses `deny_unknown_fields`)
 * and omits retired `personal_rules` and default/inactive values (`false`, `0`, `null`).
 */
export function extractPreservedHostRules(prevHostRules: unknown): Record<string, unknown> {
  if (!prevHostRules || typeof prevHostRules !== 'object' || Array.isArray(prevHostRules)) {
    return {};
  }
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(prevHostRules as Record<string, unknown>)) {
    if (KNOWN_BOOLEAN_HOST_RULES.has(key)) {
      if (value === true) out[key] = true;
      continue;
    }
    if (key === 'wasm_budget') {
      if (typeof value === 'number' && Number.isInteger(value) && value > 0 && value <= 0xffff_ffff) {
        out[key] = value;
      }
    }
  }
  return out;
}

/**
 * Clears preserved unmodeled room rules and options from a cached `hostOptions` snapshot
 * when the host explicitly clicks Reset Rules, while keeping map metadata intact.
 */
export function stripPreservedHostOptionsForReset(
  prevHostOptions: Record<string, unknown> | null
): Record<string, unknown> | null {
  if (!prevHostOptions) return null;
  const next: Record<string, unknown> = { ...prevHostOptions };
  delete next.auto_ready;
  delete next.cooperative_difficulty;
  if (next.launch && typeof next.launch === 'object' && !Array.isArray(next.launch)) {
    const nextLaunch: Record<string, unknown> = { ...(next.launch as Record<string, unknown>) };
    if (nextLaunch.options && typeof nextLaunch.options === 'object' && !Array.isArray(nextLaunch.options)) {
      const nextOpts: Record<string, unknown> = { ...(nextLaunch.options as Record<string, unknown>) };
      delete nextOpts.host_rules;
      delete nextOpts.seat_credits;
      delete nextOpts.shroud;
      delete nextOpts.tiberium_grows;
      delete nextOpts.default_ai_difficulty;
      nextLaunch.options = nextOpts;
    }
    next.launch = nextLaunch;
  }
  return next;
}

/** Match native seat credits by the incoming raw row and exact occupant.
 * An absent player identifies an AI. Never infer a missing row from array order.
 */
export function seatCreditsFor(raw: unknown, row: unknown, player?: string): RoomSeat['seatCredits'] {
  if (!Array.isArray(raw) || raw.length > 120) return;
  if (typeof row !== 'number' || !Number.isInteger(row) || row < 0 || row >= 120) return;
  const entries = raw.filter((entry) => entry?.row === row);
  if (entries.length !== 1) return;
  const entry = entries[0];
  if (entry.player !== player) return;
  if (player !== undefined && (!player || new TextEncoder().encode(player).length > 64)) return;
  if (!Number.isInteger(entry.credits) || entry.credits < 0 || entry.credits > 1_000_000) return;
  if (Object.keys(entry).some((key) => key !== 'row' && key !== 'player' && key !== 'credits')) return;
  return player === undefined ? { credits: entry.credits } : { player, credits: entry.credits };
}

const BOT_FILE_NAME_MAX_BYTES = 64;
const BOT_SHA256_RE = /^[0-9a-f]{64}$/;
const BOT_FILE_NAME_RE = /^[A-Za-z0-9][A-Za-z0-9._ -]*\.wasm$/i;

export function isValidBotFileName(name: string): boolean {
  return (
    name.length > '.wasm'.length &&
    name.length <= BOT_FILE_NAME_MAX_BYTES &&
    BOT_FILE_NAME_RE.test(name)
  );
}

export function isValidBotSha256(digest: string): boolean {
  return BOT_SHA256_RE.test(digest);
}

function parseSlotIndexSet(raw: unknown): Set<number> {
  const out = new Set<number>();
  if (!Array.isArray(raw)) return out;
  for (const item of raw) {
    if (typeof item === 'number' && Number.isInteger(item) && item >= 0 && item <= 255) {
      out.add(item);
    }
  }
  return out;
}

export function cloneAiSeatMetadata(meta?: RoomAiSeatMetadata): RoomAiSeatMetadata | undefined {
  if (!meta) return undefined;
  const out: RoomAiSeatMetadata = {};
  if (meta.modAi) out.modAi = true;
  if (meta.originalAi) out.originalAi = true;
  if (meta.legacyCommander) out.legacyCommander = true;
  if (meta.previousVera) out.previousVera = true;
  if (meta.botSeat && !meta.modAi) {
    out.botSeat = { file: meta.botSeat.file, sha256: meta.botSeat.sha256 };
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

/**
 * Extracts per-AI-seat controller overrides and Wasm bot assignments from a wire `launch` object,
 * indexed by each opponent's wire `raw_slot_index`.
 */
export function extractAiSeatMetadataBySlot(
  launch: Record<string, unknown>
): Map<number, RoomAiSeatMetadata> {
  const modAiSlots = parseSlotIndexSet(launch.mod_ai_slots);
  const originalAiSlots = parseSlotIndexSet(launch.original_ai_slots);
  const legacyCommanderSlots = parseSlotIndexSet(launch.legacy_commander_slots);
  const previousVeraSlots = parseSlotIndexSet(launch.previous_vera_slots);
  const botSeatsBySlot = new Map<number, RoomBotSeat>();
  if (Array.isArray(launch.bot_seats)) {
    for (const raw of launch.bot_seats) {
      if (!raw || typeof raw !== 'object' || Array.isArray(raw)) continue;
      const entry = raw as Record<string, unknown>;
      const slot = entry.raw_slot_index;
      const file = entry.file;
      const sha256 = entry.sha256;
      if (
        typeof slot !== 'number' ||
        !Number.isInteger(slot) ||
        slot < 0 ||
        slot > 255 ||
        typeof file !== 'string' ||
        typeof sha256 !== 'string' ||
        !isValidBotFileName(file) ||
        !isValidBotSha256(sha256) ||
        modAiSlots.has(slot) ||
        botSeatsBySlot.has(slot)
      ) {
        continue;
      }
      botSeatsBySlot.set(slot, { file, sha256 });
    }
  }

  const allSlots = new Set<number>([
    ...modAiSlots,
    ...originalAiSlots,
    ...legacyCommanderSlots,
    ...previousVeraSlots,
    ...botSeatsBySlot.keys(),
  ]);
  const out = new Map<number, RoomAiSeatMetadata>();
  for (const slot of allSlots) {
    const meta: RoomAiSeatMetadata = {};
    if (modAiSlots.has(slot)) meta.modAi = true;
    if (originalAiSlots.has(slot)) meta.originalAi = true;
    if (legacyCommanderSlots.has(slot)) meta.legacyCommander = true;
    if (previousVeraSlots.has(slot)) meta.previousVera = true;
    const botSeat = botSeatsBySlot.get(slot);
    if (botSeat && !meta.modAi) meta.botSeat = botSeat;
    if (Object.keys(meta).length > 0) out.set(slot, meta);
  }
  return out;
}

export interface WireBotSeat {
  raw_slot_index: number;
  file: string;
  sha256: string;
}

export interface LaunchAiControllerWireFields {
  mod_ai_slots?: number[];
  original_ai_slots?: number[];
  legacy_commander_slots?: number[];
  previous_vera_slots?: number[];
  bot_seats?: WireBotSeat[];
}

/**
 * Re-indexes preserved AI controller overrides and Wasm bot seats to match each AI opponent's
 * current `raw_slot_index` (`firstAiSlotIndex + i`), omitting empty arrays.
 */
export function buildLaunchAiControllerFields(
  aiSeats: readonly { aiMetadata?: RoomAiSeatMetadata }[],
  firstAiSlotIndex: number
): LaunchAiControllerWireFields {
  const modAiSlots: number[] = [];
  const originalAiSlots: number[] = [];
  const legacyCommanderSlots: number[] = [];
  const previousVeraSlots: number[] = [];
  const botSeats: WireBotSeat[] = [];

  aiSeats.forEach((seat, i) => {
    const meta = seat.aiMetadata;
    if (!meta) return;
    const rawSlotIndex = firstAiSlotIndex + i;
    if (rawSlotIndex < 0 || rawSlotIndex > 255) return;
    if (meta.modAi) modAiSlots.push(rawSlotIndex);
    if (meta.originalAi) originalAiSlots.push(rawSlotIndex);
    if (meta.legacyCommander) legacyCommanderSlots.push(rawSlotIndex);
    if (meta.previousVera) previousVeraSlots.push(rawSlotIndex);
    if (
      meta.botSeat &&
      !meta.modAi &&
      isValidBotFileName(meta.botSeat.file) &&
      isValidBotSha256(meta.botSeat.sha256)
    ) {
      botSeats.push({
        raw_slot_index: rawSlotIndex,
        file: meta.botSeat.file,
        sha256: meta.botSeat.sha256,
      });
    }
  });

  const out: LaunchAiControllerWireFields = {};
  if (modAiSlots.length > 0) out.mod_ai_slots = modAiSlots;
  if (originalAiSlots.length > 0) out.original_ai_slots = originalAiSlots;
  if (legacyCommanderSlots.length > 0) out.legacy_commander_slots = legacyCommanderSlots;
  if (previousVeraSlots.length > 0) out.previous_vera_slots = previousVeraSlots;
  if (botSeats.length > 0) out.bot_seats = botSeats;
  return out;
}
