# The website's structure: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Split the website's three longest pages and regroup its
sidebar, as `docs/superpowers/specs/2026-12-02-website-structure-design.md`
designs it, so that every old link still lands where it pointed.

**Architecture:** A one-off script, `split.py`, cuts a page's `##`
sections into new pages, moves their headings up a level, and points
every link to a moved heading at its new page. The text itself moves
unchanged. A frozen map, `docs/src/moved.json`, written from the old
pages' ids and the new build, lets `MovedAnchors.astro` send an old
`#heading` link on to its new page in the browser, and
`docs/scripts/check.mjs` checks that every entry lands.

**Tech stack:** Astro 7.3.6, Starlight 0.43.2, starlight-links-validator,
Python 3 and Node for the one-off scripts. Cargo is `~/.cargo/bin/cargo`;
set `CARGO_TARGET_DIR` to the worktree's `target/`.

**Base:** `claude/docs-structure`, which is pull request #422's branch
plus the spec and this plan. Once #422 merges, rebase onto `main` before
the pull request (Task 8). Before Task 1, `git status --short` prints
nothing.

**Where commands run:** every Run line starts at the repository's root.
Lines for the site say `(cd docs && ...)`, so the shell's directory never
changes. `<scratchpad>` is a folder outside the repository for files that
are not committed: the one-off scripts, the old ids and the pictures.

**How to look:** there is no display. Serve the built site with
`(cd docs && npm run build && npx astro preview --background --port 4329 --host 127.0.0.1)`
(`(cd docs && npx astro preview stop)` stops it), and take pictures with
headless Chromium into `<scratchpad>/look/`:

```bash
mkdir -p <scratchpad>/look
shot() { chromium --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 --window-size=$2,$3 --virtual-time-budget=4000 ${4:+--force-dark-mode} ${4:+--blink-settings=preferredColorScheme=0} --screenshot=<scratchpad>/look/$1.png "http://127.0.0.1:4329/tabletist/$5" 2>/dev/null; }
shot index 1440 1000 "" settings-and-files/
shot keys-dark 390 1400 dark omarchy-keys/
```

The arguments are the picture's name, the width, the height, `dark` or
`""`, and the page. Open the PNGs with the Read tool. These looks are by
eye only: none becomes a test.

What a picture cannot show (where a link landed) is read from the page
with `<scratchpad>/cdp.mjs`, which loads a page in headless Chromium,
waits, and prints what a JavaScript expression returns. `SCRATCH` is the
folder for its Chromium profile:

