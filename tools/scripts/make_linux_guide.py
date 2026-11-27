"""Makes the self-contained LINUX-SERVER.html from docs/guides/LINUX-SERVER.md (RM-10).

    python -I tools/scripts/make_linux_guide.py [SRC.md [DST.html]]

A deliberately small Markdown converter, only for the subset the guide uses: headings, paragraphs, bullet and numbered lists (nested blocks
inside an item: code, tables, sub-lists), fenced code, pipe tables, `code`, **bold**, *italic*, [text](url). HTML comments (`<!-- TODO ... -->`
notes for the maintainer) are dropped: they never reach the HTML. The page needs nothing from the internet (one inline stylesheet, one inline
script for the copy buttons; it reads fine with the script off).
"""
import html
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "docs" / "guides" / "LINUX-SERVER.md"
DST_NAME = "LINUX-SERVER.html"

_COMMENT = re.compile(r"<!--.*?-->", re.S)
_ITEM = re.compile(r"^(\d+\.|[-*])\s+")
_FENCE = re.compile(r"^\s*```")
_HEAD = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")


def strip_comments(md):
    """The text without `<!-- ... -->` (a comment alone on its line leaves no blank line behind)."""
    out = _COMMENT.sub("", md)
    return "\n".join(l.rstrip() if not l.strip() else l for l in out.split("\n"))


def inline(text):
    """Inline Markdown of one run of text to HTML (everything else is escaped)."""
    spans = []

    def keep(m):
        spans.append(m.group(1))
        return f"\x00{len(spans) - 1}\x00"

    t = re.sub(r"`([^`]+)`", keep, text)
    t = html.escape(t, quote=False)
    t = re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", lambda m: f'<a href="{html.escape(m.group(2), quote=True)}">{m.group(1)}</a>', t)
    t = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", t)
    t = re.sub(r"(?<![\w*])\*(?!\s)(.+?)(?<!\s)\*(?![\w*])", r"<em>\1</em>", t)
    return re.sub(r"\x00(\d+)\x00", lambda m: f"<code>{html.escape(spans[int(m.group(1))], quote=False)}</code>", t)


def slug(text):
    return re.sub(r"[^a-z0-9]+", "-", re.sub(r"<[^>]+>", "", text).lower()).strip("-")


def _cells(line):
    s = line.strip()
    s = s[1:] if s.startswith("|") else s
    s = s[:-1] if s.endswith("|") and not s.endswith("\\|") else s
    return [c.strip().replace("\\|", "|") for c in re.split(r"(?<!\\)\|", s)]


def _is_sep(line):
    c = _cells(line)
    return bool(c) and all(re.fullmatch(r":?-{3,}:?", x) for x in c)


def _starts_block(lines, i):
    l = lines[i]
    return bool(_FENCE.match(l) or _HEAD.match(l) or _ITEM.match(l) or (l.lstrip().startswith("|") and i + 1 < len(lines) and _is_sep(lines[i + 1])))


def blocks(lines):
    """Block-level Markdown (a list of lines) to HTML."""
    out = []
    i = 0
    while i < len(lines):
        line = lines[i]
        if not line.strip():
            i += 1
        elif _FENCE.match(line):
            indent = len(line) - len(line.lstrip())
            body = []
            i += 1
            while i < len(lines) and not _FENCE.match(lines[i]):
                body.append(lines[i][indent:] if lines[i][:indent].strip() == "" else lines[i])
                i += 1
            i += 1
            out.append(f'<pre><code>{html.escape(chr(10).join(body), quote=False)}</code></pre>')
        elif (m := _HEAD.match(line)):
            n, text = len(m.group(1)), inline(m.group(2))
            out.append(f'<h{n} id="{slug(text)}">{text}</h{n}>')
            i += 1
        elif line.lstrip().startswith("|") and i + 1 < len(lines) and _is_sep(lines[i + 1]):
            head = _cells(line)
            i += 2
            rows = []
            while i < len(lines) and lines[i].lstrip().startswith("|"):
                rows.append(_cells(lines[i]))
                i += 1
            th = "".join(f"<th>{inline(c)}</th>" for c in head)
            tr = "".join("<tr>" + "".join(f"<td>{inline(c)}</td>" for c in r) + "</tr>" for r in rows)
            out.append(f"<table><thead><tr>{th}</tr></thead><tbody>{tr}</tbody></table>")
        elif (m := _ITEM.match(line)):
            tag = "ol" if m.group(1)[0].isdigit() else "ul"
            items = []
            while i < len(lines):
                j = i
                while j < len(lines) and not lines[j].strip():
                    j += 1  # (a blank line between two items of the same kind does not end the list)
                if j < len(lines) and _ITEM.match(lines[j]) and (_ITEM.match(lines[j]).group(1)[0].isdigit() == (tag == "ol")):
                    i = j
                m = _ITEM.match(lines[i])
                if not m:
                    break
                width = m.end()
                body = [lines[i][width:]]
                i += 1
                while i < len(lines):
                    l = lines[i]
                    if not l.strip():
                        j = i
                        while j < len(lines) and not lines[j].strip():
                            j += 1
                        if j < len(lines) and lines[j].startswith(" "):
                            body.extend([""] * (j - i))
                            i = j
                            continue
                        break
                    if l.startswith(" "):
                        body.append(l[min(width, len(l) - len(l.lstrip())):])
                        i += 1
                    else:
                        break
                items.append(body)
            lis = []
            for body in items:
                h = blocks(body)
                if h.startswith("<p>") and h.count("<p>") == 1 and h.endswith("</p>"):
                    h = h[3:-4]
                lis.append(f"<li>{h}</li>")
            out.append(f"<{tag}>{''.join(lis)}</{tag}>")
        else:
            para = [line.strip()]
            i += 1
            while i < len(lines) and lines[i].strip() and not _starts_block(lines, i):
                para.append(lines[i].strip())
                i += 1
            out.append(f"<p>{inline(' '.join(para))}</p>")
    return "\n".join(out)


