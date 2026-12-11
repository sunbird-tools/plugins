import assert from 'node:assert/strict';
import { generateKeyPairSync } from 'node:crypto';
import { mkdtempSync, mkdirSync, rmSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { compare, publish, readIndex, readSnapshot, syncMinimum } from './publish.mjs';

test('publish only monotonically increasing versions and reject tampering', t => {
  const root = mkdtempSync(join(tmpdir(), 'registry-'));
  t.after(() => rmSync(root, {recursive:true,force:true}));
  const out=join(root,'site'), input=join(root,'dist'), file=join(out,'index.json');
  mkdirSync(input);
  const {publicKey,privateKey}=generateKeyPairSync('ed25519');
  const wasm = version => {
    const meta = JSON.stringify({description:'test',author:'test',version});
    const section = Buffer.from('\x10sunbird:manifest'+meta);
    writeFileSync(join(input,'test.wasm'),Buffer.concat([
      Buffer.from([0,97,115,109,1,0,0,0,0,section.length]), section]));
  };
  wasm('1.9.0');
  publish(input,out,privateKey,true);
  assert.throws(()=>publish(input,out,privateKey),/newer/);
  wasm('1.8.0');
  assert.throws(()=>publish(input,out,privateKey),/newer/);
  const sdk = {sha: 'a'.repeat(40), commit:{committer:{date:'2026-12-06T22:39:40Z'}}};
  const original = readIndex(file,publicKey);
  syncMinimum(file,privateKey,sdk);
  assert.deepEqual(readIndex(file,publicKey),original);
  assert.equal(readSnapshot(file,publicKey)['min-sunbird'],'2026.12.06.2239');
  wasm('1.10.0');
  publish(input,out,privateKey);
  assert.deepEqual(readIndex(file,publicKey).map(p=>p.version),['1.10.0','1.9.0']);
  assert.equal(readSnapshot(file,publicKey).sdk,sdk.sha);
  assert.equal(readSnapshot(file,publicKey)['min-sunbird'],'2026.12.06.2239');
  writeFileSync(file,readFileSync(file,'utf8').replace('2239','2238'));
  assert.throws(()=>readIndex(file,publicKey),/signature/);
  assert.throws(()=>compare('../','1.0.0'));
});