```js
// usage: node cdp.mjs <url> <js-expression-after-load> [waitms]
import { spawn } from 'node:child_process';
const [url, expr, wait = '3000'] = process.argv.slice(2);
const port = 9333 + Math.floor(Math.random() * 500);
const prof = `${process.env.SCRATCH}/chrome-prof-${port}`;
const ch = spawn('chromium', ['--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${prof}`, '--no-first-run', `--window-size=${process.env.WIDTH ?? 800},1000`, 'about:blank'], { stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws;
for (let i = 0; i < 50; i++) {
	try {
		const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
		const page = list.find((t) => t.type === 'page');
		if (page) { ws = new WebSocket(page.webSocketDebuggerUrl); break; }
	} catch {}
	await sleep(200);
}
await new Promise((r) => ws.addEventListener('open', r));
let id = 0; const pending = new Map(); const logs = [];
ws.addEventListener('message', (e) => {
	const m = JSON.parse(e.data);
	if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
	if (m.method === 'Runtime.consoleAPICalled') logs.push('console: ' + m.params.args.map((a) => a.value ?? a.description).join(' '));
	if (m.method === 'Runtime.exceptionThrown') logs.push('exception: ' + JSON.stringify(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text));
	if (m.method === 'Network.responseReceived' && m.params.response.status >= 400) logs.push(`http ${m.params.response.status} ${m.params.response.url}`);
	if (m.method === 'Network.loadingFailed') logs.push(`failed ${m.params.errorText} ${m.params.requestId}`);
});
const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
await send('Runtime.enable'); await send('Network.enable'); await send('Page.enable');
await send('Page.navigate', { url });
await sleep(Number(wait));
const res = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
console.log(JSON.stringify(res.result?.result?.value ?? res.result, null, 1));
console.log(logs.join('\n'));
ws.close(); ch.kill();
```

**How it was made:** the whole change was built and checked first
(`npm run check`, the Rust test, both break tests in Task 6, the old
links followed in headless Chromium, the pages by eye). The scripts and
file contents below are that tree's, and replaying this plan on a fresh
copy of the base gives the same 24 files byte for byte.

---

## Where the plan departs from the spec (each needs a yes)

1. **The pointer to Editing files is in Editing data's opening**, not
   where the section was. With the section gone, the line would end
   "When someone else changed the row", a section about something else.
   The opening now says the tables of a Files connection are edited the
   same way and links to [Editing files].
2. **Link text that named an old page now names the new one.** Eleven
   links: "Settings and files" becomes "The connections file" where it
   points there, "The Omarchy look" becomes "Omarchy keys", "Edit files"
   becomes "Editing files", and "Every file is described in Settings and
   files" becomes "... in Files and command line". AGENTS.md asks that
   link text quoting a title follow it.
3. **Three passages that pointed across the split change.** The files
   table said `settings.toml` holds "The options above"; it now says "The
   options in [The settings file]". The connections file said the move
   from `connections.json` "writes the two files above", meaning a table
   now on another page; it now names `connections.toml` and
   `last_used.json`. Translating's steps for a new language named
   `settings-and-files.md` and `omarchy.md`; they now name
   `settings-window.md`, `settings-file.md` and `omarchy-keys.md`.
4. **The index page sums up each page in a few words** rather than
   repeating each page's description, which runs to a sentence.
5. **The site check also fails when an old page lacks the script** that
   sends its moved headings on, not only when an entry does not land.

---

## File map

- Create `docs/src/content/docs/settings-window.md`, `settings-file.md`,
  `connections-file.md`, `files-and-command-line.md`,
  `administrator-policy.md`, `omarchy-keys.md`, `editing-files.md`: the
  new pages, cut by `split.py`.
- Modify `docs/src/content/docs/settings-and-files.md` (the index),
  `omarchy.md` and `editing-data.md`: what stays.
- Modify `agents.md`, `browsing-data.md`, `connections.md`,
  `keyboard-shortcuts.md`, `macos.md`, `speed-and-security.md`,
  `translating.md`: links to moved headings.
- Modify `crates/tabletist-core/src/connections/file.rs`: the test reads
  `connections-file.md`.
- Modify `docs/src/sidebar.mjs`: five groups.
- Create `docs/src/moved.json` and `docs/src/components/MovedAnchors.astro`;
  modify `docs/src/components/Footer.astro` and `docs/scripts/check.mjs`.
- Modify `AGENTS.md`: the Website section.

---

### Task 1: Record the old pages' ids

Every link someone has to these pages names one of the ids they have now.
Record them before anything moves.

- [ ] **Step 1: Write the recorder**

Write `<scratchpad>/old-ids.mjs`:

```js
// Writes every id of the three pages that will be split, in page order, as
// the built site has them now. usage (at the repo root, after a build):
//   node old-ids.mjs <out.json>
import { readFileSync, writeFileSync } from 'node:fs';

const out = {};
for (const page of ['settings-and-files', 'omarchy', 'editing-data']) {
	const html = readFileSync(`docs/dist/${page}/index.html`, 'utf8');
	const main = html.slice(html.indexOf('<main'), html.indexOf('</main>'));
	out[page] = [...main.matchAll(/ id="([^"]+)"/g)].map(([, id]) => id);
}
writeFileSync(process.argv[2], JSON.stringify(out, null, 1));
for (const [page, ids] of Object.entries(out)) console.log(page, ids.length);
```

- [ ] **Step 2: Build and record**

Run: `(cd docs && npm ci && npm run build) && node <scratchpad>/old-ids.mjs <scratchpad>/old-ids.json`
Expected:

```
settings-and-files 125
omarchy 22
editing-data 18
```

Nothing in the repository changes in this task, and nothing is committed.

### Task 2: Split Settings and files into five pages

**Files:**
- Create: the five settings pages
- Modify: `docs/src/content/docs/settings-and-files.md`, seven pages' links, `crates/tabletist-core/src/connections/file.rs`

- [ ] **Step 1: Write the split script**

Tasks 3 and 4 use it too. Write `<scratchpad>/split.py`:

````python
# Splits one page of docs/src/content/docs into the pages PAGES names.
# usage: python3 -I split.py <old-ids.json> <page>    (run at the repo root)
#
# A moved section's "## " heading becomes the new page's title and its
# headings move up one level; a second section on the same page keeps its
# "## " heading. Each id of the old page (old-ids.json, read from the built
# page before the split) goes with the section it was in. Links to a moved
# id, on every page of the site, then point at its new page.
import json
import re
import sys
from pathlib import Path

DOCS = Path('docs/src/content/docs')

PAGES = {
    'settings-and-files': [
        ('settings-window', 'The Settings window',
         'Every option of the Settings window, pane by pane, with its choices and its default.',
         ['the-settings-window']),
        ('settings-file', 'The settings file',
         'How Tabletist reads and watches settings.toml, and every key with its values and default.',
         ['the-settings-file']),
        ('files-and-command-line', 'Files and command line',
         'Where Tabletist keeps its settings, state and logs on Linux, macOS and Windows, and its command-line options.',
         ['files', 'command-line-options']),
        ('connections-file', 'The connections file',
         'Every key of a saved connection in connections.toml, an example, and agent access changed outside Tabletist.',
         ['the-connections-file']),
        ('administrator-policy', "The administrator's policy",
         'The limits an administrator sets in managed.toml for everyone on the computer, for agents and for each connection.',
         ['the-administrators-policy']),
    ],
    'omarchy': [
        ('omarchy-keys', 'Omarchy keys',
         'Every key of the Omarchy look, grouped by where it works, from the picker and the sidebar to the SQL editor and Settings.',
         ['the-keyboard']),
    ],
    'editing-data': [
        ('editing-files', 'Editing files',
         'Edit the tables of a Files connection, what a save writes back to a CSV or other file, and editing a .duckdb file.',
         ['edit-files']),
    ],
}


def slug(text):
    text = re.sub(r'[^\w\s-]', '', text.lower())
    return re.sub(r'\s', '-', text.strip())


def sections(lines):
    """The "## " headings outside code fences: (line index, base slug)."""
    found, fence = [], False
    for index, line in enumerate(lines):
        if line.startswith('```'):
            fence = not fence
        elif not fence and line.startswith('## '):
            found.append((index, slug(line[3:])))
    return found


def demote(chunk):
    out, fence = [], False
    for line in chunk:
        if line.startswith('```'):
            fence = not fence
        elif not fence and re.match(r'#{3,6} ', line):
            line = line[1:]
        out.append(line)
    return out


def main():
    old_ids = json.loads(Path(sys.argv[1]).read_text())
    page = sys.argv[2]
    parts = PAGES[page]
    ids = old_ids[page]
    lines = (DOCS / f'{page}.md').read_text().split('\n')
    heads = sections(lines)

    # Each "## " heading's id, found in order among the old ids (a repeated
    # heading's id has a -1 after it).
    head_ids, at = [], 0
    for _, base in heads:
        while not re.fullmatch(re.escape(base) + r'(-\d+)?', ids[at]):
            at += 1
        head_ids.append(ids[at])
        at += 1

    dest_of_section = {sid: new for new, _, _, sids in parts for sid in sids}
    title_ids = {sids[0]: new for new, _, _, sids in parts}
    # Where every old id is now: the page of the section it was in.
    where, current = {}, page
    for id_ in ids:
        if id_ in head_ids:
            current = dest_of_section.get(id_, page)
        where[id_] = current

    def target(id_, here):
        """The link to an old id, from page `here`."""
        dest = where.get(id_, page)
        if id_ in title_ids:
            return f'/tabletist/{dest}/'
        if dest == here:
            return f'#{id_}'
        return f'/tabletist/{dest}/#{id_}'

    def relink_local(text, here):
        return re.sub(r'\]\(#([^)]+)\)', lambda m: f']({target(m.group(1), here)})', text)

    # Cut the sections out, last first.
    bounds = [i for i, _ in heads] + [len(lines)]
    chunk_of = {}
    for n, (start, _) in enumerate(heads):
        chunk_of[head_ids[n]] = lines[start:bounds[n + 1]]
    keep = lines[:]
    for n in reversed(range(len(heads))):
        if head_ids[n] in dest_of_section:
            del keep[heads[n][0]:bounds[n + 1]]

    for new, title, description, sids in parts:
        body = []
        for k, sid in enumerate(sids):
            chunk = chunk_of[sid]
            if k == 0:
                chunk = demote(chunk[1:])
            body += chunk
        while body and body[0] == '':
            body.pop(0)
        while body and body[-1] == '':
            body.pop()
        text = f'---\ntitle: {title}\ndescription: {description}\n---\n\n' + '\n'.join(body) + '\n'
        (DOCS / f'{new}.md').write_text(relink_local(text, new))

    rest = '\n'.join(keep)
    rest = re.sub(r'\n{3,}', '\n\n', rest).rstrip('\n') + '\n'
    (DOCS / f'{page}.md').write_text(relink_local(rest, page))

    # Links from every page to a moved id of this page.
    def relink(m):
        id_ = m.group(1)
        if where.get(id_, page) == page:
            return m.group(0)
        return f']({target(id_, None)})'

    for path in sorted(DOCS.glob('*.md*')):
        text = path.read_text()
        new_text = re.sub(rf'\]\(/tabletist/{re.escape(page)}/#([^)]+)\)', relink, text)
        if new_text != text:
            path.write_text(new_text)
            print('relinked', path.name)

    moved = {i: target(i, None) for i, d in where.items() if d != page}
    print(json.dumps(moved, indent=1)[:600])


main()
````

- [ ] **Step 2: Split the page**

Run: `python3 -I <scratchpad>/split.py <scratchpad>/old-ids.json settings-and-files | grep relinked`
Expected:

```
relinked agents.md
relinked browsing-data.md
relinked connections.md
relinked editing-data.md
relinked keyboard-shortcuts.md
relinked macos.md
relinked speed-and-security.md
relinked translating.md
```

`settings-window.md`, `settings-file.md`, `connections-file.md`,
`files-and-command-line.md` and `administrator-policy.md` now exist, and
`settings-and-files.md` holds only its front matter and opening.

- [ ] **Step 3: Fix what the split leaves**

Write `<scratchpad>/fix-settings.py`:

```python
# After split.py settings-and-files: link texts that named the old page,
# the two lines that pointed at it bare, and two openings.
from pathlib import Path

DOCS = Path('docs/src/content/docs')


def sub(name, old, new):
    path = DOCS / name
    text = path.read_text()
    assert text.count(old) == 1, (name, old)
    path.write_text(text.replace(old, new))


for path in sorted(DOCS.glob('*.md')):
    text = path.read_text()
    new = text.replace('[Settings and files](/tabletist/connections-file/',
                       '[The connections file](/tabletist/connections-file/')
    new = new.replace('[Every file is described in Settings and files](/tabletist/files-and-command-line/)',
                      '[Every file is described in Files and command line](/tabletist/files-and-command-line/)')
    if new != text:
        path.write_text(new)
        print('fixed', path.name)

sub('files-and-command-line.md',
    '| `settings.toml` | Settings | The options above |',
    '| `settings.toml` | Settings | The options in [The settings file](/tabletist/settings-file/) |')
sub('files-and-command-line.md',
    'Tabletist keeps settings and state in two folders.\n',
    'Tabletist keeps settings and state in two folders. Its command-line\noptions are at the end of this page.\n')
sub('settings-window.md',
    'Cmd/Ctrl+, opens Settings. Changes apply right away.\n',
    'Cmd/Ctrl+, opens Settings. Changes apply right away. This page lists\nevery option of the window, with its choices and its default.\n')
sub('omarchy.md',
    'The folder and the file are described in\n[Settings and files](/tabletist/settings-and-files/).',
    'The folder and the file are described in\n[Files and command line](/tabletist/files-and-command-line/).')
sub('editing-data.md',
    "[the app's files](/tabletist/settings-and-files/) on this",
    "[the app's files](/tabletist/files-and-command-line/) on this")
sub('translating.md',
    '`docs/src/content/docs/settings-and-files.md` (the Language row and\n'
    '`interface.language`), `docs/src/content/docs/omarchy.md` (the `h` `l`\n'
    'keys) and the top of this page.',
    '`docs/src/content/docs/settings-window.md` (the Language row),\n'
    '`docs/src/content/docs/settings-file.md` (`interface.language`),\n'
    '`docs/src/content/docs/omarchy.md` (the `h` `l` keys) and the top of\n'
    'this page.')
sub('connections-file.md',
    'Saved connections are kept in `connections.toml`, one `[[connections]]`\ntable for each.\n',
    'Saved connections are kept in `connections.toml`, one `[[connections]]`\n'
    'table for each. This page shows an example and every key, how Tabletist\n'
    'reads the file and what it does with one it cannot read, and how it\n'
    'takes agent access changed outside Tabletist.\n')
sub('connections-file.md',
    '`connections.toml`, writes the two files above from it, tells you, and\n'
    'leaves it where it is. If the old file itself cannot be read, it is kept\n'
    'aside in the same way and nothing is written for it, so it is read again\n'
    'once it is mended.\n',
    '`connections.toml`, writes `connections.toml` and `last_used.json` from\n'
    'it, tells you, and leaves it where it is. If the old file itself cannot\n'
    'be read, it is kept aside in the same way and nothing is written for\n'
    'it, so it is read again once it is mended.\n')
```

Run: `python3 -I <scratchpad>/fix-settings.py`
Expected: `fixed agents.md`, `fixed connections.md`, `fixed macos.md`.

- [ ] **Step 4: Write the index page**

Replace `docs/src/content/docs/settings-and-files.md` with:

```markdown
---
title: Settings and files
description: The Settings window, every key of settings.toml and of connections.toml, where Tabletist keeps its files, the administrator's policy, and its command-line options.
pagefind: false
---

What used to be this page has five pages of its own:

- [The Settings window](/tabletist/settings-window/): every option of the
  window, with its choices and its default.
- [The settings file](/tabletist/settings-file/): `settings.toml`, how
  Tabletist reads and watches it, and every key.
- [The connections file](/tabletist/connections-file/):
  `connections.toml`, every key of a saved connection, and an example.
- [Files and command line](/tabletist/files-and-command-line/): where
  Tabletist keeps its files, and its command-line options.
- [The administrator's policy](/tabletist/administrator-policy/):
  `managed.toml`, the limits an administrator sets for everyone.
```

- [ ] **Step 5: See the website example's test fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --locked -p tabletist-core the_websites_example`
Expected: FAIL, a panic in `the_websites_example_is_read_and_written_as_it_shows`:
`settings-and-files.md` no longer has the heading it splits on.

- [ ] **Step 6: Point the test at the connections file's page**

````diff
diff --git a/crates/tabletist-core/src/connections/file.rs b/crates/tabletist-core/src/connections/file.rs
index b0f6e713..4c394cb3 100644
--- a/crates/tabletist-core/src/connections/file.rs
+++ b/crates/tabletist-core/src/connections/file.rs
@@ -1605,15 +1605,14 @@ masked       = ["orders.email", "\"odd.schema\".orders.phone"]
         assert_eq!(ssh.auth, SshAuth::KeyFile { path: "/id".into() });
     }
 
