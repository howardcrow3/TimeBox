# Sync service plan

**Goal:** the same tasks on every device, and Claude on the web, phone and cloud projects able to add tasks and read replies.

**Spec:** https://claude.ai/artifact/Nc5ouTcHfsXNLC1tdhScsE (approved Dec 28, 2026). Exact messages: `docs/SYNC.md`.

**Architecture:** `crates/timebox-sync` holds keys, locking and the client. It moves bytes and knows nothing about tasks. `service/` answers devices and Claude (axum, on Lambda or on localhost). Merging lives in `timebox-core`, so the apps and the service share it.

## Rules

- The service never gets a key for private tasks, and never stores or logs the key for shared ones in the open.
- Nothing from Gmail is sent, locked or not.
- Request bodies, codes and tokens are never logged.
- AWS: us-east-2, pay-per-use only, table and bucket kept if the stack is deleted, spending alert at $25 a month.

## Tasks

- [ ] 1. `timebox-sync`: keys, locking, device identity, linking code, recovery code. Tests: a changed byte, stream, number or key fails to open; a linking code made for other keys is refused.
- [ ] 2. `service/` devices: create, append, read, full copies, link, recover, remove, delete everything. Tests with the real client over HTTP against the in-memory store.
- [ ] 3. DynamoDB and S3 behind the same trait. The same tests run against moto.
- [ ] 4. Claude sign-in: discovery, registration, approval page, tokens. Then `/mcp` on top of `timebox-mcp`.
- [ ] 5. `service/template.yaml` and the deploy workflow, then a live check that makes a throwaway space and deletes it.

Later, with the app: turning sync on, linking and approving Claude in Connections. With the iPhone app: Apple notifications.

## Cases to pin with a test

1. Two devices append at once: one is told to catch up, nothing is lost.
2. A device that was off for months, after older changes were cleared: it gets the full copy.
3. A removed device: refused at once, and later changes use a new key it never had.
4. A Claude refresh sent twice because the answer got lost: both work for a short time.
5. An approval code typed wrong, late or twice: refused, with a clear message.
