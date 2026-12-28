# TimeBox sync service

What it promises and how it talks is in [docs/SYNC.md](../docs/SYNC.md).

- On this computer: `cargo run -p timebox-service` keeps everything in memory at http://localhost:8787.
- Tests: `cargo test -p timebox-service`. With `SYNC_SITE=https://sync.turtlebox.studio` the tests in `tests/sync.rs` check the live one, and delete what they made.
- On AWS: `cert.yaml` (us-east-1) and `template.yaml` (us-east-2). The "TimeBox sync deploy" workflow in the highturtle repository sets them up from the commit it names. To put a new version live, change that commit there.
- To turn sync off: in the AWS console, set the reserved concurrency of the function `timebox-sync` to 0. The apps keep working and catch up later. A deploy turns it on again.
