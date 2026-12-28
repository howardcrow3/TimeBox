// Draws every TimeBox logo and icon file from the shapes below. Needs Playwright.
// node brand/make.mjs uses the chosen design; node brand/make.mjs clock puts an alternate in the app instead.
// Same rules as the Golden and CeeVee icons: a 1024 grid, 64px round strokes, one dot, three flat colours.
import fs from 'fs'; import { createRequire } from 'module';
const { chromium } = createRequire(import.meta.url)('playwright');
const CHOSEN = 'hourglass';
const INK = '#1C1C1C', IVORY = '#F0E8D8', GOLD = '#D4A853', WHITE = '#FFFFFF';
const line = (d, c, w) => `<path d="${d}" fill="none" stroke="${c}" stroke-width="${w}" stroke-linecap="round" stroke-linejoin="round"/>`;
const dot = (x, y, r, c) => `<circle cx="${x}" cy="${y}" r="${r}" fill="${c}"/>`;
const fill = (d, c) => `<path d="${d}" fill="${c}"/>`;

// Each design has a full drawing, two simpler ones for small sizes, where thin gaps and lines would blur, and its edges: x, y, width, height.
// "tiny" is drawn in whole pixels at 16.
const BOX = 'M384 264H640A120 120 0 0 1 760 384V640A120 120 0 0 1 640 760H384A120 120 0 0 1 264 640V384A120 120 0 0 1 384 264Z';
const DESIGNS = {
  hourglass: {
    edges: [280, 240, 464, 544],
    full: (c, d) => line('M312 272H712M312 752H712M362 372A150 140 0 0 0 662 372M362 652A150 140 0 0 1 662 652', c, 64) + dot(512, 382, 46, d),
    small: (c, d) => line('M288 256H736M288 768H736M352 288V336C352 440 440 512 512 512C584 512 672 440 672 336V288M352 736V688C352 584 440 512 512 512C584 512 672 584 672 688V736', c, 76) + dot(512, 378, 66, d),
    tiny: (c, d) => fill('M256 256H768V320H256ZM256 704H768V768H256ZM320 320H384V448H320ZM640 320H704V448H640ZM384 448H640V576H384ZM320 576H384V704H320ZM640 576H704V704H640Z', c) + fill('M448 320H576V448H448Z', d),
  },
  // A clock in a box, its hands at 90 degrees.
  clock: {
    edges: [232, 232, 560, 560],
    full: (c, d) => line(BOX + 'M424 424L512 512L644 380', c, 64) + dot(512, 512, 46, d),
    small: (c, d) => line(BOX + 'M420 420L512 512L646 378', c, 76) + dot(512, 512, 66, d),
    tiny: (c, d) => fill('M256 192H768V256H256ZM256 768H768V832H256ZM192 256H256V768H192ZM768 256H832V768H768ZM384 384H448V448H384ZM576 384H640V448H576ZM640 320H704V384H640Z', c) + fill('M448 448H576V576H448Z', d),
  },
  'round-the-box': {
    edges: [260, 260, 504, 504],
    full: (c, d) => line('M524 292H620A112 112 0 0 1 732 404V620A112 112 0 0 1 620 732H404A112 112 0 0 1 292 620V500', c, 64) + dot(344, 344, 60, d),
    small: (c, d) => line('M536 288H624A112 112 0 0 1 736 400V624A112 112 0 0 1 624 736H400A112 112 0 0 1 288 624V536', c, 80) + dot(344, 344, 84, d),
    tiny: (c, d) => fill('M512 256H704V320H512ZM704 320H768V704H704ZM320 704H704V768H320ZM256 512H320V704H256Z', c) + fill('M256 256H384V384H256Z', d),
  },
};
const use = process.argv[2] ?? CHOSEN, { small, tiny, full } = DESIGNS[use];
const WORD = 'M691 165.4H785.4V424.8H840.1V165.4H934.2V119.2H691ZM967 424.8H1020.3V195.5H967ZM993.6 163.1C1010.6 163.1 1024.8 150 1024.8 133.8C1024.8 117.6 1010.6 104.7 993.6 104.7C976.6 104.7 962.7 117.6 962.7 133.8C962.7 150 976.6 163.1 993.6 163.1ZM1064.3 424.8H1117.6V284.3C1117.6 253.7 1136.9 237.3 1160.3 237.3C1182.8 237.3 1199 252.5 1199 275.9V424.8H1251.1V280.8C1251.1 255.2 1266.9 237.3 1292.7 237.3C1314.7 237.3 1332.3 250.1 1332.3 278.4V424.8H1385.9V270.2C1385.9 219.3 1354.3 191.8 1313 191.8C1280.9 191.8 1252.1 208.6 1239.8 241.6C1230 209 1210.5 191.8 1181 191.8C1153.7 191.8 1127.9 206.6 1116 239.2L1114.3 195.5H1064.3ZM1531.2 429.5C1582.2 429.5 1617.9 405.1 1629 368L1580 357.9C1572.8 377.4 1555.2 387.7 1531.8 387.7C1497.5 387.7 1474.4 365.9 1472.9 325.1H1632.5V308.3C1632.5 227.9 1583.7 192.6 1527.7 192.6C1462 192.6 1419.8 241 1419.8 311.6C1419.8 383.4 1462 429.5 1531.2 429.5ZM1473.1 288.8C1475.6 258.3 1495.3 234.5 1527.9 234.5C1559.7 234.5 1577.5 256 1580.6 288.8ZM1668.1 424.8H1791.3C1861.2 424.8 1895.5 389.1 1895.5 341.5C1895.5 295.4 1862.7 268.3 1830.3 266.7V263.6C1860 256.6 1883.6 235.7 1883.6 198.6C1883.6 153.3 1851 119.2 1785 119.2H1668.1ZM1722.8 379.1V289H1784.5C1818.6 289 1839.9 310.1 1839.9 337.4C1839.9 361.6 1823.1 379.1 1782.7 379.1ZM1722.8 249.4V164.7H1779.2C1812 164.7 1828.8 182 1828.8 205.6C1828.8 232.6 1806.9 249.4 1778 249.4ZM2029.3 429.5C2096.2 429.5 2139 381.9 2139 311.4C2139 240 2096.2 192.6 2029.3 192.6C1962.5 192.6 1919.8 240 1919.8 311.4C1919.8 381.9 1962.5 429.5 2029.3 429.5ZM2029.3 386.2C1992.2 386.2 1974.2 353 1974.2 311.2C1974.2 268.9 1992.2 235.9 2029.3 235.9C2066.6 235.9 2084.9 268.9 2084.9 311.2C2084.9 353 2066.6 386.2 2029.3 386.2ZM2154.9 424.8H2212.6L2240.9 378.8C2249.9 363.7 2256.7 349.1 2263.4 335.2C2270.6 349.1 2277.8 363.7 2286.8 378.8L2315.1 424.8H2373.4L2297.3 308.3L2369.9 195.5H2312.4L2288.2 234.5C2279 249.9 2271.8 265 2264.9 279.2C2257.7 265 2250.5 250.1 2241.5 234.5L2218.1 195.5H2159.5L2230.8 307.1Z';

