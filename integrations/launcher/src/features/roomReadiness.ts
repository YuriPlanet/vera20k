import type { ActiveRoomState, LauncherOnlineRoomState } from '../state/store';

type Room = LauncherOnlineRoomState;
export type Readiness = NonNullable<Room['localSync']> | 'ready' | 'notReady' | 'versionMismatch' | 'rulesMismatch';

/** The lobby resets acknowledgments on every revision but only announces a
 * continuing incompatibility once, even when the host changes settings. */
export function resetRoomReports(room: Room, sameHost = false) {
  room.readyMap = {};
  room.mapStatusMap = {};
  room.localSync = null;
  room.pendingReadyPayload = null;
  room.readyTogglePending = false;
  if (!sameHost) {
    room.allReadyNotifiedKey = null;
    room.rankedByLobby = null;
    room.compatibility.clear();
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

/** The lobby never says when a version or rules difference is gone. Its notice
 * is for show, and only the lobby can judge whether a match may start. */
export function withoutNotices(room: Room): Room {
  return { ...room, compatibility: new Map() };
}

export function roomReadiness(room: Room, name: string, local: boolean, host: boolean): Readiness {
  const issue = room.compatibility.get(name);
  if (issue) return issue;
  if (local && room.localSync) return room.localSync;
  // 0 means no verified copy. Only a transfer report (2) confirms a download.
  const map = room.mapStatusMap[name];
  if (map === 2) return 'downloading';
  if (map === 0) return 'mapNeeded';
  if (map !== 1) return 'syncing';
  if (host || room.readyMap[name] === true) return 'ready';
  return room.autoReady ? 'syncing' : 'notReady';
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

/** Unassigned members, including spectators, also have to verify the map. */
export function allParticipantsReady(room: Room, participants: Map<string, Readiness>): boolean {
  if (participants.size < 2 || room.compatibility.size) return false;
  for (const status of participants.values()) if (status !== 'ready') return false;
  const names = new Set([...participants.keys()].map(name => name.toLowerCase()));
  return room.members.every(member => member.name.toLowerCase() === 'matchbot' || names.has(member.name.toLowerCase()));
}