-    /// The example on the website's page of files is a file the app reads,
-    /// and its first connection is one the app writes just so.
+    /// The example on the website's page of the connections file is a file
+    /// the app reads, and its first connection is one the app writes just so.
     #[test]
     fn the_websites_example_is_read_and_written_as_it_shows() {
         // Windows checks the page out with CRLF line ends.
-        let page = include_str!("../../../../docs/src/content/docs/settings-and-files.md")
+        let page = include_str!("../../../../docs/src/content/docs/connections-file.md")
             .replace("\r\n", "\n");
-        let (_, section) = page.split_once("## The connections file").unwrap();
-        let (_, block) = section.split_once("```toml\n").unwrap();
+        let (_, block) = page.split_once("```toml\n").unwrap();
         let (example, _) = block.split_once("```").unwrap();
         let read = read(example).unwrap();
         // The second connection is shown without an id.
````

Run the Step 5 command again. Expected: `test result: ok. 1 passed`.

- [ ] **Step 7: Check**

Run: `(cd docs && npm run check)`
Expected: `ℹ pass 5`, `All internal links are valid.`, `check: 22 pages`.
The new pages are not in the sidebar yet (Task 5).

- [ ] **Step 8: Commit**

```bash
git add docs/src/content/docs crates/tabletist-core/src/connections/file.rs
git commit -m "Split Settings and files into five pages"
```

### Task 3: Move the Omarchy look's keys to their own page

**Files:**
- Create: `docs/src/content/docs/omarchy-keys.md`
- Modify: `omarchy.md`, and links in `agents.md`, `browsing-data.md`, `editing-data.md`, `keyboard-shortcuts.md`

- [ ] **Step 1: Split the page**

Run: `python3 -I <scratchpad>/split.py <scratchpad>/old-ids.json omarchy | grep relinked`
Expected: `relinked agents.md`, `relinked browsing-data.md`,
`relinked editing-data.md`, `relinked keyboard-shortcuts.md`.

- [ ] **Step 2: Fix what the split leaves**

Write `<scratchpad>/fix-omarchy.py`:

```python
# After split.py omarchy: link texts that named the look for its keys, the
# look's description, and a pointer to its keys.
from pathlib import Path

DOCS = Path('docs/src/content/docs')


def sub(name, old, new):
    path = DOCS / name
    text = path.read_text()
    assert text.count(old) == 1, (name, old)
    path.write_text(text.replace(old, new))


for path in sorted(DOCS.glob('*.md')):
    text = path.read_text()
    new = text.replace('[The Omarchy look](/tabletist/omarchy-keys/', '[Omarchy keys](/tabletist/omarchy-keys/')
    if new != text:
        path.write_text(new)
        print('fixed', path.name)

sub('omarchy.md',
    'description: How Tabletist looks and works on Linux, the keys of the Omarchy look, how it follows the Omarchy theme, and how to use your own colors.',
    'description: How Tabletist looks and works on Linux, how it follows the Omarchy theme, how to use your own colors, and its font.')
sub('omarchy.md',
    'loading="lazy"></a>\n\n## Themes',
    'loading="lazy"></a>\n\nIts keys, grouped by where they work, have a page of their own:\n[Omarchy keys](/tabletist/omarchy-keys/).\n\n## Themes')
sub('translating.md',
    '`docs/src/content/docs/omarchy.md` (the `h` `l` keys) and the top of\nthis page.',
    '`docs/src/content/docs/omarchy-keys.md` (the `h` `l` keys) and the\ntop of this page.')
```

Run: `python3 -I <scratchpad>/fix-omarchy.py`
Expected: `fixed agents.md`, `fixed editing-data.md`, `fixed keyboard-shortcuts.md`.

- [ ] **Step 3: Check**

Run: `(cd docs && npm run check)`
Expected: `All internal links are valid.`, `check: 23 pages`.

- [ ] **Step 4: Commit**

```bash
git add docs/src/content/docs
git commit -m "Give the Omarchy look's keys a page of their own"
```

### Task 4: Move Edit files to its own page

**Files:**
- Create: `docs/src/content/docs/editing-files.md`
- Modify: `editing-data.md`, and a link in `connections.md`

- [ ] **Step 1: Split the page**

Run: `python3 -I <scratchpad>/split.py <scratchpad>/old-ids.json editing-data | grep relinked`
Expected: `relinked connections.md`.

- [ ] **Step 2: Point Editing data's opening at the new page, and fix two link texts**

Write `<scratchpad>/fix-editing.py`:

```python
# After split.py editing-data: a pointer to Editing files in the opening.
from pathlib import Path

path = Path('docs/src/content/docs/editing-data.md')
text = path.read_text()
old = 'and delete rows. Pasting rows is not built yet.\n'
new = ('and delete rows. Pasting rows is not built yet. The tables of a Files\n'
       'connection are edited the same way; what a save writes to the file is in\n'
       '[Editing files](/tabletist/editing-files/).\n')
assert text.count(old) == 1
path.write_text(text.replace(old, new))

for page in sorted(Path('docs/src/content/docs').glob('*.md')):
    text = page.read_text()
    new = text.replace('[Edit files](/tabletist/editing-files/)', '[Editing files](/tabletist/editing-files/)')
    if new != text:
        page.write_text(new)
        print('fixed', page.name)
```

Run: `python3 -I <scratchpad>/fix-editing.py`
Expected: `fixed connections.md`, `fixed editing-data.md`: two links
that said "Edit files" now say "Editing files".

- [ ] **Step 3: Check**

Run: `(cd docs && npm run check)`
Expected: `All internal links are valid.`, `check: 24 pages`.

- [ ] **Step 4: Commit**

```bash
git add docs/src/content/docs
git commit -m "Give editing files a page of its own"
```

### Task 5: Group the sidebar in five

**Files:**
- Modify: `docs/src/sidebar.mjs`

- [ ] **Step 1: Replace the groups**

```diff
diff --git a/docs/src/sidebar.mjs b/docs/src/sidebar.mjs
index c9dfebf4..42fd131c 100644
--- a/docs/src/sidebar.mjs
+++ b/docs/src/sidebar.mjs
@@ -3,28 +3,31 @@
 // and llms-full.txt list the pages in the same order.
 export const sidebar = [
 	{
-		label: 'Guide',
-		items: [
-			'what-is-tabletist',
-			'speed-and-security',
-			'download',
-			'getting-started',
-			'browsing-data',
-			'editing-data',
-			'sql-editor',
-			'agents',
-			'omarchy',
-			'macos',
-		],
+		label: 'Start',
+		items: ['what-is-tabletist', 'download', 'getting-started'],
+	},
+	{
+		label: 'Use',
+		items: ['browsing-data', 'editing-data', 'editing-files', 'sql-editor', 'agents'],
+	},
+	{
+		label: 'Looks',
+		items: ['omarchy', 'omarchy-keys', 'macos'],
 	},
 	{
 		label: 'Reference',
 		items: [
 			'connections',
 			'keyboard-shortcuts',
-			'settings-and-files',
-			'build-from-source',
-			'translating',
+			'settings-window',
+			'settings-file',
+			'connections-file',
+			'files-and-command-line',
+			'administrator-policy',
 		],
 	},
+	{
+		label: 'Project',
+		items: ['speed-and-security', 'build-from-source', 'translating'],
+	},
 ];
```

- [ ] **Step 2: Check**

Run: `(cd docs && npm run check) && grep -c '^- \[' docs/dist/llms.txt`
Expected: `check: 24 pages`, then `23`: the line for `llms-full.txt`, the
home page and the sidebar's 21 pages. The index page is not among them
(`grep -c settings-and-files docs/dist/llms.txt` prints `0`).

- [ ] **Step 3: Commit**

```bash
git add docs/src/sidebar.mjs
git commit -m "Group the website's sidebar as Start, Use, Looks, Reference and Project"
```

### Task 6: Send old links to moved headings on

**Files:**
- Create: `docs/src/moved.json`, `docs/src/components/MovedAnchors.astro`
- Modify: `docs/src/components/Footer.astro`, `docs/scripts/check.mjs`

- [ ] **Step 1: Write the component, with an empty map**

Write `docs/src/moved.json` as `{}` for now, then the component.
Write `docs/src/components/MovedAnchors.astro`:

```astro
---
// On a page that was split (src/moved.json), a link to a heading that moved
// to another page goes on to that page and heading. A heading the page still
// has, or none, leaves the page alone.
import moved from '../moved.json';

const map = moved[Astro.locals.starlightRoute.entry.id as keyof typeof moved];
const base = import.meta.env.BASE_URL.replace(/\/?$/, '/');
---

{
	map && (
		<script is:inline define:vars={{ map, base }}>
			const follow = () => {
				let id = location.hash.slice(1);
				try {
					id = decodeURIComponent(id);
				} catch {
					// A malformed hash (#100%) is looked up as it is written.
				}
				if (id && !document.getElementById(id) && map[id]) location.replace(base + map[id]);
			};
			addEventListener('hashchange', follow);
			follow();
		</script>
	)
}
```

Put it on every page:

```diff
diff --git a/docs/src/components/Footer.astro b/docs/src/components/Footer.astro
index 67d5fcf0..fbef0be0 100644
--- a/docs/src/components/Footer.astro
+++ b/docs/src/components/Footer.astro
@@ -2,9 +2,11 @@
 // Starlight's own footer, then the Simple Analytics image that counts a visit
 // without JavaScript. Every page has the footer, so every page counts once.
 import Default from '@astrojs/starlight/components/Footer.astro';
+import MovedAnchors from './MovedAnchors.astro';
 import ShotZoom from './ShotZoom.astro';
 ---
 
 <Default><slot /></Default>
 <ShotZoom />
+<MovedAnchors />
 <noscript><img src="https://queue.simpleanalyticscdn.com/noscript.gif" alt="" referrerpolicy="no-referrer-when-downgrade" /></noscript>
```

- [ ] **Step 2: Write the map**

Write `<scratchpad>/moved.mjs`:

```js
// Writes docs/src/moved.json: for each page that was split, where each of its
// old ids went. usage (at the repo root, after a build of the split pages):
//   node moved.mjs <old-ids.json>
// An id the old page still has is left out (its links still land there). An
// id found on one of the new pages goes to that page and heading; a section's
// own heading, which became a page's title, goes to that page's top.
import { readFileSync, writeFileSync } from 'node:fs';

const SPLIT = {
	'settings-and-files': {
		'the-settings-window': 'settings-window',
		'the-settings-file': 'settings-file',
		files: 'files-and-command-line',
		'the-connections-file': 'connections-file',
		'the-administrators-policy': 'administrator-policy',
	},
	omarchy: { 'the-keyboard': 'omarchy-keys' },
	'editing-data': { 'edit-files': 'editing-files' },
};

const ids = (page) => {
	const html = readFileSync(`docs/dist/${page}/index.html`, 'utf8');
	const main = html.slice(html.indexOf('<main'), html.indexOf('</main>'));
	return new Set([...main.matchAll(/ id="([^"]+)"/g)].map(([, id]) => id));
};

const oldIds = JSON.parse(readFileSync(process.argv[2], 'utf8'));
const moved = {};
for (const [page, titles] of Object.entries(SPLIT)) {
	const still = ids(page);
	const pages = [...new Set(Object.values(titles))];
	const found = Object.fromEntries(pages.map((p) => [p, ids(p)]));
	moved[page] = {};
	for (const id of oldIds[page]) {
		if (still.has(id)) continue;
		const homes = pages.filter((p) => found[p].has(id));
		if (homes.length > 1) throw new Error(`${page}#${id} is on ${homes.join(' and ')}`);
		if (homes.length === 1) moved[page][id] = `${homes[0]}/#${id}`;
		else if (titles[id]) moved[page][id] = `${titles[id]}/`;
		else console.log(`left out: ${page}#${id}`);
	}
}
writeFileSync('docs/src/moved.json', JSON.stringify(moved, null, '\t') + '\n');
for (const [page, map] of Object.entries(moved)) console.log(page, Object.keys(map).length);
```

Run: `(cd docs && npm run build) && node <scratchpad>/moved.mjs <scratchpad>/old-ids.json`
Expected:

```
left out: omarchy#settings-1
settings-and-files 124
omarchy 15
editing-data 2
```

`omarchy#settings` is not in the map either: the look's Settings heading
has that id now. Both land on `omarchy/`, as the spec says.

