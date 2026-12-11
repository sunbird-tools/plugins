import { createHash, createPublicKey } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { deepStrictEqual } from 'node:assert/strict';
import { readIndex } from './publish.mjs';

const [source, output] = process.argv.slice(2);
const pub = readFileSync(new URL('public-key.hex', import.meta.url), 'utf8').trim();
const key = createPublicKey({
  key: Buffer.from('302a300506032b6570032100' + pub, 'hex'), type: 'spki', format: 'der',
});
const index = join(source, 'index.json');
const releases = readIndex(index, key);
if (!releases.length) throw Error('Empty signed index');

// Only files named by the signed snapshot belong in the public artifact.
for (const entry of releases) {
  const { name, version, sha256, native = {} } = entry;
  if (!/^[a-z][a-z0-9-]{0,63}$/.test(name) || !/^\d+\.\d+\.\d+$/.test(version))
    throw Error('Invalid release path');
  const dir = join(source, name, version);
  const dest = join(output, name, version);
  mkdirSync(dest, { recursive: true });
  const manifest = readFileSync(join(dir, 'manifest.json'));
  deepStrictEqual(JSON.parse(manifest), entry);
  writeFileSync(join(dest, 'manifest.json'), manifest);
  for (const [file, digest] of Object.entries({ ...native, 'plugin.wasm': sha256 })) {
    if (file !== 'plugin.wasm' && !/^[a-z0-9_-]+\.(so|dll|dylib)$/.test(file))
      throw Error('Invalid native asset name');
    const bytes = readFileSync(join(dir, file));
    if (createHash('sha256').update(bytes).digest('hex') !== digest)
      throw Error('Hash mismatch for ' + join(dir, file));
    writeFileSync(join(dest, file), bytes);
  }
}
writeFileSync(join(output, 'index.json'), readFileSync(index));
console.log('Verified ' + releases.length + ' plugin releases');
