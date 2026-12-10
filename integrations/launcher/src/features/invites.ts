import type {
  DeepLinkAction,
  DiscordPresencePayload,
  EngineRunningState,
} from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';

export const OFFICIAL_DISCORD_INVITE_URL = 'https://discord.gg/kmjRUn5m5F';

function hasControlChars(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    const code = s.charCodeAt(i);
    if (code < 0x20 || (code >= 0x7f && code <= 0x9f)) return true;
  }
  return false;
}

export function buildRoomDeepLink(roomName: string, password?: string | null): string {
  const cleanRoom = roomName.trim();
  const base = `vera20k://join/${encodeURIComponent(cleanRoom)}`;
  const cleanPw = (password || '').trim();
  return cleanPw ? `${base}?key=${encodeURIComponent(cleanPw)}` : base;
}

export function buildWatchDeepLink(matchId: string): string {
  return `vera20k://watch/${encodeURIComponent(matchId.trim())}`;
}

export function buildSeedDeepLink(shareCode: string): string {
  return `vera20k://seed/${encodeURIComponent(shareCode.trim().toUpperCase())}`;
}

export function buildDiscordRoomInviteText(opts: {
  roomName: string;
  mapName: string;
  playersCount: number;
  maxPlayers: number;
  format?: string;
  modName?: string | null;
  password?: string | null;
  lang: UiLang;
}): string {
  const link = buildRoomDeepLink(opts.roomName, opts.password);
  const modPart = opts.modName ? ` · Mod: ${opts.modName}` : '';
  const fmtPart = opts.format ? ` [${opts.format}]` : '';
  return pickLang(
    opts.lang,
    `⚔️ Join my VERA20k lobby: ${opts.roomName} (${opts.playersCount}/${opts.maxPlayers}) — ${opts.mapName}${fmtPart}${modPart}\n🔗 ${link}`,
    `⚔️ 加入我的 VERA20k 房间：${opts.roomName} (${opts.playersCount}/${opts.maxPlayers}) — ${opts.mapName}${fmtPart}${modPart}\n🔗 ${link}`,
    `⚔️ Tritt meiner VERA20k-Lobby bei: ${opts.roomName} (${opts.playersCount}/${opts.maxPlayers}) — ${opts.mapName}${fmtPart}${modPart}\n🔗 ${link}`,
    `⚔️ เข้าร่วมห้อง VERA20k ของฉัน: ${opts.roomName} (${opts.playersCount}/${opts.maxPlayers}) — ${opts.mapName}${fmtPart}${modPart}\n🔗 ${link}`,
    `⚔️ Vào phòng VERA20k của tôi: ${opts.roomName} (${opts.playersCount}/${opts.maxPlayers}) — ${opts.mapName}${fmtPart}${modPart}\n🔗 ${link}`
  );
}

export function buildDiscordWatchInviteText(opts: {
  matchName: string;
  mapName: string;
  format?: string;
  matchId: string;
  lang: UiLang;
}): string {
  const link = buildWatchDeepLink(opts.matchId);
  const fmtPart = opts.format ? ` [${opts.format}]` : '';
  return pickLang(
    opts.lang,
    `📺 Watch live VERA20k match: ${opts.matchName} — ${opts.mapName}${fmtPart}\n🔗 ${link}`,
    `📺 来观战 VERA20k 直播对局：${opts.matchName} — ${opts.mapName}${fmtPart}\n🔗 ${link}`,
    `📺 Schau live bei diesem VERA20k-Match zu: ${opts.matchName} — ${opts.mapName}${fmtPart}\n🔗 ${link}`,
    `📺 ชมแมตช์สด VERA20k: ${opts.matchName} — ${opts.mapName}${fmtPart}\n🔗 ${link}`,
    `📺 Xem trực tiếp trận VERA20k: ${opts.matchName} — ${opts.mapName}${fmtPart}\n🔗 ${link}`
  );
}

export function buildDiscordSeedInviteText(opts: {
  label: string;
  shareCode: string;
  players?: number;
  lang: UiLang;
}): string {
  const code = opts.shareCode.trim().toUpperCase();
  const link = buildSeedDeepLink(code);
  const pPart = opts.players ? ` (${opts.players}P)` : '';
  return pickLang(
    opts.lang,
    `🗺️ VERA20k Random Map Seed: ${opts.label}${pPart} — ${code}\n🔗 ${link}`,
    `🗺️ VERA20k 随机地图种子：${opts.label}${pPart} — ${code}\n🔗 ${link}`,
    `🗺️ VERA20k-Zufallskarten-Seed: ${opts.label}${pPart} — ${code}\n🔗 ${link}`,
    `🗺️ รหัสแผนที่สุ่ม VERA20k: ${opts.label}${pPart} — ${code}\n🔗 ${link}`,
    `🗺️ Hạt giống bản đồ ngẫu nhiên VERA20k: ${opts.label}${pPart} — ${code}\n🔗 ${link}`
  );
}