- [ ] **Step 3: Check the map in the site check**

```diff
diff --git a/docs/scripts/check.mjs b/docs/scripts/check.mjs
index 35c7aff7..0abb3db0 100644
--- a/docs/scripts/check.mjs
+++ b/docs/scripts/check.mjs
@@ -64,6 +64,33 @@ for (const page of pages.filter((file) => file.endsWith('/index.html'))) {
 	if (!existsSync(join(dist, markdown))) fail(`${markdown} is not in the site`);
 }
 
+// A link to a heading of a page that was split goes on to the heading's new
+// page (src/moved.json, src/components/MovedAnchors.astro). Each id there has
+// left its old page, which carries the script, and is where the map says.
+const idsOf = (page) => {
+	const file = join(dist, page, 'index.html');
+	if (!existsSync(file)) return null;
+	return new Set([...readFileSync(file, 'utf8').matchAll(/\sid="([^"]+)"/g)].map(([, id]) => id));
+};
+const moved = JSON.parse(readFileSync(join(dist, '..', 'src', 'moved.json'), 'utf8'));
+for (const [old, map] of Object.entries(moved)) {
+	const still = idsOf(old);
+	if (!still) {
+		fail(`moved.json: ${old}/ is not in the site`);
+		continue;
+	}
+	if (!readFileSync(join(dist, old, 'index.html'), 'utf8').includes('location.replace(')) {
+		fail(`${old}/index.html: no script sends its moved headings on`);
+	}
+	for (const [id, to] of Object.entries(map)) {
+		const [page, heading] = to.split('/#');
+		const there = idsOf(page.replace(/\/$/, ''));
+		if (still.has(id)) fail(`moved.json: ${old}/#${id} is still on ${old}/`);
+		if (!there) fail(`moved.json: ${old}/#${id} goes to ${to}, which is not in the site`);
+		else if (heading && !there.has(heading)) fail(`moved.json: ${old}/#${id} goes to ${to}, which has no such id`);
+	}
+}
+
 // docs/ also holds the project's specs and plans. They are not the website.
 if (files.some((file) => file.startsWith('superpowers'))) fail('docs/superpowers was published');
 
