import { appendFileSync, readFileSync } from 'node:fs';
import { createPublicKey } from 'node:crypto';
import { compare, readIndex } from './publish.mjs';

const name = process.env.PLUGIN;
const pub = readFileSync('registry/public-key.hex','utf8').trim();
const key = createPublicKey({key:Buffer.from('302a300506032b6570032100'+pub,'hex'),type:'spki',format:'der'});
const old = readIndex('published/index.json',key).find(p => p.name === name);
const version = readFileSync(name+'/src/lib.rs','utf8').match(/^\s*version:\s*"([^"]+)"/m)?.[1];
const delta = compare(version, old?.version ?? '0.0.0');
if (delta < 0 || (delta === 0 && process.env.OWN === 'true'))
  throw Error(name+' needs a version newer than '+old?.version);
appendFileSync(process.env.GITHUB_OUTPUT,'version='+version+'\nnewer='+(delta>0)+'\n');
