// Writes the file installed copies read to find out about a release.
//   node scripts/stable-json.mjs <version> <folder with the update files> <address they will have> [public key]
// Every update file is checked against the public key first: a release signed with another key
// would be offered to every copy and refused by all of them.
import { createHash, createPublicKey, verify } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const [version, dir, base, pubkey = JSON.parse(readFileSync(new URL('../apps/desktop/src-tauri/tauri.conf.json', import.meta.url))).plugins.updater.pubkey] = process.argv.slice(2);
if (!base) throw new Error('usage: stable-json.mjs <version> <folder> <address> [public key]');

// Both are a minisign file inside base64. Its second line is 2 bytes for the kind, 8 for the key's id, then the key or signature.
const minisign = (text) => Buffer.from(Buffer.from(text, 'base64').toString().split('\n')[1], 'base64');
const key = minisign(pubkey);
const publicKey = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), key.subarray(10)]), format: 'der', type: 'spki' });

const platforms = {};
for (const [platform, file] of [['windows-x86_64', `TimeBox_${version}_x64-setup.exe`], ['darwin-aarch64', 'TimeBox.app.tar.gz']]) {
  const path = join(dir, file);
  if (!existsSync(path)) continue;
  const signature = readFileSync(`${path}.sig`, 'utf8').trim();
  const sig = minisign(signature);
  const signed = createHash('blake2b512').update(readFileSync(path)).digest();
  if (!sig.subarray(2, 10).equals(key.subarray(2, 10)) || !verify(null, signed, publicKey, sig.subarray(10)))
    throw new Error(`${file} was not signed with the key that installed copies trust`);
  platforms[platform] = { url: `${base}/${file}`, signature };
}
if (!Object.keys(platforms).length) throw new Error(`no update files for ${version} in ${dir}`);
console.log(JSON.stringify({ version, pub_date: new Date().toISOString(), platforms }, null, 2));