```

Run: `(cd docs && npm run check)`
Expected: `check: 24 pages`.

- [ ] **Step 4: Break the check twice**

Copy `docs/src/moved.json` to `<scratchpad>/moved.keep.json`. In
`docs/src/moved.json`, change `"rows-per-page": "settings-window/#rows-per-page"`
to `"settings-window/#no-such-row"`, and add
`"settings": "omarchy-keys/#settings",` under `"omarchy"`.

Run: `(cd docs && node scripts/check.mjs)`
Expected: exit 1 with

```
check: moved.json: settings-and-files/#rows-per-page goes to settings-window/#no-such-row, which has no such id
check: moved.json: omarchy/#settings is still on omarchy/
```

Copy `<scratchpad>/moved.keep.json` back, and run the check again:
`check: 24 pages`.

- [ ] **Step 5: Follow old links**

Serve the site (How to look), then for each URL:

```bash
B=http://127.0.0.1:4329/tabletist
for u in "settings-and-files/#the-connections-file" "settings-and-files/#rows-per-page" "omarchy/#the-structure-view" "editing-data/#edit-a-duckdb-file" "settings-and-files/" "omarchy/#themes" "omarchy/#settings-1"; do
  printf '%s -> ' "$u"
  SCRATCH=<scratchpad> node <scratchpad>/cdp.mjs "$B/$u" 'location.pathname + location.hash + " top=" + Math.round(document.getElementById(location.hash.slice(1))?.getBoundingClientRect().top ?? -1)' 2500 | head -1
