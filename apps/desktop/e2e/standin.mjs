// Stands in for Google and Apple: signs in whoever comes as the same person, with real signatures.
import { createSign, generateKeyPairSync } from 'node:crypto';
import http from 'node:http';

export const CLIENT = 'timebox-web';

export async function standIn(port, email = 'ann@example.com') {
  const site = `http://127.0.0.1:${port}`;
  const { publicKey, privateKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
  const { n, e } = publicKey.export({ format: 'jwk' });
  const part = (v) => Buffer.from(JSON.stringify(v)).toString('base64url');
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, site);
    if (url.pathname.endsWith('/keys')) return res.setHeader('content-type', 'application/json').end(JSON.stringify({ keys: [{ kid: 'one', kty: 'RSA', n, e }] }));
    const get = (name) => url.searchParams.get(name);
    if (!url.pathname.endsWith('/page') || get('response_mode') !== 'form_post') return res.writeHead(404).end();
    const now = Math.floor(Date.now() / 1000);
    const who = part({ alg: 'RS256', kid: 'one' }) + '.' + part({ iss: site, aud: get('client_id'), sub: 'person-1', email, iat: now, exp: now + 600, nonce: get('nonce') });
    const token = `${who}.${createSign('RSA-SHA256').update(who).sign(privateKey, 'base64url')}`;
    res.setHeader('content-type', 'text/html').end(`<!doctype html><meta name="viewport" content="width=device-width"><title>Stand-in</title><h1>Stand-in for ${url.pathname.split('/')[1]}</h1>
      <form method="post" action="${get('redirect_uri')}"><input type="hidden" name="state" value="${get('state')}"><input type="hidden" name="id_token" value="${token}"><button>Continue as Ann</button></form>`);
  });
  await new Promise((r) => server.listen(port, '127.0.0.1', r));
  return { site, end: () => server.close() };
}
