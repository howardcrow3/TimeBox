# How sync works

Devices pass locked changes to each other through a small service. This page is the contract between `crates/timebox-sync` (used by the apps) and `service/`.

## Keys

| What | Made by | Kept in |
|---|---|---|
| Device: an Ed25519 key that signs requests and an X25519 key that things can be locked to | each device | its keychain |
| Keyring: for each stream, a list of 32-byte keys. The newest locks, all of them open | the first device | every device's keychain |
| Recovery code: 16 random bytes as text. A device identity is derived from it and gets the keyring like any device | the first device | the person |

There are two streams. `private` is only for devices. `shared` holds tasks shared with an AI, and the service can open it only during a request that brings a valid token (see Claude).

Locking is XChaCha20-Poly1305 with a random nonce. The stream name, and for a full copy the number it goes up to, are part of what is checked. Locking to a device is X25519 with a fresh key, HKDF-SHA256, then the same cipher.

The service sees when a device connects and from where, how many devices there are, the time zone, and sizes. It keeps an internet address only as a hash that changes daily, to limit tries.

## Requests from devices

Signed with the device key over `method \n path?query \n time \n sha256(body)`, in the headers `x-tb-device`, `x-tb-time` (seconds, at most 5 minutes off) and `x-tb-sign`. The device decides whose data it is, so no request names a space. Bodies are JSON and bytes are base64url.

| Request | What it does |
|---|---|
| `POST /v1/space` | Starts sync. Gives the recovery identity and the locked keyrings of both |
| `DELETE /v1/space` | Deletes everything, for every device |
| `GET /v1/changes?stream&after` | Changes numbered after `after`. `copy: true` when those are gone and the full copy is needed first |
| `POST /v1/changes` `{stream, after, data}` | Adds number `after + 1`. 409 with `last` when others came first |
| `PUT /v1/copy/{stream}/{upto}/{part}` | One part of a full copy, at most 3 MB |
| `POST /v1/copy` `{stream, upto, parts}` | Makes that the full copy. Changes up to `upto` are cleared |
| `GET /v1/copy/{stream}`, `/v1/copy/{stream}/{upto}/{part}` | Reads it |
| `GET /v1/keyring`, `/v1/members` | This device's locked keyring, and everyone who is in |
| `PUT /v1/zone` | The person's time zone, so an AI's "Friday at three" is theirs |
| `POST /v1/devices/remove` `{device, keyrings}` | Removes a device and stores the new keyring for everyone left, AI connections too |

## Signing in with Apple or Google

An account only says which devices belong together. It opens nothing: a device that signs in still has to be let in by one that is in, because only those have the keys.

1. The app opens `/signin/{google|apple}?back&challenge&state` in the browser. `back` may only be a port on this computer, or the app's own scheme on a phone. The service sends the person on to Google or Apple, which post a signed token back to `/signin/{way}/back`. The service checks its signature, issuer, audience, time and nonce, and sends the browser to `back` with a code. No secret of ours is involved, and nothing of Google's or Apple's is kept.
2. The app posts the code and what `challenge` was made from to `/v1/signin`. A code that leaks is of no use without that. The answer is `new` (nothing syncs under the account), `syncing` (ask to be let in) or `here` (this device was in already, and the account now leads to it).
3. `new`: `POST /v1/space` as always, and the account leads there from then on. With `over: true` also when it led to other devices, which go on without it.
4. `syncing`: the device asks, as below.

| Request | What it does |
|---|---|
| `GET /signin` | Which accounts work here |
| `POST /v1/signin` `{code, verifier}` | Ends a sign-in |
| `POST /v1/ask` `{device, promise}`, `GET /v1/ask` | Asks the account's devices, and sees their answer. Works for 10 minutes |
| `POST /v1/ask/told` `{nonce, name}` | The last thing the asking device says |
| `GET /v1/asks` | For devices that are in: who asks, and which kinds of account lead here |
| `POST /v1/asks/{device}/answer`, `POST /v1/asks/{device}`, `DELETE /v1/asks/{device}` | Answers, lets in, refuses |

The service could try to pass off a device of its own as the new one, or keys of its own as the person's. The number that both devices show is what stops it:

- The new device first sends only a promise: a hash of a random nonce and its keys.
- A device that is in answers with a public key and a nonce, both made from the keyring. So every device of the person gives the same answer.
- Only then does the new device tell its nonce, and its name locked to the answer. The other side checks the promise.
- Both show six digits made from both sides' keys and nonces. By the time anyone could work out the number, all of it is fixed. The person says on both devices that the number is the same.
- The keyring then goes to the new device with a proof made from a secret that only the owners of the two compared keys can work out.

Someone in between has one chance in a million for each try. A device gives at most 20 answers a day, so that the service can't collect many and pick one.

The service keeps, for each account, a hash of Google's or Apple's number for the person and the space it leads to. The email address goes to the app, to show it, and until the app has fetched it, it is locked with the code, which the service does not keep. Ending sync everywhere deletes the account too.

## Linking a device with a code

The code that the new device shows is 80 random bits, and the service never gets it. The device posts to `/v1/links` its public keys, a name for the code (a hash of it) and a seal over the keys made with the code. The approving device gets the code from the person, finds the request by its name and checks the seal, so the service can't swap in a device of its own. It then posts the keyring locked to the new device, with a proof made from the code and the first two keys. The new device checks that proof, so the service can't pass off a keyring of its own either. A code lasts 10 minutes and works once.

The recovery code comes with the same kind of proof, made when sync is turned on. The first keys never change, so both proofs stay good after a device is removed. A device that is already in checks that a renewed keyring still has all the keys it knows.

What this does not stop: someone who runs the service together with a device that was removed, because that device still knows the older keys.

## What a change is

A batch is the JSON of `Vec<timebox_core::Change>` from `Store::outgoing`, and a full copy is the JSON of `Store::everything`. `timebox-core/src/sync.rs` has the merge rules. Nothing that came from an email is in either. A kind of its own, `member`, holds who is in: every device keeps that list itself and uses it, not the service's, to lock a new keyring when one is removed.

## Claude

`/mcp` is a remote MCP server with OAuth (registration, PKCE, one-hour tokens, refresh for 90 days). The approval page shows an 8-character code. The person types it in TimeBox and approves, which locks the `shared` keyring to a key made for that connection. The private half of that key is stored only locked with the tokens Claude holds, and the service stores only hashes of the tokens. So without a token from Claude, the service can't open anything.