done
```

Expected:

```
settings-and-files/#the-connections-file -> "/tabletist/connections-file/ top=-1"
settings-and-files/#rows-per-page -> "/tabletist/settings-window/#rows-per-page top=224"
omarchy/#the-structure-view -> "/tabletist/omarchy-keys/#the-structure-view top=136"
editing-data/#edit-a-duckdb-file -> "/tabletist/editing-files/#edit-a-duckdb-file top=136"
settings-and-files/ -> "/tabletist/settings-and-files/ top=-1"
omarchy/#themes -> "/tabletist/omarchy/#themes top=136"
omarchy/#settings-1 -> "/tabletist/omarchy/#settings-1 top=-1"
```

`top=136` and `224` are the heading or row just under the header: the
page scrolled to it. A hash set after the page loaded goes on too:

Run: `SCRATCH=<scratchpad> node <scratchpad>/cdp.mjs "http://127.0.0.1:4329/tabletist/omarchy/" 'new Promise((r) => { location.hash = "the-picker"; setTimeout(() => r("stayed"), 1500); })' 2500 | head -1`
Expected: no `"stayed"` (the page went on to `omarchy-keys/`, so the
expression never returned).

- [ ] **Step 6: Commit**

```bash
git add docs/src/moved.json docs/src/components/MovedAnchors.astro docs/src/components/Footer.astro docs/scripts/check.mjs
git commit -m "Send old links to a moved heading on to its new page"
```

### Task 7: AGENTS.md

**Files:**
- Modify: `AGENTS.md`

- [ ] **Step 1: Name the new pages and the map**

```diff
diff --git a/AGENTS.md b/AGENTS.md
index 88db7d0b..e0cd6826 100644
--- a/AGENTS.md
+++ b/AGENTS.md
@@ -199,18 +199,24 @@ uses 24).
   without one. The keys are `BINDINGS` in
   `crates/tabletist-core/src/keymap.rs`: `keyboard-shortcuts.md` follows its
   macOS column, written for macOS and Windows together, `macos.md` writes
