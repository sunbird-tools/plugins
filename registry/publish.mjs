import { createHash, createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { crc32 } from 'node:zlib';

const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const version = /^(0|[1-9]\d{0,8})\.(0|[1-9]\d{0,8})\.(0|[1-9]\d{0,8})$/;
export function compare(a, b) {
  if (!version.test(a) || !version.test(b)) throw Error('Expected a numeric x.y.z version');
  const left = a.split('.').map(Number), right = b.split('.').map(Number);
  return left[0] - right[0] || left[1] - right[1] || left[2] - right[2];
}

// Read the actual component, including fields omitted by older plugin-pack output.
export function manifest(bytes, depth = 0) {
  if (depth > 16 || bytes.readUInt32LE(0) !== 0x6d736100) throw Error('Invalid Wasm');
  let at = 8;
  function leb() {
    let n = 0;
    for (let shift = 0; shift <= 28; shift += 7) {
      const byte = bytes.readUInt8(at++);
      n += (byte & 127) * 2 ** shift;
      if (byte < 128) return n;
    }
    throw Error('Invalid section length');
  }
  while (at < bytes.length) {
    const id = bytes[at++];
    const size = leb(), end = at + size;
    if (end > bytes.length) throw Error('Truncated section');
    if (id === 0) {
      const len = leb();
      if (at + len > end) throw Error('Invalid custom section');
      if (bytes.toString('utf8', at, at + len) === 'sunbird:manifest')
        return JSON.parse(bytes.toString('utf8', at + len, end));
    } else if (bytes.readUInt16LE(6) === 1 && (id === 1 || id === 4)) {
      const nested = manifest(bytes.subarray(at, end), depth + 1);
      if (nested) return nested;
    }
    at = end;
  }
}

export function readSnapshot(file, publicKey) {
  const { payload, signature } = JSON.parse(readFileSync(file, 'utf8'));
  if (!verify(null, Buffer.from(payload), publicKey, Buffer.from(signature, 'hex')))
    throw Error('Invalid registry signature');
  const data = JSON.parse(payload);
  if (data.schema !== 1 || !Array.isArray(data.plugins)) throw Error('Unsupported registry');
  return data;
}

export function readIndex(file, publicKey) {
  return readSnapshot(file, publicKey).plugins;
}

function writeIndex(file, snapshot, key) {
  const payload = JSON.stringify(snapshot);
  const signature = sign(null, Buffer.from(payload), key).toString('hex');
  const body = JSON.stringify({payload, signature}) + '\n';
  if (Buffer.byteLength(body) > 1024 * 1024) throw Error('Registry exceeds client limit');
  writeFileSync(file, body);
}

export function syncMinimum(index, key, sdk) {
  const data = readSnapshot(index, createPublicKey(key));
  const stamp = sdk.commit.committer.date;
  if (!/^[a-f0-9]{40}$/.test(sdk.sha) || !/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/.test(stamp))
    throw Error('Invalid SDK commit');
  // Match the UTC minute used by Sunbird build.rs, without the git suffix.
  const minimum = stamp.slice(0, 16).replaceAll('-', '.').replace('T', '.').replace(':', '');
  if (data['min-sunbird'] === minimum && data.sdk === sdk.sha) return;
  writeIndex(index, { ...data, 'min-sunbird': minimum, sdk: sdk.sha }, key);
}

export function publish(input, output, key, bootstrap = false) {
  const index = join(output, 'index.json');
  const snapshot = bootstrap && !existsSync(index)
    ? {schema: 1, plugins: []} : readSnapshot(index, createPublicKey(key));
  const { plugins } = snapshot;
  const files = readdirSync(input);
  const components = files.filter(f => f.endsWith('.wasm'));
  if (!components.length || (!bootstrap && components.length !== 1)) throw Error('Expected one plugin');
  for (const file of components) {
    const name = file.slice(0, -5);
    if (!/^[a-z][a-z0-9-]{0,63}$/.test(name)) throw Error('Invalid plugin id');
    const bytes = readFileSync(join(input, file));
    const meta = manifest(bytes);
    if (!meta?.description || !meta.author || !version.test(meta.version) || meta.unlisted)
      throw Error('Invalid public manifest for ' + name);
    const old = plugins.find(p => p.name === name);
    if (old && compare(meta.version, old.version) <= 0)
      throw Error(name + ' must be newer than ' + old.version);
    const dir = join(output, name, meta.version);
    if (existsSync(dir)) throw Error('Already published ' + dir);
    mkdirSync(dir, { recursive: true });
    const entry = { ...meta, name, format: 'wasm', sha256: hash(bytes), crc32: crc32(bytes) };
    writeFileSync(join(dir, 'plugin.wasm'), bytes);
    for (const asset of files.filter(f => f.startsWith(name + '-') && /\.(dll|so|dylib)$/.test(f))) {
      if (!/^[a-z0-9_-]+\.(dll|so|dylib)$/.test(asset)) throw Error('Invalid native file');
      const lib = readFileSync(join(input, asset));
      if (!bytes.includes(hash(lib))) throw Error('Unpinned native library ' + asset);
      (entry.native ??= {})[asset] = hash(lib);
      writeFileSync(join(dir, asset), lib);
    }
    writeFileSync(join(dir, 'manifest.json'), JSON.stringify(entry, null, 2) + '\n');
    plugins.unshift(entry);
  }
  plugins.sort((a,b) => a.name.localeCompare(b.name) || compare(b.version, a.version));
  writeIndex(index, snapshot, key);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const key = createPrivateKey({key: Buffer.from(process.env.REGISTRY_SIGNING_KEY, 'base64'),
    type: 'pkcs8', format: 'der'});
  if (process.argv[2] === '--minimum') {
    const sdk = JSON.parse(readFileSync(process.argv[4], 'utf8'));
    const pin = readFileSync('Cargo.toml', 'utf8').match(/^sunbird-sdk\s*=.*rev = "([a-f0-9]{40})"/m)?.[1];
    if (!pin || pin !== sdk.sha) throw Error('SDK revision mismatch');
    syncMinimum(process.argv[3], key, sdk);
  } else {
    publish(process.argv[2], process.argv[3], key);
  }
}
