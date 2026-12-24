#!/usr/bin/env python3
"""Render every mockup to a PNG beside it, and rebuild index.html, the gallery.

    render.py                 every mockup
    render.py gnome/viewer    only mockups whose path contains the argument

Needs Playwright and its headless Chromium; README.md beside this file says how they
are set up. A mockup is an .html file in a folder beside this script; the picture is
the element with class "stage", and the list with class "notes" is its legend.
"""

import html
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent
# Folder, its heading in the gallery, and the pixels drawn per CSS pixel.
FOLDERS = [
    ("map", "The whole of v1", 1),
    ("gnome", "GNOME", 1),
    ("android", "Android", 2),
    ("windows", "Windows", 1),
    ("options", "Options put to the owner", None),
]

GALLERY_HEAD = """<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Hoard mockups</title>
<meta name="claude:search" content="Gallery of the design mockups of Hoard, a self-hosted collection manager: its GNOME desktop app, its Android app and its Windows app. Each screen is a picture with a numbered legend beneath it. Generated from the mockup files by render.py.">
<style>
:root { --bg: #f4f3f1; --card: #fff; --ink: #1f1e24; --dim: #5f5d68; --line: #d9d7d2; --mark: #d6006e; color-scheme: light; }
@media (prefers-color-scheme: dark) { :root:not([data-theme="light"]) { --bg: #17171a; --card: #222226; --ink: #ececf0; --dim: #a3a1ad; --line: #38383e; --mark: #ff5fa8; color-scheme: dark; } }
:root[data-theme="dark"] { --bg: #17171a; --card: #222226; --ink: #ececf0; --dim: #a3a1ad; --line: #38383e; --mark: #ff5fa8; color-scheme: dark; }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--ink); font: 16px/1.5 "Adwaita Sans", Inter, system-ui, sans-serif; }
main { max-width: 1320px; margin: 0 auto; padding: 24px 16px 64px; }
h1 { font-size: 28px; margin: 0 0 4px; } h1 + p { color: var(--dim); margin: 0 0 8px; max-width: 65ch; }
h2 { font-size: 13px; text-transform: uppercase; letter-spacing: .08em; color: var(--dim); margin: 40px 0 12px; border-bottom: 1px solid var(--line); padding-bottom: 6px; }
nav { display: flex; flex-wrap: wrap; gap: 6px 14px; font-size: 14px; margin-top: 12px; }
a { color: inherit; }
section { background: var(--card); border: 1px solid var(--line); border-radius: 12px; margin: 0 0 20px; overflow: hidden; }
section h3 { font-size: 18px; margin: 0; padding: 14px 18px 0; } section h3 small { font-weight: 400; color: var(--dim); font-size: 13px; margin-left: 8px; }
section .pic { overflow-x: auto; padding: 12px 18px; } section img { display: block; max-width: 100%; height: auto; border-radius: 6px; }
section.phone img { max-width: min(100%, 380px); }
section ol { margin: 0; padding: 0 18px 16px 44px; max-width: 75ch; } section li { margin: 3px 0; } section li::marker { color: var(--mark); font-weight: 700; }
</style>
</head>
<body>
<main>
<h1>Hoard mockups</h1>
<p>Every mockup in <code>docs/design/mockups/</code>, as rendered. The numbers on a picture are callouts, not part of the screen; the list under it says what each marks. What the screens do is written in <code>docs/design/interaction.md</code>.</p>
"""


def main() -> None:
    only = sys.argv[1:]
    entries = []  # (folder, order, path, title, notes)
    with sync_playwright() as p:
        browser = p.chromium.launch()
        for folder, _, scale in FOLDERS:
            for path in sorted((ROOT / folder).glob("*.html")):
                rel = path.relative_to(ROOT).as_posix()
                s = scale or (2 if "android" in path.name else 1)
                page = browser.new_page(viewport={"width": 1600, "height": 1000}, device_scale_factor=s)
                page.goto(path.as_uri())
                page.wait_for_load_state("networkidle")
                order = int(page.get_attribute("body", "data-order") or 100)
                notes = page.inner_html("ol.notes") if page.query_selector("ol.notes") else ""
                entries.append((folder, order, rel, page.title(), notes, s))
                if not only or any(o in rel for o in only):
                    page.locator(".stage").screenshot(path=str(path.with_suffix(".png")))
                    print("rendered", rel)
                page.close()
        browser.close()

    out = [GALLERY_HEAD, "<nav>"]
    present = [f for f in FOLDERS if any(e[0] == f[0] for e in entries)]
    out += [f'<a href="#{f[0]}">{html.escape(f[1])}</a>' for f in present]
    out.append("</nav>")
    for folder, heading, _ in present:
        out.append(f'<h2 id="{folder}">{html.escape(heading)}</h2>')
        for _, _, rel, title, notes, s in sorted(e for e in entries if e[0] == folder):
            png = rel[:-5] + ".png"
            cls = ' class="phone"' if s == 2 else ""
            out.append(f"<section{cls}><h3>{html.escape(title)}<small>{rel}</small></h3>")
            out.append(f'<div class="pic"><img src="{png}" alt="{html.escape(title)}" loading="lazy"></div>')
            if notes.strip():
                out.append(f"<ol>{notes.strip()}</ol>")
            out.append("</section>")
    out.append("</main>\n</body>\n</html>\n")
    (ROOT / "index.html").write_text("\n".join(out))
    print("wrote index.html,", len(entries), "mockups")


if __name__ == "__main__":
    main()
