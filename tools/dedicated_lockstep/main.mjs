// SPDX-License-Identifier: GPL-3.0-only
// Dedicated lockstep starter for the native -SPAWN client and Rust relay.
// It owns admission/configuration, not game rules or frame scheduling.
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { isIPv4 } from 'node:net';
import { resolve, join } from 'node:path';
import { parseArgs } from 'node:util';
import { validateSetup } from './match.mjs';
import { createInstance, startHostedMatch } from './host.mjs';
import { createInterface } from 'node:readline';

const MAX_MAP = 16 * 1024 * 1024;
const writePrivate = (file, data) => writeFileSync(file, data, { flag: 'wx', mode: 0o600 });
const checkedFile = file => {
  const path = resolve(file);
  if (!statSync(path).isFile()) throw new Error('Expected a regular file');
  return path;
};
const required = (values, name) => {
  if (!values[name]) throw new Error(`Missing --${name}`);
  return values[name];
};
const integer = (name, value) => {
  const number = Number(value);
  if (!/^\d+$/.test(value) || !Number.isSafeInteger(number)) throw new Error(`Invalid --${name}`);
  return number;
};
function address(value, { bind = false } = {}) {
  const [ip, port, extra] = value.split(':');
  const number = Number(port);
  if (extra !== undefined || !isIPv4(ip) || !/^\d+$/.test(port ?? '')
      || number < 1 || number > 65535 || (!bind && (ip === '0.0.0.0' || ip === '255.255.255.255' || Number(ip.split('.')[0]) >= 224))) {
    throw new Error('Expected an IPv4 address and nonzero port');
  }
  return { ip, port: number, text: `${ip}:${number}` };
}
function validatedOrigin(value) {
  const url = new URL(value);
  if (url.username || url.password || url.pathname !== '/' || url.search || url.hash
      || !(url.protocol === 'https:' || (url.protocol === 'http:' && url.hostname === '127.0.0.1'))) {
    throw new Error('Origin must be HTTPS, or HTTP to 127.0.0.1 for local use');
  }
  return url.origin;
}
function newDir(path) {
  // Fail closed rather than overwriting a previous match or player profile.
  mkdirSync(path, { mode: 0o700 });
}
const format = {
  state: { type: 'string' }, 'relay-bin': { type: 'string' }, map: { type: 'string' },
  players: { type: 'string', default: '1' }, ai: { type: 'string', default: '1' },
  watchers: { type: 'string', default: '1' }, speed: { type: 'string', default: '2' },
  seed: { type: 'string', default: '4242' }, credits: { type: 'string', default: '10000' },
  listen: { type: 'string', default: '127.0.0.1:8787' },
  'relay-bind': { type: 'string', default: '127.0.0.1:5000' },
  'relay-address': { type: 'string' }, origin: { type: 'string' },
};

function hostConfig(v) {
  const executable = checkedFile(required(v, 'relay-bin'));
  const listen = address(v.listen, { bind: true });
  if (listen.ip !== '127.0.0.1') throw new Error('Admission HTTP must remain on loopback; use a trusted HTTPS reverse proxy for other machines');
  const relayBind = address(v['relay-bind'], { bind: true }).text;
  const relayAddress = address(v['relay-address'] ?? relayBind).text;
  const origin = validatedOrigin(v.origin ?? `http://${listen.text}`);
  return { executable, listen, relayBind, relayAddress, origin };
}

function matchSetup(values) {
  const map = checkedFile(required(values, 'map'));
  if (statSync(map).size > MAX_MAP) throw new Error('Map exceeds 16 MiB');
  const setup = { map: readFileSync(map), seats: values.seats };
  for (const name of ['players', 'ai', 'watchers', 'speed', 'seed', 'credits']) {
    const value = values[name] ?? format[name].default;
    setup[name] = integer(name, String(value));
  }
  validateSetup(setup);
  return setup;
}

function report(status) {
  // Local operator output has no signing material, seat tokens or commands.
  console.log(JSON.stringify({ event: 'match_status', ...status }));
}

