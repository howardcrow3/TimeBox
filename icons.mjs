// Copies the icons the page uses from a turtlebox-ui checkout (Phosphor Icons, MIT) into app/icons.json.
// Run: node icons.mjs ../turtlebox-ui
import fs from 'fs'; import path from 'path'; import { pathToFileURL } from 'url';
const { ICONS } = await import(pathToFileURL(path.resolve(process.argv[2], 'js/tb-icons.js')));
const src = fs.readFileSync('app/app.js', 'utf8') + fs.readFileSync('app/connectors.js', 'utf8');
const names = new Set([...Object.keys(JSON.parse(fs.readFileSync('app/hues.json'))), ...[...src.matchAll(/'([a-z-]+)'/g)].map(m => m[1]).filter(n => ICONS[n])]);
fs.writeFileSync('app/icons.json', JSON.stringify(Object.fromEntries([...names].sort().map(n => [n, ICONS[n]]))));
console.log(names.size, 'icons');
