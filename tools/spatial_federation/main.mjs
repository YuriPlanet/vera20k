// SPDX-License-Identifier: GPL-3.0-only
import { parseArgs } from 'node:util';
import { NativeBackend, MatchClock } from './backend.mjs';
import { createGateway } from './gateway.mjs';

const { values: args } = parseArgs({ options: {
  'play-bin': { type: 'string' }, 'ra2-dir': { type: 'string' }, map: { type: 'string' },
  seed: { type: 'string', default: '0' }, opponents: { type: 'string', default: '1' },
  difficulty: { type: 'string', default: 'hard' }, port: { type: 'string', default: '0' },
  'max-ticks': { type: 'string' }, help: { type: 'boolean' },
} });
if (args.help) {
  console.log('Usage: node tools/spatial_federation/main.mjs --play-bin PATH --ra2-dir PATH --map PATH [--seed N] [--opponents 0..7] [--difficulty hard] [--port N] [--max-ticks N]');
} else {
  const integer = (name, min, max) => {
    const raw = args[name]; const n = Number(raw);
    if (!/^\d+$/.test(raw ?? '') || !Number.isSafeInteger(n) || n < min || n > max) throw new Error(`invalid --${name}`);
    return n;
  };
  for (const name of ['play-bin', 'ra2-dir', 'map']) if (!args[name]) throw new Error(`missing --${name}`);
  const seed = integer('seed', 0, 0xffffffff), opponents = integer('opponents', 0, 7), port = integer('port', 0, 65535);
  if (!['easy', 'normal', 'hard', 'vera'].includes(args.difficulty)) throw new Error('invalid difficulty');
  const nativeArgs = ['--ra2-dir', args['ra2-dir'], '--map', args.map, '--seed', String(seed), '--opponents', String(opponents), '--difficulty', args.difficulty];
  if (args['max-ticks'] !== undefined) nativeArgs.push('--max-ticks', String(integer('max-ticks', 1, Number.MAX_SAFE_INTEGER)));
  const backend = new NativeBackend(args['play-bin'], nativeArgs);
  const clock = new MatchClock(backend);
  const { server, token } = createGateway(clock);
  const shutdown = () => { clock.stop(); server.close(); server.closeAllConnections(); };
  process.once('SIGINT', shutdown); process.once('SIGTERM', shutdown);
  try {
    await clock.start({ map: args.map, seed });
    await new Promise((resolve, reject) => { server.once('error', reject); server.listen(port, '127.0.0.1', resolve); });
    console.log(JSON.stringify({ url: `http://127.0.0.1:${server.address().port}`, token, backend: 'native-single-sim', protocol: 'diagnostic-v1' }));
  } catch (error) { shutdown(); throw error; }
}
