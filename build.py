"""Fills in config.json and writes dist/: index.html to upload, worker.md as the scheduled task's prompt.
Run `build.py --test` to build dist/test.html from config.example.json instead."""
import json
import sys
from pathlib import Path

root = Path(__file__).parent
test = "--test" in sys.argv
conf = json.loads((root / ("config.example.json" if test else "config.json")).read_text())
read = lambda name: (root / name).read_text().strip()


def fill(text, parts):
    for key, value in {**parts, **conf}.items():
        text = text.replace(f"@@{key}@@", value)
    assert "@@" not in text, text[text.index("@@"):][:60]
    return text


dark = read("app/dark.css")
themes = f":root[data-theme=dark]{{{dark}}}\n@media(prefers-color-scheme:dark){{:root:not([data-theme=light]){{{dark}}}}}"
connect = fill(read("agent/connect-project.md"), {})
assert "</script" not in connect
page = fill(read("app/index.html"), {"CSS": read("app/style.css"), "DARK": themes, "ICONS": read("app/icons.json"),
                                     "CONNECTORS": read("app/connectors.js"), "APP": read("app/app.js"), "HUES": read("app/hues.json"), "CONNECT": connect})
(root / "dist").mkdir(exist_ok=True)
if test:
    extra = "window.addTestAI=()=>{AI.robo={name:'Robo',icon:'robot',hue:9,wake:i=>{window.woke=i.id;return true},check:()=>true};connections.robo={at:Date.now()};draw()};"
    (root / "dist/test.html").write_text(page.replace("/* ---------- start ---------- */", extra))
else:
    (root / "dist/index.html").write_text(page)
    services = "\n\n".join(p.read_text().strip() for p in sorted((root / "agent/connectors").glob("*.md")))
    (root / "dist/worker.md").write_text(fill(read("agent/worker.md"), {"SERVICES": services, "ICONLIST": ", ".join(json.loads(read("app/hues.json")))}))
