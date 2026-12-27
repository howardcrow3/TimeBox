"""Fills in config.json and writes dist/: index.html to upload, worker.md as the scheduled task's prompt."""
import json
from pathlib import Path
root = Path(__file__).parent
conf = json.loads((root / "config.json").read_text())


def fill(name):
    text = (root / name).read_text()
    for key, value in conf.items():
        text = text.replace(f"@@{key}@@", value)
    return text


page, text = fill("app/index.html"), fill("agent/connect-project.md").strip()
assert "</script" not in text and page.count("@@CONNECT@@") == 1
(root / "dist").mkdir(exist_ok=True)
(root / "dist/index.html").write_text(page.replace("@@CONNECT@@", text))
(root / "dist/worker.md").write_text(fill("agent/worker.md"))
