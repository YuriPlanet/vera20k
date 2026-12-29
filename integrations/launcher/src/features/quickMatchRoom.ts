import { joinLobbyRoom, type LobbyEventsPayload } from '../backend/tauriBridge';
import type { QuickMatchPairing } from '../state/catalog';
import { state } from '../state/store';

/** The room that the host's launcher opens for a match. */
export const quickMatchRoomName = (match: QuickMatchPairing) => `${match.host.name}'s_game`;

/** Joins a room that the player has picked, even that of a match they cancelled before. */
export function joinPickedRoom(name: string, key = ''): Promise<LobbyEventsPayload> {
  const { qm } = state.online;
  if (qm.dropped && name.toLowerCase() === quickMatchRoomName(qm.dropped).toLowerCase()) qm.dropped = null;
  return joinLobbyRoom(name, key);
}
