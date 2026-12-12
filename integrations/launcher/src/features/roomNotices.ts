import type { ChatMessage } from '../state/catalog';
import { L, state } from '../state/store';
import { formatTimeFromEpoch } from '../ui/dom';
import { playText } from './playText';
import { allParticipantsReady, isRoomNotice, noteCompatibility, participantReadiness } from './roomReadiness';

type Tone = NonNullable<ChatMessage['notice']>;

/** The roster shows progress immediately. Only settled changes belong in room chat. */
export function createRoomNotices(refresh: () => void, onReady: () => void) {
  const room = state.online.room;
  let speed = '';
  let speedTimer: number | undefined;
  let statusTimer: number | undefined;
  let pending = '';
  let displayed = '';
  let lastJoin = '';
  const hostConflicts = new Set<string>();
  let unrankedReason = '';
  let ranking: ChatMessage | undefined;
  let progress: ChatMessage | undefined;
  const versionWarnings = new Map<string, ChatMessage>();

  function remove(line?: ChatMessage) {
    if (!line) return;
    const index = room.roomChatLines.indexOf(line);
    if (index >= 0) room.roomChatLines.splice(index, 1);
  }

  function forget(name: string) {
    remove(versionWarnings.get(name));
    versionWarnings.delete(name);
    if (lastJoin === name) lastJoin = '';
    if (hostConflicts.delete(name) && !hostConflicts.size) {
      // HostReleaseMismatch names the host even though the newly joined
      // member introduced the build difference.
      if (room.compatibility.get(room.hostName) === 'versionMismatch') room.compatibility.delete(room.hostName);
      remove(versionWarnings.get(room.hostName));
      versionWarnings.delete(room.hostName);
    }
  }

  function reset() {
    window.clearTimeout(speedTimer);
    window.clearTimeout(statusTimer);
    pending = speed = displayed = lastJoin = unrankedReason = '';
    hostConflicts.clear();
    remove(ranking);
    remove(progress);
    ranking = progress = undefined;
    for (const name of versionWarnings.keys()) forget(name);
  }

  function add(notice: Tone, text: string, sentAt?: number, details?: string) {
    const lines = room.roomChatLines;
    const line = { from: 'System', system: true, notice, time: formatTimeFromEpoch(sentAt), text, details };
    lines.push(line);
    if (lines.length > 250) lines.splice(0, lines.length - 250);
    if (notice === 'warning' && (!state.chatOpen || state.chatChannel !== 'room')) {
      state.chatUnread.room = true;
    }
    return line;
  }

  // Compare server-confirmed settings. The host can edit the local draft before its echo.
  function settings(value: string) {
    if (!room.inRoom || room.isQuickMatch) return;
    // The lobby stops posting odds when there is no contest between sides.
    // Do not carry the previous verdict or its explanation into that setup.
    const launch = room.hostOptions?.launch as {
      mode?: { class?: string; allies_allowed?: boolean };
      humans?: { role?: string; slot?: { team?: { Team?: number } } }[];
    } | undefined;
    const players = Array.isArray(launch?.humans) ? launch.humans.filter(h => h.role !== 'Observer') : [];
    const sides = new Set(players.map(h => h.slot?.team?.Team));
    if (launch?.mode?.class === 'Cooperative' || players.length < 2 ||
        (launch?.mode?.allies_allowed && (sides.has(undefined) || sides.size < 2))) {
      room.rankedByLobby = null;
      unrankedReason = '';
      remove(ranking);
      ranking = undefined;
    }
    window.clearTimeout(speedTimer);
    if (!speed || speed === value) {
      speed = value;
      return;
    }
    const lines = room.roomChatLines;
    speedTimer = window.setTimeout(() => {
      if (!room.inRoom || !state.online.connected || room.roomChatLines !== lines) return;
      speed = value;
      add('change', playText('roomSpeed').replace('{speed}', value.split(' (')[0]));
      refresh();
    }, 500);
  }

  function status() {
    if (!room.inRoom || !state.online.connected || room.isQuickMatch || room.activeMatchId || room.startPending) return;
    const participants = participantReadiness(room, state.activeRoom, true);
    if (participants.size < 2) return;
    const meta = room.hostOptions?.map_metadata as { source_sha256?: string; display_name?: string } | undefined;
    const mapName = typeof meta?.display_name === 'string' ? meta.display_name.trim() : '';
    const map = meta?.source_sha256 || mapName || state.activeRoom.mapId;
    const names = [...participants.keys()];
    const transfers = names.filter(name => participants.get(name) === 'downloading');
    if (transfers.length) {
      return { kind: 'transfer' as const, key: JSON.stringify([map, transfers]), transfers, mapName };
    }
    if (allParticipantsReady(room, participants)) {
      return { kind: 'ready' as const, key: JSON.stringify([map, names.sort()]) };
    }
  }

  function observe() {
    const next = status();
    const id = next ? next.kind + next.key : '';
    if (progress && (id !== displayed || (next?.kind === 'ready' && !room.allReadyNotifiedKey))) {
      remove(progress);
      progress = undefined;
      displayed = '';
      refresh();
    }
    if (id === pending || progress) return;
    window.clearTimeout(statusTimer);
    pending = '';
    if (!next || (next.kind === 'ready' && room.allReadyNotifiedKey === next.key)) return;
    pending = id;
    const lines = room.roomChatLines;
    statusTimer = window.setTimeout(() => {
      pending = '';
      // Re-read after the delay so a finished download, changed roster or
      // late mismatch never leaves a misleading line in the conversation.
      if (lines !== room.roomChatLines) return;
      const current = status();
      if (!current || current.kind !== next.kind || current.key !== next.key) return;
      displayed = id;
      if (current.kind === 'ready') {
        room.allReadyNotifiedKey = current.key;
        progress = add('ready', playText('roomReady'));
        onReady();
      } else {
        const { transfers, mapName } = current;
        const names = transfers.slice(0, 2).join(', ') + (transfers.length > 2 ? ` +${transfers.length - 2}` : '');
        progress = add('transfer', transfers.length === 1 && mapName
          ? playText('roomTransfer').replace('{name}', () => names).replace('{map}', () => mapName)
          : [playText('downloading'), mapName, names].filter(Boolean).join(' · '));
      }
      refresh();
    }, next.kind === 'transfer' ? 2500 : 900);
  }

  /** Only handle structured service events. Player text and private chat always pass through. */
  function receive(payload: Record<string, unknown>) {
    if (!isRoomNotice(room, payload) || !Array.isArray(payload.phrases)) return false;
    const phrases = payload.phrases;
    const sentAt = typeof payload.sent_at === 'number' ? payload.sent_at : undefined;
    const details = typeof payload.text === 'string' ? payload.text : undefined;
    // Odds already appear in the header. Preserve the server's explanation if a
    // game won't count, without repeating it on every change in team strength.
    if (phrases.length && phrases.every(p => ['Odds', 'Ranked', 'Unranked', 'BalanceHint'].includes(p?.key))) {
      const unranked = phrases.find(p => p.key === 'Unranked');
      if (unranked) room.rankedByLobby = false;
      else if (phrases.some(p => p.key === 'Ranked')) room.rankedByLobby = true;
      const reason = unranked ? JSON.stringify(unranked.values?.reason ?? unranked.key) : '';
      if (reason === unrankedReason) return true;
      unrankedReason = reason;
      remove(ranking);
      ranking = reason && unranked.values?.reason?.key !== 'UnrankedByHost'
        ? add('change', L('Unranked', '非排位赛', 'Ungewertet', 'ไม่จัดอันดับ', 'Không xếp hạng'), sentAt, details)
        : undefined;
      return true;
    }
    if (!noteCompatibility(room, payload)) return false;
    const name: string = phrases[0].values.name;
    room.allReadyNotifiedKey = null;
    if (phrases[0].key === 'HostReleaseMismatch' && lastJoin && lastJoin !== name) hostConflicts.add(lastJoin);
    // The lobby compares effective gameplay data, but its list of personal
    // file changes predates applying the room's INIs. Keep the difference
    // on the roster without blaming a file that may not be used.
    if (room.compatibility.get(name) !== 'versionMismatch' || versionWarnings.has(name)) return true;
    const text = playText('roomVersion').replace('{name}', () => name);
    versionWarnings.set(name, add('warning', text, sentAt, details));
    return true;
  }

  return { reset, settings, observe, receive, forget, joined: (name: string) => { lastJoin = name; } };
}
