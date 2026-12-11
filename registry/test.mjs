import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, rmSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { compare, publish, readSnapshot, syncMinimum } from './publish.mjs';

test('publish increasing versions as plain JSON and retain the SDK minimum', t => {
  const root = mkdtempSync(join(tmpdir(), 'registry-'));
  t.after(() => rmSync(root, {recursive:true,force:true}));
  const out=join(root,'site'), input=join(root,'dist'), file=join(out,'index.json');
  mkdirSync(input);
  const wasm = version => {
    const meta = JSON.stringify({description:'test',author:'test',version});
    const section = Buffer.from('\x10sunbird:manifest'+meta);
    writeFileSync(join(input,'test.wasm'),Buffer.concat([
      Buffer.from([0,97,115,109,1,0,0,0,0,section.length]), section]));
  };
  wasm('1.9.0');
  publish(input,out,true);
  assert.throws(()=>publish(input,out),/newer/);
  wasm('1.8.0');
  assert.throws(()=>publish(input,out),/newer/);
  const sdk = {sha: 'a'.repeat(40), commit:{committer:{date:'2026-12-06T22:39:40Z'}}};
  const original = readSnapshot(file).plugins;
  syncMinimum(file,sdk);
  assert.deepEqual(readSnapshot(file).plugins,original);
  assert.equal(readSnapshot(file)['min-sunbird'],'2026.12.06.2239');
  wasm('1.10.0');
  publish(input,out);
  assert.deepEqual(readSnapshot(file).plugins.map(p=>p.version),['1.10.0','1.9.0']);
  assert.equal(readSnapshot(file).sdk,sdk.sha);
  assert.equal(readSnapshot(file)['min-sunbird'],'2026.12.06.2239');
  const plain = JSON.parse(readFileSync(file,'utf8'));
  assert.deepEqual(Object.keys(plain).sort(),['min-sunbird','plugins','schema','sdk']);
  assert.equal(plain.plugins[0].version,'1.10.0');
  writeFileSync(file,JSON.stringify({schema: 1, plugins: '[]'}));
  assert.throws(()=>readSnapshot(file),/Unsupported registry/);
  assert.throws(()=>compare('../','1.0.0'));
});
