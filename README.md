# TimeBox

A private to-do page for everything that needs its owner: Claude sessions, Claude projects, email and their own tasks. It is a claude.ai artifact with its own database.

- `app/`: the page. `app.js` holds the screens and only knows tasks. `connectors.js` holds the mail and AI services it can use (Gmail and Claude so far). `style.css` and `dark.css` follow Turtlebox Design 2.0. `icons.json` is made by `icons.mjs` from a turtlebox-ui checkout (Phosphor Icons, MIT).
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
