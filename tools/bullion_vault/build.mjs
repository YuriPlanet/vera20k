// Rebuild the two Wasm files from the checked-in module sources with the VERA20k SDK.
import { execFileSync } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [, , sdk, mode] = process.argv;
if (!sdk || (mode && mode !== '--check')) {
  throw new Error('Usage: node build.mjs <wasm-sdk/typescript> [--check]');
}
const here = fileURLToPath(new URL('.', import.meta.url));
const cli = resolve(sdk, 'bin', 'vera20k.js');
const mod = resolve(here, '../../data/Mods/BullionVault');
const work = mkdtempSync(join(tmpdir(), 'bullion-vault-'));
try {
  // Generated bindings and intermediate outputs stay outside the mod.
  for (const part of ['rules', 'ui', 'terms.ts', 'offers.mjs', 'offers.json']) {
    cpSync(join(here, part), join(work, part), { recursive: true });
  }
  execFileSync(process.execPath, ['offers.mjs'], { cwd: work, stdio: 'inherit' });
  for (const part of ['rules', 'ui']) {
    execFileSync(process.execPath, [cli, 'build'], { cwd: join(work, part), stdio: 'inherit' });
  }
  const outputs = [
    ['catalog.ts', join(here, 'catalog.ts')],
    ['rules/vera.json', join(here, 'rules/vera.json')],
    ['rules/build/rules.wasm', join(mod, 'rules.wasm')],
    ['ui/build/ui.wasm', join(mod, 'ui.wasm')],
  ];
  for (const [file, dest] of outputs) {
    const bytes = readFileSync(join(work, file));
    if (!mode) writeFileSync(dest, bytes);
    else if (!bytes.equals(readFileSync(dest))) throw new Error('Rebuild required for ' + file);
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
