import type { ActiveRoomState, LauncherOnlineRoomState } from '../state/store';

type Room = LauncherOnlineRoomState;
export type Readiness = NonNullable<Room['localSync']> | 'ready' | 'versionMismatch' | 'rulesMismatch';

/** Reset reports together. A build difference survives new settings, but not a new room or host. */
export function resetRoomReports(room: Room, sameHost = false) {
  room.readyMap = {};
  room.mapStatusMap = {};
  room.localSync = null;
  if (!sameHost) room.allReadyNotifiedKey = null;
  for (const [name, issue] of room.compatibility) {
    if (!sameHost || issue !== 'versionMismatch') room.compatibility.delete(name);
  }
}

export function isRoomNotice(room: Room, payload: Record<string, unknown>): boolean {
  const sender = payload.from as { player_id?: string; name?: string } | undefined;
  return room.inRoom && !payload.private && !payload.visit && !payload.action &&
    sender?.player_id === '00000000-0000-0000-0000-000000000000' && sender.name === 'VERA20k';
}

/** Only the lobby supplies structured compatibility notices. Never interpret player chat. */
export function noteCompatibility(room: Room, payload: Record<string, unknown>): boolean {
  if (!isRoomNotice(room, payload) || !Array.isArray(payload.phrases)) return false;
  const first = payload.phrases[0];
  const name = first?.values?.name;
  if (typeof name !== 'string' || !name || !room.members.some(m => m.name === name)) return false;
  switch (first.key) {
    case 'VersionMismatch':
    case 'BuildMismatch':
    case 'ReleaseMismatch':
    case 'HostReleaseMismatch':
      room.compatibility.set(name, 'versionMismatch');
      return true;
    case 'RulesMismatch':
    case 'RulesDifferFromHost':
    case 'HostRulesMismatch':
    case 'HostRulesDifferFromOthers': {
      // When all reports arrive the lobby may identify the host instead of the first guest.
      const host = name === room.hostName;
      for (const [player, issue] of room.compatibility) {
        if (issue === 'rulesMismatch' && (host || player === room.hostName)) room.compatibility.delete(player);
      }
      if (room.compatibility.get(name) !== 'versionMismatch') room.compatibility.set(name, 'rulesMismatch');
      return true;
    }
    default: return false;
  }
}

export function roomReadiness(room: Room, name: string, local: boolean, host: boolean): Readiness {
  const issue = room.compatibility.get(name);
  if (issue) return issue;
  if (local && room.localSync) return room.localSync;
  // 0 means no verified copy. Only a transfer report (2) confirms a download.
  const map = room.mapStatusMap[name];
  if (map === 2) return 'downloading';
  if (map === 0) return 'mapNeeded';
  return host || room.readyMap[name] === true ? 'ready' : 'syncing';
}

/** Both the room header and chat count spectators and exclude computer seats. */
export function participantReadiness(room: Room, roster: ActiveRoomState, live: boolean) {
  const participants = new Map<string, Readiness>();
  for (const seat of [...roster.seats, ...roster.spectators]) {
    if ('isAi' in seat && seat.isAi) continue;
    const host = 'isHost' in seat ? seat.isHost : seat.name === room.hostName;
    participants.set(seat.name, live ? roomReadiness(room, seat.name, seat.isMe, host) : 'ready');
  }
  return participants;
}