const svg = (box, body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${box}">${body}</svg>\n`;
const tile = (mark, edge = 103, r = 182) => svg('0 0 1024 1024', `<rect x="${edge}" y="${edge}" width="${1024 - 2 * edge}" height="${1024 - 2 * edge}" rx="${r}" fill="${IVORY}"/>` + mark(INK, GOLD));
const phoneTile = mark => svg('103 103 818 818', `<rect x="103" y="103" width="818" height="818" fill="${IVORY}"/>` + mark(INK, GOLD));
const icon = px => px <= 16 ? tile(tiny, 64, 192) : px <= 32 ? tile(small) : tile(full);
const phone = px => phoneTile(px <= 40 ? small : full);
const logo = ({ full, edges: [x, y, w, h] }, c, d) => svg(`0 0 ${w + 1843} ${h}`, `<g transform="translate(${-x} ${-y})">${full(c, d)}</g><path transform="translate(${w - 531} ${h / 2 - 272})" d="${WORD}" fill="${c}"/>`);
const mark = ({ full, edges: [x, y, w, h] }, c, d) => svg(`${x - (Math.max(w, h) - w) / 2} ${y - (Math.max(w, h) - h) / 2} ${Math.max(w, h)} ${Math.max(w, h)}`, full(c, d));

const here = new URL('.', import.meta.url).pathname, out = here + '../apps/desktop/src-tauri/icons/';
const files = {};
for (const [name, x] of Object.entries(DESIGNS)) {
  const dir = name === CHOSEN ? '' : `alternates/${name}/`;
  if (dir) fs.mkdirSync(here + dir, { recursive: true });
  Object.assign(files, { [dir + 'timebox-icon']: tile(x.full), [dir + 'timebox-icon-small']: tile(x.small), [dir + 'timebox-icon-iphone']: phoneTile(x.full) });
  for (const [k, c, d] of [['light', INK, GOLD], ['dark', IVORY, GOLD], ['black', INK, INK], ['white', WHITE, WHITE]]) Object.assign(files, { [`${dir}timebox-logo-${k}`]: logo(x, c, d), [`${dir}timebox-mark-${k}`]: mark(x, c, d) });
}
for (const [n, s] of Object.entries(files)) fs.writeFileSync(here + n + '.svg', s);

// The sidebar mark in the desktop app and the web version.
const inner = tile(small).match(/<svg[^>]*>(.*)<\/svg>/)[1];
for (const f of ['../apps/desktop/src/lib/Mark.svelte', '../app/app.js']) {
  const text = fs.readFileSync(here + f, 'utf8');
  fs.writeFileSync(here + f, text.replace(/(<svg class="mark"[^>]*>).*?<\/svg>/s, (_, open) => open + (f.endsWith('.js') ? inner : inner.replaceAll('/>', ' />')) + '</svg>'));
}

const browser = await chromium.launch(), page = await browser.newPage();
const draw = async (s, w, h = w, clear = true) => {
  await page.setViewportSize({ width: w, height: h });
  await page.setContent(`<body style="margin:0"><img style="display:block" width="${w}" height="${h}" src="data:image/svg+xml;base64,${Buffer.from(s).toString('base64')}">`);
  await page.locator('img').evaluate(i => i.decode());
  return page.screenshot({ omitBackground: clear });
};
const pixels = async px => Buffer.from(await page.evaluate(async ([src, n]) => {
  const i = new Image(); i.src = src; await i.decode();
  const c = new OffscreenCanvas(n, n).getContext('2d'); c.drawImage(i, 0, 0); return [...c.getImageData(0, 0, n, n).data];
}, ['data:image/png;base64,' + (await draw(icon(px), px)).toString('base64'), px]));

for (const n of Object.keys(files)) { const [, , w, h] = files[n].match(/viewBox="([^"]+)"/)[1].split(' ').map(Number); fs.writeFileSync(here + n + '.png', await draw(files[n], Math.round(1024 * w / h), 1024, !n.endsWith('iphone'))); }

for (const f of fs.readdirSync(out).filter(f => f.endsWith('.png'))) {
  const px = { '128x128@2x.png': 256, 'icon.png': 512, 'StoreLogo.png': 50 }[f] ?? +f.match(/(\d+)x/)[1];
  fs.writeFileSync(out + f, await draw(icon(px), px));
}
for (const f of fs.readdirSync(out + 'ios')) {
  const [, pt, k] = f.match(/AppIcon-([\d.]+)(?:x[\d.]+)?@(\d)x/), px = pt * k;
  fs.writeFileSync(out + 'ios/' + f, await draw(phone(px), px, px, false));
}

// Windows: every size in one file, 32 first because Tauri shows the first one in development.
const sizes = [32, 16, 24, 48, 64, 256], pngs = [];
for (const px of sizes) pngs.push(await draw(icon(px), px));
const head = Buffer.alloc(6 + 16 * sizes.length); head.writeUInt16LE(1, 2); head.writeUInt16LE(sizes.length, 4);
let at = head.length;
sizes.forEach((px, i) => { const o = 6 + 16 * i; head[o] = head[o + 1] = px % 256; head.writeUInt16LE(1, o + 4); head.writeUInt16LE(32, o + 6); head.writeUInt32LE(pngs[i].length, o + 8); head.writeUInt32LE(at, o + 12); at += pngs[i].length; });
fs.writeFileSync(out + 'icon.ico', Buffer.concat([head, ...pngs]));

// Mac: 16 and 32 as packed colour plus a mask, the rest as PNG.
const chunk = (type, data) => { const h = Buffer.alloc(8); h.write(type); h.writeUInt32BE(data.length + 8, 4); return Buffer.concat([h, data]); };
const pack = b => Buffer.concat(Array.from({ length: Math.ceil(b.length / 128) }, (_, i) => { const p = b.subarray(i * 128, i * 128 + 128); return Buffer.concat([Buffer.from([p.length - 1]), p]); }));
const parts = [];
for (const [px, rgb, mask] of [[16, 'is32', 's8mk'], [32, 'il32', 'l8mk']]) {
  const d = await pixels(px), one = k => Buffer.from(Array.from({ length: px * px }, (_, i) => d[i * 4 + k]));
  parts.push(chunk(rgb, Buffer.concat([0, 1, 2].map(k => pack(one(k))))), chunk(mask, one(3)));
}
for (const [type, px] of [['ic11', 32], ['ic12', 64], ['ic07', 128], ['ic13', 256], ['ic08', 256], ['ic14', 512], ['ic09', 512], ['ic10', 1024]]) parts.push(chunk(type, await draw(icon(px), px)));
fs.writeFileSync(out + 'icon.icns', chunk('icns', Buffer.concat(parts)));
await browser.close();
