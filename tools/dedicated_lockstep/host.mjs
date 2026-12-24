// SPDX-License-Identifier: GPL-3.0-only
// Local service lifecycle. The native relay, not this process, owns the
// ordered timeline. A failed relay cannot be restarted on its old journal.
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { createWriteStream, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createMatch, configuredSeats, validateSetup } from './match.mjs';

const privateFile = (path, data) => writeFileSync(path, data, { flag: 'wx', mode: 0o600, flush: true });
const privateDir = path => mkdirSync(path, { mode: 0o700 });
const terminal = new Set(['finished', 'cancelled', 'storage_failed', 'agreement_mismatch', 'desync']);
const phasePattern = /^VERA20k local match phase=(absent|starting|running|paused|finished|cancelled|storage_failed|agreement_mismatch|desync) head=(\d+) next=(\d+) active=(\d+) ready=(\d+) silent=(\d+)$/;

export function parseRelayStatus(line) {
  const parsed = phasePattern.exec(line.trim());
  if (!parsed) return null;
  const [, phase, ...values] = parsed;
  const [head, next, active, ready, silent] = values.map(Number);
  if (![head, next, active, ready, silent].every(Number.isSafeInteger) || head > 0xffffffff
      || next < 1 || active > 0xffffffff || ready > 0xffffffff || silent > 0xffffffff
      || (silent & ~active) !== 0) return null;
  return { phase, head, next, active, ready, silent };
}