CSS = """
:root{--bg:#ffffff;--fg:#1d2430;--mute:#5b6676;--line:#d6dbe3;--code:#f1f3f7;--accent:#1c6e3d;--warn:#fff6dc}
@media (prefers-color-scheme:dark){:root{--bg:#161a20;--fg:#e3e7ee;--mute:#99a3b2;--line:#323a47;--code:#222833;--accent:#6fcf97;--warn:#3a3317}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.6 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:52rem;margin:0 auto;padding:1rem 16px 4rem}
h1{font-size:1.9rem;line-height:1.2;margin:1.2rem 0 .8rem}
h2{font-size:1.4rem;margin:2.4rem 0 .6rem;padding-top:.6rem;border-top:1px solid var(--line)}
h3{font-size:1.1rem;margin:1.6rem 0 .4rem}
a{color:var(--accent)}
code{background:var(--code);padding:.1em .35em;border-radius:4px;font:.92em ui-monospace,Consolas,Menlo,monospace;overflow-wrap:anywhere}
pre{position:relative;background:var(--code);border:1px solid var(--line);border-radius:6px;padding:.7rem .9rem;overflow-x:auto;margin:.7rem 0}
pre code{background:none;padding:0;overflow-wrap:normal;white-space:pre}
.copy{position:absolute;top:.35rem;right:.35rem;font:.75rem system-ui,sans-serif;padding:.15rem .5rem;border:1px solid var(--line);border-radius:4px;background:var(--bg);color:var(--fg);cursor:pointer}
table{border-collapse:collapse;display:block;overflow-x:auto;margin:.8rem 0;font-size:.92rem}
th,td{border:1px solid var(--line);padding:.4rem .6rem;text-align:left;vertical-align:top;min-width:6rem}
th{background:var(--code)}
li{margin:.25rem 0}
nav.toc{background:var(--code);border:1px solid var(--line);border-radius:6px;padding:.6rem 1rem;margin:1rem 0}
nav.toc ol{margin:.2rem 0;padding-left:.4rem;list-style:none}
"""

JS = """
for (const pre of document.querySelectorAll('pre')) {
  const b = document.createElement('button');
  b.className = 'copy'; b.type = 'button'; b.textContent = 'Copy';
  b.onclick = () => {
    const t = pre.querySelector('code').textContent;
    const done = () => { b.textContent = 'Copied'; setTimeout(() => b.textContent = 'Copy', 1500); };
    if (navigator.clipboard) navigator.clipboard.writeText(t).then(done, () => {});
  };
  pre.appendChild(b);
}
"""


def render(md):
    """The whole self-contained HTML page of a guide's Markdown."""
    md = strip_comments(md).replace("\r\n", "\n")
    lines = md.split("\n")
    title = next((m.group(2) for l in lines if (m := _HEAD.match(l)) and len(m.group(1)) == 1), "Linux server guide")
    body = blocks(lines)
    toc = re.findall(r'<h2 id="([^"]+)">(.*?)</h2>', body)
    nav = ""
    if toc:
        nav = '<nav class="toc"><strong>Contents</strong><ol>' + "".join(f'<li><a href="#{i}">{t}</a></li>' for i, t in toc) + "</ol></nav>"
        first = body.find("</h1>") + 5
        # (the contents go after the introduction: before the first section)
        k = body.find("<h2 ")
        body = body[:k] + nav + "\n" + body[k:] if k >= 0 else body[:first] + nav + body[first:]
    return (f'<!doctype html>\n<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">'
            f"<title>{html.escape(re.sub(r'<[^>]+>', '', inline(title)), quote=False)}</title><style>{CSS}</style></head><body><main>\n{body}\n</main><script>{JS}</script></body></html>\n")


def make(src=SRC, dst=None):
    """Writes the HTML next to `src` (or at `dst`); returns its path."""
    src = Path(src)
    dst = Path(dst) if dst else src.with_name(DST_NAME)
    dst.write_text(render(src.read_text(encoding="utf-8")), encoding="utf-8", newline="\n")
    return dst


def main(argv):
    src = Path(argv[0]) if argv else SRC
    out = make(src, argv[1] if len(argv) > 1 else None)
    print(f"[guide] {out} ({out.stat().st_size // 1024} KB)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
