#!/usr/bin/env node
// The browser of a computer under test: presses the only button on the stand-in's page.
const page = await (await fetch(process.argv[2])).text();
const all = (what) => [...page.matchAll(what)];
const body = new URLSearchParams(all(/name="(\w+)" value="([^"]*)"/g).map((m) => [m[1], m[2]]));
const end = await fetch(all(/action="([^"]*)"/g)[0][1], { method: 'POST', body });
if (!(await end.text()).includes('You are signed in')) process.exit(1);