async function serve(argv) {
  const { values: v } = parseArgs({ args: argv, options: format });
  const state = resolve(required(v, 'state'));
  const match = await startHostedMatch(matchSetup(v), hostConfig(v), state, { report });
  const stop = () => { void match.stop('instance_stop'); };
  process.once('SIGINT', stop);
  process.once('SIGTERM', stop);
  if (await match.ready) {
    console.log(`Dedicated lockstep ready: ${match.status().match_id}\nInvitations: ${state}`);
    console.log('Launch each player with play; join the independent spectator with watch. Ctrl+C stops the server.');
  }
  const result = await match.done;
  process.removeListener('SIGINT', stop);
  process.removeListener('SIGTERM', stop);
  if (result.phase === 'faulted') process.exitCode = 1;
}

async function host(argv) {
  const { values: v } = parseArgs({ args: argv, options: format });
  const root = resolve(required(v, 'state'));
  const instance = createInstance(root, hostConfig(v), { report });
  const input = createInterface({ input: process.stdin, crlfDelay: Infinity });
  const commands = input[Symbol.asyncIterator]();
  // EOF is not permission to shut down a running match. Keep an idle instance
  // alive until explicit stop or an OS stop signal.
  const keepAlive = setInterval(() => {}, 60000);
  let closing = false;
  let stopped;
  const stoppedEvent = new Promise(resolve => { stopped = resolve; });
  async function stop() {
    if (closing) return stoppedEvent;
    closing = true;
    input.close();
    try { await instance.stop(); }
    finally {
      clearInterval(keepAlive);
      process.stdin.pause();
      stopped();
    }
  }
  const signal = () => { void stop(); };
  process.once('SIGINT', signal);
  process.once('SIGTERM', signal);
  console.log(JSON.stringify({ event: 'instance_ready', ...instance.status() }));
  const start = async values => {
    const match = await instance.start(matchSetup(values));
    if (await match.ready) console.log(`Dedicated lockstep ready: ${match.status().match_id}\nInvitations: ${match.status().state}`);
  };
  try {
    if (v.map && !closing) {
      try { await start(v); }
      catch (error) { console.error(JSON.stringify({ event: 'admin_error', message: error.message })); }
    }
    for await (const line of commands) {
      if (closing) break;
      if (!line.trim()) continue;
      try {
        if (line.length > 16384) throw new Error('Admin command too long');
        const command = JSON.parse(line);
        if (command?.cmd === 'start') await start(command);
        else if (command?.cmd === 'status') console.log(JSON.stringify({ event: 'instance_status', ...instance.status() }));
        else if (command?.cmd === 'end') await instance.end();
        else if (command?.cmd === 'stop') { await stop(); break; }
        else throw new Error('Expected start, status, end or stop');
      } catch (error) {
        console.error(JSON.stringify({ event: 'admin_error', message: error.message }));
      }
    }
    await stoppedEvent;
  } finally {
    await stop();
    process.removeListener('SIGINT', signal);
    process.removeListener('SIGTERM', signal);
  }
}

async function fetchBounded(origin, path, invite, cap) {
  const response = await fetch(new URL(path, origin), {
    headers: { Authorization: `Bearer ${invite.token}` },
    redirect: 'error', signal: AbortSignal.timeout(30000),
  });
  if (!response.ok) throw new Error(`Server refused ${path} (HTTP ${response.status})`);
  const chunks = [];
  let size = 0;
  for await (const chunk of response.body) {
    size += chunk.length;
    if (size > cap) throw new Error('Response exceeds size limit');
    chunks.push(Buffer.from(chunk));
  }
  return Buffer.concat(chunks);
}

