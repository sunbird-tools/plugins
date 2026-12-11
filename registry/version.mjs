import { appendFileSync, readFileSync } from 'node:fs';
import { compare, readSnapshot } from './publish.mjs';

const name = process.env.PLUGIN;
const old = readSnapshot('published/index.json').plugins.find(p => p.name === name);
const version = readFileSync(name+'/src/lib.rs','utf8').match(/^\s*version:\s*"([^"]+)"/m)?.[1];
const delta = compare(version, old?.version ?? '0.0.0');
if (delta < 0 || (delta === 0 && process.env.OWN === 'true'))
  throw Error(name+' needs a version newer than '+old?.version);
appendFileSync(process.env.GITHUB_OUTPUT,'version='+version+'\nnewer='+(delta>0)+'\n');
