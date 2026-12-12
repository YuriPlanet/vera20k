import type { ChatMessage } from '../state/catalog';
import { L, state } from '../state/store';
import { formatTimeFromEpoch } from '../ui/dom';
import { playText } from './playText';
import { isRoomNotice, noteCompatibility, participantReadiness } from './roomReadiness';

type Tone = NonNullable<ChatMessage['notice']>;

/** The roster shows progress immediately. Only settled changes belong in room chat. */
export function createRoomNotices(refresh: () => void) {
  const room = state.online.room;
  let speed = '';
  let speedTimer: number | undefined;
  let statusTimer: number | undefined;
  let pending = '';
  let announcedReady = '';
  let announcedMap = '';
  let unrankedReason = '';
  let ranking: ChatMessage | undefined;
  let progress: ChatMessage | undefined;
  const warnings = new Map<string, { problem: string; line: ChatMessage }>();

  function remove(line?: ChatMessage) {
    if (!line) return;
    const index = room.roomChatLines.indexOf(line);
    if (index >= 0) room.roomChatLines.splice(index, 1);
  }

  function forget(name: string) {
    remove(warnings.get(name)?.line);
    warnings.delete(name);
  }

  function reset() {
    window.clearTimeout(speedTimer);
    window.clearTimeout(statusTimer);
    pending = speed = announcedReady = announcedMap = unrankedReason = '';
    remove(ranking);
    remove(progress);
    ranking = progress = undefined;
    for (const name of warnings.keys()) forget(name);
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
    if (transfers.length && announcedMap !== map) {
      return { kind: 'transfer' as const, key: map, transfers, mapName };
    }
    if (room.compatibility.size || !room.members.every(m => participants.has(m.name)) ||
        !names.every(name => participants.get(name) === 'ready')) return;
    const key = JSON.stringify([map, names.sort()]);
    if (announcedReady !== key) return { kind: 'ready' as const, key };
  }

  function observe() {
    const next = status();
    const id = next ? next.kind + next.key : '';
    if (id === pending) return;
    window.clearTimeout(statusTimer);
    pending = id;
    if (!next) return;
    const lines = room.roomChatLines;
    statusTimer = window.setTimeout(() => {
      pending = '';
      // Re-read after the delay so a finished download, changed roster or
      // late mismatch never leaves a misleading line in the conversation.
      if (lines !== room.roomChatLines) return;
      const current = status();
      if (!current || current.kind !== next.kind || current.key !== next.key) return;
      remove(progress);
      if (current.kind === 'ready') {
        for (const name of warnings.keys()) forget(name);
        announcedReady = current.key;
        progress = add('ready', playText('roomReady'));
      } else {
        announcedReady = '';
        announcedMap = current.key;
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
    const problem = room.compatibility.get(name)!;
    // A later report may identify the host instead of the first guest.
    // Retire only the superseded notice, never a player's own words.
    for (const [player, warning] of warnings) {
      if (room.compatibility.get(player) !== warning.problem) forget(player);
    }
    if (warnings.has(name)) return true;
    if (progress?.notice === 'ready') remove(progress);
    announcedReady = '';
    const rules = problem === 'rulesMismatch';
    const text = playText(rules ? 'roomRules' : 'roomVersion').replace('{name}', () => name);
    const line = add('warning', text, sentAt, details);
    warnings.set(name, { problem, line });
    return true;
  }

  return { reset, settings, observe, receive, forget };
}