-  that column with Cmd, and `omarchy.md` writes the Omarchy column, the keys
-  of its dialogs too. `settings-and-files.md` follows
+  that column with Cmd, and `omarchy-keys.md` writes the Omarchy column, the
+  keys of its dialogs too. The settings pages (`settings-window.md`,
+  `settings-file.md`, `connections-file.md`, `files-and-command-line.md`
+  and `administrator-policy.md`) follow
   `crates/tabletist-core/src/settings.rs` and
-  `crates/tabletist-core/src/paths.rs`, and a test reads its
-  connections file example.
+  `crates/tabletist-core/src/paths.rs`, and a test reads
+  `connections-file.md`'s example.
 - The site is served under `/tabletist`. Link to a page with
   `/tabletist/name/`, never with a bare `/name/`; the build fails on a link
   to a page or heading that does not exist. A heading's text is its anchor,
   and the README and the app link to some (`/download/#install-it-the-release-archive`),
   so renaming one breaks those links. A new page goes into the sidebar in
   `docs/src/sidebar.mjs`; `llms.txt` and `llms-full.txt` list only the
-  pages there.
+  pages there. When a page is split, links to its old headings keep
+  working: `docs/src/moved.json` names, for each id the old page lost, the
+  page and heading where it is now, `MovedAnchors.astro` sends a link
+  there, and `npm run check` fails on an entry that does not land. Read
+  the old page's ids from its built HTML before the split.
 - The icon and the screenshots stay in `assets/`: `docs/scripts/repo-assets.mjs`
   copies the icon and every picture in `assets/screenshots/` into the site
   at build time. Do not copy them into `docs/`. A page shows one as
