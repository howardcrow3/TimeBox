# TimeBox

A to-do app for everything that needs its owner. It works on its own with tasks added by hand, and mail and AI services can be connected to it. There are two versions in this repository:

- **The app** for Windows, Mac and iPhone (`crates/`, `apps/desktop/`), being built now.
- **The web version** (`app/`, `agent/`), a claude.ai artifact, in use until the app replaces it.

## The app

Tauri 2, a Rust core and Svelte 5, like the other Turtlebox apps.

- `crates/timebox-core`: tasks, history, lists, steps, repeats and the SQLite database. No screens and no network.
- The 14-day trial is in `crates/timebox-core/src/trial.rs`: `TRIAL_DAYS` is its length and after it the app is view only (`may_change`). There is no price or licence yet.
- `crates/timebox-google`: Google sign-in and Gmail. Starred conversations become tasks, and replies are sent from them.
- `crates/timebox-ai`: the local model Turtlebox apps share (`docs/SHARED_MODELS.md` in the ceevee repository). It looks for tasks in new mail and drafts replies, on this computer only. The engine is behind the `llama` feature, which needs cmake and clang: `npm run tauri dev -- --features llama`.
- `crates/timebox-mcp`: the connector for Claude and other AI apps on the same computer (MCP over stdio). They start `TimeBox --mcp` themselves. It can't delete anything, send email or read the text of emails.
- `crates/timebox-sync` and `service`: locking changes and passing them between devices, and the service in between (`docs/SYNC.md`).
- `crates/timebox-devices`: decides what goes to the other devices and when, and takes in what they changed. Its tests are in `service/tests/devices.rs`.
- `apps/desktop/src-tauri`: the window and the commands the screens call. The same code builds for iOS.
- `apps/desktop/src`: the screens. `lib/tasks.ts` decides what shows where.
- `apps/desktop/e2e/app.mjs`: drives the real app with a throwaway database (Linux). `e2e/sync.mjs` does it with two of them, the real sync service and a stand-in for Claude.

Run it from `apps/desktop`: `npm ci`, then `npm run tauri dev`. Checks: `cargo test`, `npm run check`, `npm test`. The Build workflow makes unsigned Windows and Mac installers and opens the app on a simulated iPhone. It also asks the real model about made-up emails.

### Releases and updates

Installed copies look for a newer release when they open and every hour, show a banner, and install it when "Install and restart" is pressed (`apps/desktop/src-tauri/src/updates.rs`).

To release: raise `version` in `Cargo.toml` (nothing else holds it), add a section for it to `CHANGELOG.md`, push, then run the **Release** workflow by hand. It tests, builds, signs and publishes a GitHub release. The release's `stable.json` is what installed copies read. The **Update test** workflow checks, with a throwaway key, that a copy on Windows and on a Mac really updates itself. Gather small fixes under the next version and release them together: the last number is the smallest step that Apple allows. The middle number is for big changes. A TestFlight build that only has fixes keeps its version and gets a new build number by itself.

Repository secrets it uses, with the same values as CeeVee's ([docs/RELEASE_SETUP.md](docs/RELEASE_SETUP.md) says how to make each):

- `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: required. The key signs update files, and its public half is in `tauri.conf.json`. A copy accepts nothing signed with another key, so never replace it.
- `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_CLIENT_SECRET`, and the variables `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE`: optional. Without them the Windows installer is unsigned and Windows warns about it.
- `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`: optional. Without them macOS warns when TimeBox is first opened.

The **TestFlight** workflow, run by hand, builds the iPhone app and sends it to App Store Connect. It needs `APPLE_TEAM_ID`, `APPLE_API_ISSUER`, `APPLE_API_KEY` (the key's ID) and `APPLE_API_KEY_P8` (the text of the key file).

The **Check release secrets** workflow, also run by hand, tries each of them on a throwaway file.

Copies look at `dl.turtlebox.studio/timebox/` first and at GitHub when nothing is there. Releases go to both. The first is written with an AWS role that can only change `timebox/`. GitHub only works while this repository is public.

## The web version

A private to-do page for everything that needs its owner: Claude sessions, Claude projects, email and their own tasks. It is a claude.ai artifact with its own database.

- `app/`: the page. `app.js` holds the screens and only knows tasks. `connectors.js` holds the mail and AI services it can use (Gmail and Claude so far). `style.css` and `dark.css` follow Turtlebox Design 2.0. `icons.json` is made by `icons.mjs` from a turtlebox-ui checkout (Phosphor Icons, MIT).
- `brand/`: the TimeBox logo and icon as SVG and PNG. `brand/alternates/` keeps two other designs. `node brand/make.mjs` redraws them all, every app icon and the sidebar mark; add `clock` or `round-the-box` to put an alternate in the app. It needs Playwright.
- `agent/worker.md`: the prompt of the "TimeBox check" scheduled task, with one file per service in `agent/connectors/` added at build. It runs six times a day and whenever a reply is sent from the page.
- `agent/connect-project.md`: the message to paste into another Claude project so its threads show up here.
- `build.py`: puts the parts together and writes `dist/index.html`, the file to upload to the artifact, and `dist/worker.md`.
- `test/app.test.js`: browser test with stand-ins for the database and connectors. Run `python3 build.py --test && node test/app.test.js`.

An email is sent only when "Send email" is pressed in the page.

## Adding a mail or AI service

1. Add an entry to `MAIL` or `AI` in `app/connectors.js`, and take it out of `PLANNED`.
2. Add `agent/connectors/<id>.md`: how its tasks are found, and what to do with a reply. An AI service that handles its own tasks reads the items whose `handler` is its id.
3. Allow its tools in the artifact's declaration, and add the document `connections/<id>` to the database.

Changing anything in `agent/` does not change the scheduled task: update the task's prompt too.

To build, copy `config.example.json` to `config.json` (not committed) and fill it in. `dist/worker.md` is then the task's prompt.
