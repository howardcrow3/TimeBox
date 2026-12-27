# TimeBox

A private to-do page for everything that needs its owner: Claude sessions, Claude projects, email and their own tasks. It is a claude.ai artifact with its own database.

- `app/index.html`: the page. It shows the list and each task's history, and takes replies. It reads email threads live from Gmail, and sends an email only when "Send email" is pressed.
- `agent/worker.md`: the prompt of the "TimeBox check" scheduled task. It runs six times a day and whenever a reply is sent from the page.
- `agent/connect-project.md`: the message to paste into another Claude project so its threads show up here.
- `build.py`: puts the connect message into the page and writes `dist/index.html`, the file to upload to the artifact.
- `test/app.test.js`: browser test with stand-ins for the database and connectors. Run `node test/app.test.js`.

Changing `agent/worker.md` does not change the scheduled task: update the task's prompt too.

To build, copy `config.example.json` to `config.json` (not committed) and fill it in. `dist/worker.md` is then the task's prompt.