```

- [ ] **Step 2: Commit**

```bash
git add AGENTS.md
git commit -m "Describe the split pages and the moved-heading map in AGENTS.md"
```

### Task 8: Look, then the pull request

- [ ] **Step 1: Look**

As How to look says, at 1440 and 390 wide, light and dark: the index
page `settings-and-files/`, `omarchy/`, `omarchy-keys/`,
`files-and-command-line/` and `editing-files/`. Check the sidebar's five
groups and that each new page opens with its paragraph. The pictures stay
in the scratchpad.

- [ ] **Step 2: Wait for #422, then rebase**

`gh pr view 422 --json state` says `MERGED`. Then `git fetch origin main`
and `git rebase origin/main`; #422's commits drop out. Run
`(cd docs && npm ci && npm run check)` and the Task 2 Step 5 cargo
command again.

- [ ] **Step 3: Push and open the pull request**

Write `<scratchpad>/pr-body.md` first: what changes for a reader (the
pages, the sidebar, old links), the departures above as a list, how it
was checked (Tasks 2 to 8, on Linux; the Rust test runs on every system in
CI), and that the spec and plan are in `docs/superpowers/`.

```bash
git push -u origin HEAD
gh pr create --base main --title "Split the website's long pages and regroup its sidebar" --body-file <scratchpad>/pr-body.md
```