// One match per child and private directory. The instance owns the child until
// it has exited, its output has drained and HTTP has shut down.
export async function startHostedMatch(setup, config, state, {
  spawnRelay = spawn, startupMs = 15000, heartbeatMs = 10000, drainMs = 4000, report = () => {},
} = {}) {
  validateSetup(setup);
  privateDir(state);
  const journal = join(state, 'relay-journal');
  privateDir(journal);
  const key = randomBytes(32).toString('hex');
  let frontier = null;
  let heard = 0;
  let phase = 'starting';
  let reason = null;
  let terminalReceipt = null;
  let httpClosed = Promise.resolve();
  let child = null;
  let log = null;
  let startupTimer, heartbeatTimer, killTimer;
  let exit = null;
  let closed = false;
  let listening = false;
  let childClosed = false;
  let finishing = false;
  let readySettled = false;
  let resolveReady, resolveDone;
  const ready = new Promise(resolve => { resolveReady = resolve; });
  const done = new Promise(resolve => { resolveDone = resolve; });
  const match = createMatch(setup, {
    key, relayAddress: config.relayAddress, origin: config.origin,
    relayStatus: () => !reason && performance.now() - heard <= Math.min(heartbeatMs, 2500) ? frontier : null,
    canLaunch: () => !exit && !reason && !terminalReceipt,
  });
  const manifest = { match_id: match.matchId, map_sha256: match.mapHash,
    players: setup.players, ai: setup.ai, watchers: setup.watchers, speed: setup.speed,
    seed: setup.seed, credits: setup.credits, seats: configuredSeats(setup), relay_address: config.relayAddress,
    service_origin: config.origin, created_at: new Date().toISOString() };
  privateFile(join(state, 'match.json'), JSON.stringify(manifest, null, 2));
  privateFile(join(state, 'map.ini'), setup.map);
  const status = () => ({ match_id: match.matchId, state, phase, reason: reason ?? terminalReceipt?.reason ?? null,
    relay_pid: child?.pid ?? null, frontier, exit, closed });
  const settleReady = value => {
    if (!readySettled) { readySettled = true; resolveReady(value); }
  };
  const finish = async () => {
    if (finishing || !childClosed || !reason) return;
    finishing = true;
    clearTimeout(killTimer);
    // The child has exited and both pipes have closed. Finish flushing the
    // relay log before the instance allows another match.
    if (log && !log.closed) {
      const drained = new Promise(resolve => log.once('close', resolve));
      log.end();
      await drained;
    }
    await httpClosed;
    closed = true;
    try {
      privateFile(join(state, 'result.json'), JSON.stringify({
        ...status(), finished_at: new Date().toISOString(),
        // This is the relay's last observed frontier, never a claimed
        // simulation snapshot or a signed game outcome.
      }, null, 2));
    } catch {
      phase = 'faulted';
      reason = 'result_archive_failed';
    }
    settleReady(false);
    report(status());
    resolveDone(status());
  };
  const stop = (why = 'operator_end', finalPhase = 'stopped') => {
    if (!reason) {
      reason = terminalReceipt?.reason ?? why;
      phase = terminalReceipt?.phase ?? finalPhase;
      clearTimeout(startupTimer);
      clearInterval(heartbeatTimer);
      // Stop accepting requests immediately; any outstanding request loses
      // its connection. A new match gets a new UUID, key and invites.
      if (listening) {
        httpClosed = new Promise(resolve => match.server.close(() => resolve()));
        match.server.closeAllConnections();
      }
      if (child && !childClosed && !exit) {
        child.kill();
        killTimer = setTimeout(() => { if (!childClosed) child.kill('SIGKILL'); }, 4000);
      }
      if (!child) childClosed = true;
      void finish();
    }
    return done;
  };
  const controller = { status, ready, done, stop };
  let bound = false;
  const publishReady = () => {
    if (!bound || !frontier || reason || readySettled) return;
    try {
      for (const invite of match.invites) {
        privateFile(join(state, invite.filename), JSON.stringify(invite.value, null, 2));
      }
    } catch {
      void stop('invitation_archive_failed', 'faulted');
      return;
    }
    clearTimeout(startupTimer);
    phase = 'waiting';
    settleReady(true);
    report(status());
  };
  const onLine = line => {
    if (reason) return;
    if (line.startsWith('VERA20k relay listening on ')) {
      bound = true;
      publishReady();
    }
    const current = parseRelayStatus(line);
    if (!current) return;
    // The room may not yet exist. Once observed, losing the room without a
    // terminal receipt is a fault, not proof that a game ended normally.
    const previous = frontier;
    heard = performance.now();
    // Keep the terminal receipt even after the native archive grace expires.
    // Leave the relay available until the operator explicitly ends/starts a
    // match, so clients can receive terminal records and spectators can drain.
    if (terminalReceipt) return;
    if ((previous && previous.phase !== 'absent' && current.phase === 'absent')
        || (previous && (current.head < previous.head || current.next < previous.next))) {
      void stop('relay_frontier_lost', 'faulted');
      return;
    }
    frontier = current;
    publishReady();
    if (terminal.has(current.phase)) {
      const normal = current.phase === 'finished' || current.phase === 'cancelled';
      terminalReceipt = { reason: 'relay_' + current.phase, phase: normal ? current.phase : 'faulted' };
      phase = terminalReceipt.phase;
      try {
        privateFile(join(state, 'terminal.json'), JSON.stringify(status(), null, 2));
      } catch {
        terminalReceipt = null;
        void stop('terminal_archive_failed', 'faulted');
        return;
      }
      report(status());
    } else if (readySettled) {
      const nextPhase = current.phase === 'absent' ? 'waiting' : current.phase;
      if (phase !== nextPhase) { phase = nextPhase; report(status()); }
    }
  };
  try {
    match.server.listen(config.listen.port, config.listen.ip);
    await once(match.server, 'listening');
    listening = true;
    match.server.on('error', () => { void stop('admission_server_error', 'faulted'); });
    // Never inherit deployment settings or archive a reusable signing key.
    // Environment names on Windows are case insensitive.
    const env = Object.fromEntries(Object.entries(process.env)
      .filter(([name]) => !/^(VERA_RELAY_|STATE_DIRECTORY$|CREDENTIALS_DIRECTORY$)/i.test(name)));
    env.VERA_RELAY_BIND = config.relayBind;
    env.VERA_RELAY_STATE_DIR = journal;
    env.VERA_RELAY_TICKET_KEY = key;
    env.VERA_RELAY_LOCAL_MATCH = match.matchId.replaceAll('-', '');
    log = createWriteStream(join(state, 'relay.log'), { flags: 'wx', mode: 0o600 });
    log.on('error', () => { void stop('relay_log_error', 'faulted'); });
    child = spawnRelay(config.executable, [], { env, cwd: state, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
    child.stdout.pipe(log, { end: false });
    child.stderr.pipe(log, { end: false });
    let partial = '';
    child.stderr.on('data', chunk => {
      partial += chunk.toString('utf8');
      let end;
      while ((end = partial.indexOf('\n')) !== -1) {
        onLine(partial.slice(0, end));
        partial = partial.slice(end + 1);
      }
      if (partial.length > 4096) partial = '';
    });
    child.once('error', () => { void stop('relay_process_error', 'faulted'); });
    // A descendant holding a pipe open can delay close indefinitely after
    // exit. Only bound the drain after the OS confirms the relay has exited.
    let drainTimer;
    const onClose = (code, signal) => {
      if (childClosed) return;
      clearTimeout(drainTimer);
      childClosed = true;
      exit = { code, signal };
      if (!reason) void stop('relay_exited', 'faulted');
      else void finish();
    };
    child.once('close', onClose);
    child.once('exit', (code, signal) => {
      exit = { code, signal };
      clearTimeout(killTimer);
      drainTimer = setTimeout(() => {
        child.stdout.destroy();
        child.stderr.destroy();
        onClose(code, signal);
      }, drainMs);
    });
    startupTimer = setTimeout(() => { void stop('relay_startup_timeout', 'faulted'); }, startupMs);
    heartbeatTimer = setInterval(() => {
      if (readySettled && performance.now() - heard > heartbeatMs) void stop('relay_heartbeat_timeout', 'faulted');
      // The ticket/standalone admission service has a one-day lifetime.
      if (!reason && Date.now() - Date.parse(manifest.created_at) >= 86400000) {
        void stop('match_lifetime_expired', 'stopped');
      }
    }, Math.min(1000, heartbeatMs));
  } catch {
    void stop('match_start_failed', 'faulted');
  }
  return controller;
}

// An explicitly configured sequence of matches, not an automatic rotation.
// A fresh root is mandatory, so no old journal is overwritten or reopened.
export function createInstance(root, config, options = {}) {
  privateDir(root);
  let count = 0;
  let current = null;
  let starting = false;
  let shuttingDown = false;
  let startComplete = null;
  const status = () => ({ instance: root, phase: starting ? 'starting' : current?.status().phase ?? 'idle',
    current: current?.status() ?? null });
  return {
    status,
    async start(setup) {
      if (shuttingDown || starting || (current && !current.status().closed
          && !['finished', 'cancelled', 'faulted'].includes(current.status().phase))) throw new Error('Instance busy');
      validateSetup(setup);
      starting = true;
      let complete;
      startComplete = new Promise(resolve => { complete = resolve; });
      try {
        if (current && !current.status().closed) await current.stop('next_match');
        if (shuttingDown) throw new Error('Instance stopping');
        current = await startHostedMatch(setup, config, join(root, 'match-' + String(++count).padStart(4, '0')), options);
        if (shuttingDown) void current.stop('instance_stop');
        return current;
      } finally {
        starting = false;
        complete();
      }
    },
    async end() {
      if (starting) throw new Error('Instance starting');
      if (current && !current.status().closed) await current.stop();
      return status();
    },
    async stop() {
      shuttingDown = true;
      if (starting) await startComplete;
      if (current && !current.status().closed) await current.stop('instance_stop');
      return status();
    },
  };
}