/**
 * Strictly parses a `vera20k://` deep link into a validated `DeepLinkAction`.
 * Mirrors `src-tauri/src/deep_link.rs` 1:1 for Command Palette paste & preview parity.
 */
export function parseDeepLinkUrl(raw: string): DeepLinkAction | null {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 512 || hasControlChars(trimmed)) return null;
  if (!/^vera20k:\/\//i.test(trimmed)) return null;

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }

  if (parsed.protocol.toLowerCase() !== 'vera20k:') return null;
  if (parsed.username || parsed.password || parsed.port) return null;

  const host = parsed.hostname.toLowerCase();
  const rawSeg = parsed.pathname.replace(/^\/+/, '').replace(/\/+$/, '');
  if (!rawSeg || rawSeg.includes('/')) return null;

  let decoded: string;
  try {
    decoded = decodeURIComponent(rawSeg).trim();
  } catch {
    return null;
  }
  if (!decoded || hasControlChars(decoded)) return null;

  if (host === 'join') {
    if (decoded.length > 80) return null;
    let cleanKey: string | null = null;
    for (const [k, v] of parsed.searchParams.entries()) {
      const kl = k.toLowerCase();
      if (kl === 'key' || kl === 'password') {
        const pw = v.trim();
        if (pw.length > 0 && pw.length <= 64 && !hasControlChars(pw)) {
          cleanKey = pw;
        }
        break;
      }
    }
    return { kind: 'join', roomName: decoded, password: cleanKey, raw: trimmed };
  }

  if (host === 'watch') {
    if (decoded.length > 128 || !/^[A-Za-z0-9._:-]+$/.test(decoded)) return null;
    return { kind: 'watch', matchId: decoded, raw: trimmed };
  }

  if (host === 'seed') {
    const upper = decoded.toUpperCase();
    if (upper.length < 5 || upper.length > 64 || !/^VR1-[A-Z0-9-]+$/.test(upper)) return null;
    return { kind: 'seed', shareCode: upper, raw: trimmed };
  }

  return null;
}

export interface DiscordPresenceSnapshot {
  running: EngineRunningState | null;
  inQuickMatchQueue: boolean;
  qmStartedEpochSec: number | null;
  inRoom: boolean;
  roomName: string;
  roomMapName: string;
  roomPartyId: string;
  roomPlayers: number;
  roomMaxPlayers: number;
  onlineConnected: boolean;
  activeMod: string | null;
}

export function computeDiscordPresence(snap: DiscordPresenceSnapshot): DiscordPresencePayload {
  const largeText = snap.activeMod
    ? `VERA20k — Mod: ${snap.activeMod}`
    : "VERA20k — Yuri's Revenge";

  if (snap.running) {
    const startSec = Math.floor(snap.running.startedEpochMs / 1000);
    if (snap.running.mode === 'watch') {
      return {
        details: 'Watching Live Match',
        state: snap.running.label || 'VERA 20 000 Online Relay',
        startTimestamp: startSec,
        largeImage: 'vera20k',
        largeText,
      };
    }
    const modeLabel =
      snap.running.mode === 'online'
        ? 'Online Multiplayer'
        : snap.running.mode === 'campaign'
          ? 'Campaign'
          : snap.running.mode === 'replay'
            ? 'Watching Replay'
            : 'Skirmish';
    return {
      details: `In Match — ${snap.running.label || modeLabel}`,
      state: modeLabel,
      startTimestamp: startSec,
      largeImage: 'vera20k',
      largeText,
    };
  }

  if (snap.inQuickMatchQueue) {
    return {
      details: 'Queued · 1v1 Quick Match',
      state: 'Searching for opponent',
      startTimestamp: snap.qmStartedEpochSec ?? Math.floor(Date.now() / 1000),
      largeImage: 'vera20k',
      largeText,
    };
  }

  if (snap.inRoom) {
    const cur = Math.max(1, snap.roomPlayers);
    const max = Math.max(cur, snap.roomMaxPlayers || cur);
    return {
      details: `In Lobby — ${snap.roomMapName || 'Custom Map'}`,
      state: snap.roomName || 'Multiplayer Room',
      partyId: snap.roomPartyId || 'vera20k-room',
      partySize: cur,
      partyMax: max,
      largeImage: 'vera20k',
      largeText,
    };
  }

  if (snap.onlineConnected) {
    return {
      details: 'Browsing Lobbies',
      state: 'VERA 20 000 Online',
      largeImage: 'vera20k',
      largeText,
    };
  }

  return {
    details: 'In Launcher',
    state: snap.activeMod ? `Mod: ${snap.activeMod}` : "Yuri's Revenge",
    largeImage: 'vera20k',
    largeText,
  };
}

export function formatPresencePreview(p: DiscordPresencePayload): string {
  const party = p.partySize && p.partyMax ? ` (${p.partySize}/${p.partyMax})` : '';
  return p.state ? `${p.details}${party} · ${p.state}` : `${p.details}${party}`;
}

export async function copyTextToClipboard(text: string): Promise<boolean> {
  try {
    if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fallback below for restricted webview contexts
  }
  try {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}