async function connect(role, argv, rejoin = false) {
  const { values: v } = parseArgs({ args: argv, options: {
    invite: { type: 'string' }, profile: { type: 'string' },
    'game-bin': { type: 'string' }, ra2: { type: 'string' },
    'prepare-only': { type: 'boolean', default: false },
  } });
  const invitationFile = checkedFile(required(v, 'invite'));
  if (statSync(invitationFile).size > 4096) throw new Error('Invalid invitation size');
  const invite = JSON.parse(readFileSync(invitationFile));
  if (invite.role !== role || !/^[A-Za-z0-9_-]{43}$/.test(invite.token ?? '')
      || !/^[0-9a-f-]{36}$/i.test(invite.match_id ?? '')) throw new Error('Wrong or invalid invitation');
  const origin = validatedOrigin(invite.origin);
  const profile = resolve(required(v, 'profile'));
  if (existsSync(profile)) throw new Error('Choose a new profile directory');
  const retail = resolve(required(v, 'ra2'));
  if (!statSync(retail).isDirectory() || /[\r\n"]/u.test(retail)) throw new Error('Invalid local retail directory');
  const executable = v['prepare-only'] ? null : checkedFile(required(v, 'game-bin'));
  const launch = JSON.parse(await fetchBounded(origin, rejoin ? '/v1/dedicated/rejoin' : '/v1/dedicated/launch', invite, 64 * 1024));
  if (launch.match_id !== invite.match_id || launch.role !== role
      || !/^[0-9a-f]{64}$/.test(launch.map_sha256 ?? '') || typeof launch.spawn_ini !== 'string') throw new Error('Invalid launch identity');
  const map = await fetchBounded(origin, '/v1/dedicated/map', invite, MAX_MAP);
  if (createHash('sha256').update(map).digest('hex') !== launch.map_sha256) throw new Error('Map digest differs');
  newDir(profile);
  if (process.platform === 'win32') writePrivate(join(profile, '.vera20k-isolated-spawn'), '');
  writePrivate(join(profile, 'spawn.ini'), launch.spawn_ini);
  writePrivate(join(profile, 'spawnmap.ini'), map);
  writePrivate(join(profile, 'VERA.INI'), `[Paths]\nGameDir="${retail}"\n[Video]\nScreenWidth=1280\nScreenHeight=720\n`);
  console.log(`Prepared ${role} profile: ${profile}`);
  if (v['prepare-only']) return;
  // Use the actual normal client and renderer, not the old D3/D4 viewer.
  // Test/benchmark environment switches must not leak into real gameplay.
  const env = { ...process.env };
  for (const name of Object.keys(env)) if (name.startsWith('VERA20K_SPAWN_')) delete env[name];
  delete env.RA2_QUICKPLAY;
  env.VERA20K_SETTINGS_DIR = profile;
  env.VERA20K_ISOLATED_SPAWN = '1';
  env.VERA20K_GAME_DIR = retail;
  const child = spawn(executable, ['--settings-dir', profile, '-SPAWN', '-WIN'], { cwd: profile, env, stdio: 'inherit' });
  try {
    const [code] = await once(child, 'exit');
    process.exitCode = code ?? 1;
  } catch {
    throw new Error('Native game launch failed');
  }
}

function usage() {
  console.log(`Usage:
  node tools/dedicated_lockstep/main.mjs serve --state NEW_DIR --relay-bin FILE --map FILE [--players 1 --ai 1 --watchers 1]
  node tools/dedicated_lockstep/main.mjs host --state NEW_DIR --relay-bin FILE [--map FILE --players 2 --ai 0]
  Host admin JSONL: {"cmd":"start","map":"FILE","players":2,"ai":0}; status; end; stop (as JSON cmd).
  node tools/dedicated_lockstep/main.mjs play --invite player-1.json --profile NEW_DIR --ra2 RETAIL --game-bin FILE
  node tools/dedicated_lockstep/main.mjs rejoin --invite player-1.json --profile NEW_DIR --ra2 RETAIL --game-bin FILE
  node tools/dedicated_lockstep/main.mjs watch --invite watch-1.json --profile NEW_DIR --ra2 RETAIL --game-bin FILE
  Serve options: --listen 127.0.0.1:8787 --relay-bind 127.0.0.1:5000 --relay-address IPv4:port --origin https://HOST
  Launch options: --prepare-only (write profile only).
  For LAN/Internet use a trusted HTTPS reverse proxy for the match API; keep the API bound to loopback.`);
}

try {
  const [action, ...argv] = process.argv.slice(2);
  if (action === 'serve') await serve(argv);
  else if (action === 'host') await host(argv);
  else if (action === 'rejoin') await connect('player', argv, true);
  else if (action === 'play') await connect('player', argv);
  else if (action === 'watch') await connect('watch', argv);
  else if (action === '--help' || action === 'help' || !action) usage();
  else { usage(); process.exitCode = 2; }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
