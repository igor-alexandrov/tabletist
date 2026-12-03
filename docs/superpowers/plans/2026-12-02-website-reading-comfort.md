# The website's reading comfort: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the Starlight site easier to read, as
`docs/superpowers/specs/2026-12-02-website-reading-comfort-design.md`
designs it: option tables drawn as a list, keys in key tables drawn as
keycaps, dark copies of the macOS screenshots and a larger view on a
click, caution and note boxes, an opening paragraph on six pages,
sentence-case titles, and a tighter home page.

**Architecture:** Two transforms of Astro's Markdown processor, Sätteri,
change the built HTML and leave the page source plain Markdown:
`docs/src/markdown/tables.mjs` reads each table's header row and marks
option tables and key columns, and `docs/src/markdown/shots.mjs` writes a
dark copy after each screenshot link that has one. `keys.mjs` splits a
key cell's text into keys and words, with `node:test` tests.
`integration.mjs` registers both transforms, and `tabletist.css` draws
what they mark. `ShotZoom.astro`, in the footer override, opens a
screenshot in a `<dialog>`. The rest is page text, the home page's CSS,
AGENTS.md and the pictures.

**Tech stack:** Astro 7.3.6, Starlight 0.43.2, starlight-links-validator
0.27.1, github-slugger 2.0.0, `node --test`. Cargo is `~/.cargo/bin/cargo`;
set `CARGO_TARGET_DIR` to the worktree's `target/`. The pictures need
ImageMagick 7 (`magick`).

**Base:** `claude/docs-reading-comfort`, which is pull request #419's
branch plus the spec and this plan. Once #419 merges, rebase it onto
`main` before the pull request (Task 8). Before Task 1, `git status
--short` prints nothing: the draft this plan was written from is not in
the tree.

**Where commands run:** every Run line starts at the repository's root.
Lines for the site say `(cd docs && ...)`, so the shell's directory never
changes. `<scratchpad>` is a folder outside the repository for files that
are not committed.

**How to look:** there is no display. Serve the built site with
`(cd docs && npm run build && npx astro preview --background --port 4329 --host 127.0.0.1)`
(it prints its address, the next free port if 4329 is taken; `(cd docs &&
npx astro preview stop)` stops it), and take pictures of it with headless
Chromium into `<scratchpad>/look/`:

```bash
mkdir -p <scratchpad>/look
shot() { chromium --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 --window-size=$2,$3 --virtual-time-budget=4000 ${4:+--force-dark-mode} ${4:+--blink-settings=preferredColorScheme=0} --screenshot=<scratchpad>/look/$1.png "http://127.0.0.1:4329/tabletist/$5" 2>/dev/null; }
shot settings 1440 2400 "" settings-and-files/
shot settings-dark-phone 390 2400 dark settings-and-files/
```

The arguments are the picture's name, the width, the height, `dark` or
`""`, and the page. Open the PNGs with the Read tool. These looks are by
eye only: none becomes a test, and the pictures stay in the scratchpad.

What a picture cannot show (which elements are displayed, where the focus
is) is read from the page with `<scratchpad>/cdp.mjs`, which loads a page
in headless Chromium, waits, and prints what a JavaScript expression
returns. `WIDTH` sets the window's width (800 if unset), `SCRATCH` the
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
(`npm run check`, both break tests in Task 2, the zoom dialog driven in a
headless Chromium, light, dark and phone width by eye). The file contents
below are that tree's, and replaying this plan's blocks on a fresh copy of
the base gives the same tree, `package-lock.json` included.

---

## Where the plan departs from the spec (each needs a yes)

1. **Sätteri transforms, not rehype plugins.** The spec names
   `docs/src/plugins/rehype-tables.mjs` and `rehype-shots.mjs`. Astro 7
   renders Markdown with Sätteri, which takes its own plugins (an object
   with an `element` visitor) and runs no rehype plugin. They are
   `docs/src/markdown/tables.mjs` and `shots.mjs`, registered by a small
   integration that puts them first, so that starlight-links-validator
   sees the option rows' anchors.
2. **Two additions to the site's packages.** `github-slugger` 2.0.0, which
   Starlight already brings in (the lock file gains one line), makes the
   rows' anchors the way headings get theirs. `npm test` runs the key
   splitter's tests with Node's own runner and is the first part of
   `npm run check`, so the Docs workflow runs it.
3. **The light pictures are rendered again too.** The app has changed
   since the committed ones (the sidebar has no Recent section, rows have
   Export and Copy buttons, Settings has the Editor, Keyboard and Updates
   panes), so a dark copy from today's scenes would not match its light
   one. All 13 macOS pictures the pages use get a new light and dark
   rendering: 14 changed (`macos-table-dark.webp` exists and changes)
   and 12 new. Igor sees all 26 before any is pushed (Task 7).
4. **Keys the spec did not list.** The pages also write `Return`,
   `Forward Delete`, `Page Up`, `Page Down`, `PgUp`, `PgDn` and `Super`,
   so those are named keys too. A combination starts with a named key, a
   digit, `[`, `]` or `?`, never with a lone letter, so "a row" stays
   words. A code span that starts with `:` (`:w`) stays code: it is a
   command, not keys. Any other code span is keys: a vim sequence such
   as `gg`, `]e` or `dd` is one cap, and `j k` two, though the spec's
   rule (a single character or a named key) would leave `gg` as text.
5. **The option list keeps its table roles.** Drawn with `display:
   block` and `flex`, a table stops being one to WebKit's screen reader,
   and its hidden header row would be read as loose text. So an option
   table's parts get `role="table"`, `"rowgroup"`, `"row"`,
   `"columnheader"` and `"cell"`.
6. **The home page's cards are four to six lines at 1440px, not two or
   three.** Three across, each card is 262px wide. The text is cut (from
   about 250 characters to 120 to 180) and keeps every claim and link;
   two or three lines would mean about 90 characters a card, which drops
   facts such as the Fast card's "on PostgreSQL, MySQL and MariaDB" and
   "usually". At 1000px, two across, they are three or four lines.
7. **The macOS page's second table picture shows the other appearance.**
   It showed the dark window under "The same window in the dark
   appearance"; with every picture following the reader's mode, dark mode
   would show the same dark picture twice. It now shows the dark window in
   light mode and the light one, "The same window in the light
   appearance", in dark mode. Its links carry Starlight's classes in the
   page source, so the dark-copy transform leaves them alone.
8. **Five asides.** The spec asks for each passage by page and line
   (lines in the finished pages, after Task 5). The wording inside each is
   unchanged.

   | Page | Lines | Box | Passage |
   | --- | --- | --- | --- |
   | `editing-data.md` | 6-10 | note | "Editing needs a writable connection..." |
   | `editing-data.md` | 314-326 | caution | "While changes are pending..." |
   | `editing-data.md` | 489-493 | note | "Rows cannot be deleted on a read-only connection..." |
   | `connections.md` | 511-517 | caution | "An Amazon Aurora MySQL reader..." |
   | `settings-and-files.md` | 86-90 | caution | "On macOS and Windows the Editor pane's **Clear history**..." |

   Three more were weighed and stay plain paragraphs, as they are neither
   a loss of work or a write where it should not be, nor something needed
   before a task: `agents.md` "Agents are told the names in the list...",
   `editing-data.md` "The SQL editor reads a Files connection..." and
   `settings-and-files.md` "Tabletist reads the file strictly...".

---

## File map

- Create `docs/src/markdown/keys.mjs`, `keys.test.mjs`: a key cell's text
  as keys and words, and its tests.
- Create `docs/src/markdown/tables.mjs`: option tables and key columns,
  found by their header row.
- Create `docs/src/markdown/shots.mjs`: a screenshot's dark copy after it.
- Create `docs/src/markdown/integration.mjs`: registers the transforms.
- Create `docs/src/components/ShotZoom.astro`: the larger view.
- Modify `docs/package.json`, `docs/package-lock.json`: `npm test`, the
  slugger.
- Modify `docs/astro.config.mjs`: adds the integration.
- Modify `docs/scripts/check.mjs`: fails on two elements with one id.
- Modify `docs/src/components/Footer.astro`: puts `ShotZoom` on each page.
- Modify `docs/src/styles/tabletist.css`: the option list, the keycaps,
  the larger view, the home page.
- Modify `docs/src/content/docs/index.mdx` and 13 pages in
  `docs/src/content/docs/`: card texts, titles, links, openings, asides,
  the macOS page's second picture.
- Modify `AGENTS.md`: the Website section.
- Modify 14 and create 12 pictures in `assets/screenshots/`.

---

### Task 1: A key cell's text as keys and words

**Files:**
- Create: `docs/src/markdown/keys.test.mjs`, `docs/src/markdown/keys.mjs`
- Modify: `docs/package.json`

- [ ] **Step 1: Add `npm test`, and run it first in `npm run check`**

```diff
--- a/docs/package.json
+++ b/docs/package.json
@@ -6,7 +6,8 @@
     "assets": "node scripts/repo-assets.mjs",
     "dev": "npm run assets && astro dev",
     "build": "npm run assets && astro build",
-    "check": "npm run build && node scripts/check.mjs",
+    "check": "npm test && npm run build && node scripts/check.mjs",
+    "test": "node --test src/markdown/*.test.mjs",
     "preview": "astro preview"
   },
   "dependencies": {
```

The glob is not quoted: npm runs scripts with `cmd.exe` on Windows, which
would keep the quotes. Node expands it itself.

- [ ] **Step 2: Write the failing tests**

Write `docs/src/markdown/keys.test.mjs`:

```js
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { splitCode, splitKeys } from './keys.mjs';

// What a cell reads as: [Ctrl+P] for a combination, the rest as it is.
const show = (parts) =>
	parts.map((part) => (part.keys ? `[${part.keys.join('+')}]` : part.code ? `\`${part.code}\`` : part.text)).join('');

test('combinations are keys joined by +', () => {
	assert.equal(show(splitKeys('Ctrl+Shift+C')), '[Ctrl+Shift+C]');
	assert.equal(show(splitKeys('Cmd/Ctrl+Backspace')), '[Cmd/Ctrl+Backspace]');
	assert.equal(show(splitKeys('Mod+Shift+Return')), '[Mod+Shift+Return]');
	assert.deepEqual(splitKeys('Mod+Shift+Return'), [{ keys: ['Mod', 'Shift', 'Return'] }]);
});

test('the last key can be a punctuation mark', () => {
	assert.equal(show(splitKeys("Cmd+'")), "[Cmd+']");
	assert.equal(show(splitKeys('Cmd+,')), '[Cmd+,]');
	assert.equal(show(splitKeys('Cmd+=, Cmd+-, Cmd+0')), '[Cmd+=], [Cmd+-], [Cmd+0]');
	assert.deepEqual(splitKeys('Cmd+-'), [{ keys: ['Cmd', '-'] }]);
	assert.equal(show(splitKeys('Ctrl+[')), '[Ctrl+[]');
	// Smart punctuation curls a quote key: the cap shows it straight.
	assert.deepEqual(splitKeys('Cmd/Ctrl+\u2019'), [{ keys: ['Cmd/Ctrl', "'"] }]);
});

test('lists, ranges and words between keys', () => {
	assert.equal(show(splitKeys('Ctrl+Shift+1 to 9, Ctrl+Tab')), '[Ctrl+Shift+1] to [9], [Ctrl+Tab]');
	assert.equal(show(splitKeys('Ctrl+Cmd+1, 2, 3')), '[Ctrl+Cmd+1], [2], [3]');
	assert.equal(show(splitKeys('Cmd+Shift+[ and ]')), '[Cmd+Shift+[] and []]');
	assert.equal(show(splitKeys('Mod+Alt+Left and Right')), '[Mod+Alt+Left] and [Right]');
	assert.equal(show(splitKeys('Enter, or Tab to move on')), '[Enter], or [Tab] to move on');
	assert.equal(show(splitKeys('Arrows, Page Up, Page Down, Home, End')), 'Arrows, [Page Up], [Page Down], [Home], [End]');
	assert.equal(show(splitKeys('Backspace, Forward Delete')), '[Backspace], [Forward Delete]');
	assert.equal(show(splitKeys('?')), '[?]');
	assert.equal(show(splitKeys('F6, Shift+F6')), '[F6], [Shift+F6]');
});

test('words that only look like keys stay words', () => {
	assert.equal(show(splitKeys('Right-click')), 'Right-click');
	assert.equal(show(splitKeys('Shift+arrows, Shift-click, drag')), '[Shift]+arrows, Shift-click, drag');
	assert.equal(show(splitKeys("Click a row's number")), "Click a row's number");
	assert.equal(show(splitKeys("vim's keys")), "vim's keys");
	assert.equal(show(splitKeys('Up, Down (')), '[Up], [Down] (');
	assert.equal(show(splitKeys(' too in the Omarchy look)')), ' too in the Omarchy look)');
	assert.equal(
		show(splitKeys('Type the letter its name begins with (not in the Omarchy look, where letters are keys)')),
		'Type the letter its name begins with (not in the Omarchy look, where letters are keys)',
	);
});

test('code spans: commands stay code, the rest are keys', () => {
	assert.equal(show(splitCode(':w')), '`:w`');
	assert.equal(show(splitCode(':w ~/Downloads/reviews.csv')), '`:w ~/Downloads/reviews.csv`');
	assert.equal(show(splitCode('Ctrl+P')), '[Ctrl+P]');
	assert.equal(show(splitCode('gg')), '[gg]');
	assert.equal(show(splitCode(']e')), '[]e]');
	assert.equal(show(splitCode('1')), '[1]');
	assert.equal(show(splitCode('j k')), '[j] [k]');
	assert.equal(show(splitCode('Esc')), '[Esc]');
});
```

The cases come from the 277 distinct key cells of the pages: every shape
of cell is here once.

- [ ] **Step 3: Run them to see them fail**

Run: `(cd docs && npm test)`
Expected: `Error [ERR_MODULE_NOT_FOUND]: Cannot find module
'.../docs/src/markdown/keys.mjs'`, then `ℹ tests 1` and `ℹ fail 1`.

- [ ] **Step 4: Write the splitter**

`STRAIGHT` holds escapes such as `\u2018`. The Write and Edit tools turn
a `\u` escape in their text into the raw character, so double each of
those backslashes, or the file holds curly quotes instead of escapes.

Write `docs/src/markdown/keys.mjs`:

```js
// Splits the text of a key table's cell into keys and words, so the keys can
// be drawn as keycaps. "Ctrl+Shift+C" is one combination of three keys;
// "to", "arrows" and "or click it" are words.

const NAMED = [
	'Cmd/Ctrl',
	'Cmd',
	'Ctrl',
	'Alt',
	'Option',
	'Shift',
	'Mod',
	'Super',
	'Enter',
	'Return',
	'Esc',
	'Tab',
	'Space',
	'Backspace',
	'Forward Delete',
	'Delete',
	'Home',
	'End',
	'Page Up',
	'Page Down',
	'PgUp',
	'PgDn',
	'Up',
	'Down',
	'Left',
	'Right',
	'F1[0-2]',
	'F[1-9]',
];

// A named key, or any one character that is not a space.
const KEY = `(?:${NAMED.join('|')}|\\S)`;
// A combination starts with a named key, a digit, a bracket or a question
// mark ("1 to 9", "[ and ]", "?"), never inside a word ("Right-click",
// "Shift-click") and never a letter on its own ("a row").
const START = `(?:${NAMED.join('|')}|[\\p{N}\\[\\]?])`;
const COMBO = new RegExp(`(?<![\\p{L}\\p{N}-])${START}(?:\\+${KEY})*(?![\\p{L}\\p{N}-])`, 'gu');

/**
 * The parts of a cell's plain text: `{ keys: ['Ctrl', 'P'] }` for a
 * combination, `{ text: ', ' }` for what sits between.
 */
export function splitKeys(text) {
	const parts = [];
	let last = 0;
	for (const match of text.matchAll(COMBO)) {
		if (match.index > last) parts.push({ text: text.slice(last, match.index) });
		parts.push({ keys: keysOf(match[0]) });
		last = match.index + match[0].length;
	}
	if (last < text.length) parts.push({ text: text.slice(last) });
	return parts;
}

// Smart punctuation curls the quote keys before the cell gets here.
const STRAIGHT = { '\u2018': "'", '\u2019': "'", '\u201C': '"', '\u201D': '"' };
const straighten = (key) => key.replace(/[\u2018\u2019\u201C\u201D]/g, (mark) => STRAIGHT[mark]);

/** "Ctrl++" is Ctrl and +, "Cmd+-" is Cmd and -. */
function keysOf(combo) {
	const keys = [];
	let rest = combo;
	while (rest.length > 0) {
		const plus = rest.indexOf('+', 1);
		if (plus === -1) {
			keys.push(rest);
			break;
		}
		keys.push(rest.slice(0, plus));
		rest = rest.slice(plus + 1);
	}
	return keys.map(straighten);
}

/**
 * The parts of a code span in a key cell. A command (`:w`) stays code. Any
 * other span is keys: a combination (`Ctrl+P`) as its keys, and a vim
 * sequence (`gg`, `]e`) as one key each, split at spaces (`j` `k`).
 */
export function splitCode(text) {
	if (text.startsWith(':')) return [{ code: text }];
	const parts = [];
	for (const [index, word] of text.split(' ').entries()) {
		if (index > 0) parts.push({ text: ' ' });
		const combo = splitKeys(word);
		if (combo.length === 1 && combo[0].keys && combo[0].keys.length > 1) parts.push(combo[0]);
		else parts.push({ keys: [word] });
	}
	return parts;
}
```

- [ ] **Step 5: Run them to see them pass**

Run: `(cd docs && npm test)`
Expected: five `✔` lines, `ℹ pass 5`, `ℹ fail 0`.

- [ ] **Step 6: Commit**

```bash
git add docs/package.json docs/src/markdown/keys.mjs docs/src/markdown/keys.test.mjs
git commit -m "Split a key table's cells into keys and words"
```

### Task 2: Option tables as a list, keys as keycaps

**Files:**
- Create: `docs/src/markdown/tables.mjs`, `docs/src/markdown/integration.mjs`
- Modify: `docs/package.json`, `docs/package-lock.json`, `docs/astro.config.mjs`, `docs/scripts/check.mjs`, `docs/src/styles/tabletist.css`

- [ ] **Step 1: Add the slugger**

Run: `(cd docs && npm install --save-exact --before=2026-12-02T06:00:00Z github-slugger@2.0.0)`
Expected: `up to date` or `changed 1 package`; `git diff --stat docs`
shows `package.json` with one more line and `package-lock.json` with one
(Starlight already depends on it).

- [ ] **Step 2: Write `docs/src/markdown/tables.mjs`**

```js
// Draws two kinds of table by their header row, so the pages stay plain
// Markdown tables:
//
// - An option table (Option, Choices, Default) gets the class "options",
//   which tabletist.css draws as a list, a link anchor on each row named after
//   the option ("Rows per page" is #rows-per-page), and its last header on
//   each last cell, as the label the list writes before the default.
// - A key column (Keys, Press) has its keys drawn as keycaps.

import GithubSlugger from 'github-slugger';
import { splitCode, splitKeys } from './keys.mjs';

const OPTION_HEADERS = [
	['Option', 'Key', 'Menu'],
	['Choices', 'Values'],
	['Default', 'Without it'],
];
const KEY_HEADERS = ['Keys', 'Press'];

const isElement = (node, tag) => node.type === 'element' && (tag === undefined || node.tagName === tag);
const textOf = (node) => (node.type === 'text' ? node.value : (node.children ?? []).map(textOf).join(''));
const childrenOf = (node, tag) => (node?.children ?? []).filter((child) => isElement(child, tag));
const cellsOf = (row) => row.children.filter((child) => isElement(child, 'th') || isElement(child, 'td'));

/** A plain copy of a node, which the visitor's read-only nodes are not. */
function copy(node) {
	const { position, ...rest } = node;
	return {
		...rest,
		...(node.properties ? { properties: { ...node.properties } } : {}),
		...(node.children ? { children: node.children.map(copy) } : {}),
	};
}

const element = (tagName, properties, children) => ({ type: 'element', tagName, properties, children });
const text = (value) => ({ type: 'text', value });

/** One combination: <kbd><kbd>Ctrl</kbd>+<kbd>P</kbd></kbd>, as HTML writes one. */
function keycaps(keys) {
	const children = keys.flatMap((key, index) => [
		...(index > 0 ? [text('+')] : []),
		element('kbd', {}, [text(key)]),
	]);
	return element('kbd', {}, children);
}

function partsToNodes(parts) {
	return parts.map((part) =>
		part.keys ? keycaps(part.keys) : part.code !== undefined ? element('code', {}, [text(part.code)]) : text(part.text),
	);
}

/** A key cell's children, with its keys as keycaps. */
function keyCell(cell) {
	const children = cell.children.flatMap((child) => {
		if (child.type === 'text') return partsToNodes(splitKeys(child.value));
		if (isElement(child, 'code')) return partsToNodes(splitCode(textOf(child)));
		return [copy(child)];
	});
	return { ...copy(cell), children };
}

// A table drawn with display: block or flex is no longer a table to some
// screen readers (WebKit's), so the option list says what each part is.
const ROLES = { table: 'table', thead: 'rowgroup', tbody: 'rowgroup', tr: 'row', th: 'columnheader', td: 'cell' };

function markRoles(node) {
	if (node.type !== 'element') return;
	if (ROLES[node.tagName]) node.properties.role = ROLES[node.tagName];
	for (const child of node.children ?? []) markRoles(child);
}

export function tablesPlugin() {
	// One per page, so two rows of one name get distinct anchors.
	const slugger = new GithubSlugger();
	return {
		name: 'tabletist-tables',
		element: {
			filter: ['table'],
			visit(table) {
				const head = childrenOf(childrenOf(table, 'thead')[0], 'tr')[0];
				if (!head) return;
				const headers = cellsOf(head).map((cell) => textOf(cell).trim());
				const options =
					headers.length === OPTION_HEADERS.length &&
					headers.every((header, index) => OPTION_HEADERS[index].includes(header));
				const keyColumns = headers.flatMap((header, index) => (KEY_HEADERS.includes(header) ? [index] : []));
				if (!options && keyColumns.length === 0) return;

				const result = copy(table);
				if (options) {
					result.properties.className = [...(result.properties.className ?? []), 'options'];
					markRoles(result);
				}
				const body = childrenOf(result, 'tbody')[0];
				for (const row of childrenOf(body, 'tr')) {
					const cells = cellsOf(row);
					if (options) {
						// A dotted key's dots as dashes: data.page_size is #data-page_size.
						const id = slugger.slug(textOf(cells[0]).trim().replaceAll('.', '-'));
						if (id) row.properties.id = id;
						cells[2].properties.dataLabel = headers[2];
					}
					for (const column of keyColumns) {
						if (!cells[column]) continue;
						const index = row.children.indexOf(cells[column]);
						row.children[index] = keyCell(cells[column]);
					}
				}
				return result;
			},
		},
	};
}
```

A Sätteri visitor gets read-only nodes, so `copy` makes the table
writable, and the visitor returns the copy to replace it. `markRoles` is
departure 5.

- [ ] **Step 3: Register it**

Write `docs/src/markdown/integration.mjs`:

```js
// Adds the site's own Markdown transforms to Astro's Markdown processor,
// Sätteri, the way Starlight adds its asides and heading links.

import { tablesPlugin } from './tables.mjs';

export function tabletistMarkdown() {
	return {
		name: 'tabletist-markdown',
		hooks: {
			'astro:config:setup': ({ config }) => {
				const plugins = config.markdown?.processor?.options?.hastPlugins;
				if (!Array.isArray(plugins)) {
					throw new Error('tabletist-markdown: the Markdown processor is not Sätteri, which these transforms are written for');
				}
				// First, so that starlight-links-validator, which Starlight registers
				// earlier, sees the option rows' anchors.
				plugins.unshift(tablesPlugin);
			},
		},
	};
}
```

Then add it to `docs/astro.config.mjs`, after Starlight:

```diff
diff --git a/docs/astro.config.mjs b/docs/astro.config.mjs
index abc1969f..f6e900a1 100644
--- a/docs/astro.config.mjs
+++ b/docs/astro.config.mjs
@@ -2,6 +2,7 @@
 import { defineConfig } from 'astro/config';
 import starlight from '@astrojs/starlight';
 import starlightLinksValidator from 'starlight-links-validator';
+import { tabletistMarkdown } from './src/markdown/integration.mjs';
 import { sidebar } from './src/sidebar.mjs';
 
 // The site is served under /tabletist. Pages live flat in src/content/docs, so
@@ -53,5 +54,7 @@ export default defineConfig({
 			// Fails the build on a link to a page or a heading that does not exist.
 			plugins: [starlightLinksValidator()],
 		}),
+		// The site's own Markdown transforms: src/markdown/.
+		tabletistMarkdown(),
 	],
 });
```

`unshift`, not `push`: starlight-links-validator registers its own
transform earlier and collects each page's ids there. Put after it, the
option rows' ids are not collected and a link to `#rows-per-page` fails
the build as an invalid hash.

- [ ] **Step 4: Fail on two elements with one id**

```diff
diff --git a/docs/scripts/check.mjs b/docs/scripts/check.mjs
index bdbd249a..35c7aff7 100644
--- a/docs/scripts/check.mjs
+++ b/docs/scripts/check.mjs
@@ -43,6 +43,12 @@ for (const page of pages) {
 	for (const [image] of html.matchAll(/<img\b[^>]*>/g)) {
 		if (!/\salt="/.test(image)) fail(`${page}: a picture without alt text: ${image.slice(0, 100)}`);
 	}
+	// Two elements with one id make a link to it land on the first: the
+	// option rows' anchors (src/markdown/tables.mjs) sit beside the headings'.
+	const ids = [...html.matchAll(/\sid="([^"]+)"/g)].map(([, id]) => id);
+	for (const id of new Set(ids.filter((id, index) => ids.indexOf(id) !== index))) {
+		fail(`${page}: two elements have the id ${id}`);
+	}
 	// A link that leaves /tabletist would be a broken page on igor.works.
 	for (const [, path] of html.matchAll(/(?:href|src)="(\/(?!tabletist\/|\/)[^"]*)/g)) {
 		fail(`${page}: ${path} is not under /tabletist`);
```

- [ ] **Step 5: Draw them**

Append to `docs/src/styles/tabletist.css`, after a blank line:

```css
/* An option table (src/markdown/tables.mjs) as a list: each option's name
   and its default on one line, what it does below, full width. */
.sl-markdown-content table.options {
	display: block;
}
.sl-markdown-content table.options thead {
	position: absolute;
	width: 1px;
	height: 1px;
	overflow: hidden;
	clip-path: inset(50%);
	white-space: nowrap;
}
.sl-markdown-content table.options tbody {
	display: block;
}
.sl-markdown-content table.options :is(tbody, tr, td) {
	/* Starlight spaces each element after another; the list has its own. */
	margin-top: 0;
}
.sl-markdown-content table.options tr {
	display: flex;
	flex-wrap: wrap;
	align-items: baseline;
	column-gap: 1rem;
	padding-block: 0.875rem;
	border-bottom: 1px solid var(--sl-color-gray-5);
	scroll-margin-top: calc(var(--sl-nav-height) + 1.5rem);
}
.sl-markdown-content table.options tr:target {
	background: var(--sl-color-accent-low);
}
.sl-markdown-content table.options td {
	display: block;
	padding: 0;
	border: 0;
}
.sl-markdown-content table.options td:nth-child(1) {
	order: 1;
	color: var(--sl-color-white);
	font-weight: 600;
}
.sl-markdown-content table.options td:nth-child(3) {
	order: 2;
	margin-inline-start: auto;
	color: var(--sl-color-gray-2);
	font-size: var(--sl-text-sm);
}
.sl-markdown-content table.options td:nth-child(3)::before {
	content: attr(data-label) ': ';
	color: var(--sl-color-gray-3);
}
.sl-markdown-content table.options td:nth-child(2) {
	order: 3;
	flex-basis: 100%;
	padding-top: 0.25rem;
}

/* Keys in a key table (src/markdown/tables.mjs): a cap for each key. */
.sl-markdown-content kbd > kbd {
	display: inline-block;
	/* Starlight spaces each element after another, the second key too. */
	margin: 0;
	min-width: 1.75em;
	padding: 0 0.4em;
	font-family: var(--__sl-font-mono);
	font-size: 0.85em;
	line-height: 1.6;
	text-align: center;
	color: var(--sl-color-white);
	background: var(--sl-color-gray-6);
	border: 1px solid var(--sl-color-gray-5);
	border-bottom-width: 2px;
	border-radius: 4px;
}
.sl-markdown-content kbd:has(> kbd) {
	font-family: inherit;
	font-size: inherit;
	color: var(--sl-color-gray-3);
	white-space: nowrap;
}
```

Starlight puts a top margin on each element that follows another
(`.sl-markdown-content :not(...) + :not(...)`). Without the two
`margin-top: 0` and `margin: 0` rules each option row gets a gap above
it, and the second key of a combination sits 12px lower than the first,
which makes those rows taller than single keys.

- [ ] **Step 6: Check**

Run: `(cd docs && npm run check)`
Expected: `ℹ pass 5`, the build's `All internal links are valid.` and
`check: 17 pages`.

Run: `grep -o 'class="options"' docs/dist/settings-and-files/index.html | wc -l; grep -o '<tr role="row" id="' docs/dist/settings-and-files/index.html | wc -l; grep -o '<tr role="row" id="' docs/dist/sql-editor/index.html | wc -l`
Expected: `9`, `116` and `2` (the SQL editor's one option table).

Run: `grep -o '<kbd><kbd>' docs/dist/keyboard-shortcuts/index.html | wc -l; grep -o '<kbd><kbd>Cmd/Ctrl</kbd>+<kbd>[^<]*</kbd></kbd>' docs/dist/editing-data/index.html | head -2`
Expected: `144`, then `<kbd><kbd>Cmd/Ctrl</kbd>+<kbd>Backspace</kbd></kbd>`
and `<kbd><kbd>Cmd/Ctrl</kbd>+<kbd>'</kbd></kbd>` (a straight quote:
smart punctuation curls it before the transform, which straightens it).

- [ ] **Step 7: Break both checks once**

Each run changes one page and puts it back.

```bash
cp docs/src/content/docs/settings-and-files.md <scratchpad>/sf.md
printf '\n## Rows per page\n\nA clash.\n' >> docs/src/content/docs/settings-and-files.md
(cd docs && npm run build >/dev/null 2>&1; node scripts/check.mjs)
cp <scratchpad>/sf.md docs/src/content/docs/settings-and-files.md
```

Expected: `check: settings-and-files/index.html: two elements have the id
rows-per-page`.

The validator must see the rows' anchors (the reason for `unshift`), and
still catch one that is not there:

```bash
printf '\nSee [the row](/tabletist/settings-and-files/#rows-per-page).\n' >> docs/src/content/docs/settings-and-files.md
(cd docs && npm run build 2>&1 | grep -E 'All internal links are valid|invalid hash')
cp <scratchpad>/sf.md docs/src/content/docs/settings-and-files.md
printf '\nSee [nothing](/tabletist/settings-and-files/#no-such-option).\n' >> docs/src/content/docs/settings-and-files.md
(cd docs && npm run build 2>&1 | grep -E 'All internal links are valid|invalid hash')
cp <scratchpad>/sf.md docs/src/content/docs/settings-and-files.md
```

Expected: `All internal links are valid.` from the first build, `invalid
hash` from the second. Then `git status --short docs/src/content` prints
nothing.

- [ ] **Step 8: Look at it**

As "How to look" says at the top, serve the site and take
`settings-and-files/` at 1440 and 390 wide, light and dark, and
`settings-and-files/#rows-per-page`, `keyboard-shortcuts/` and `omarchy/`
at 1440 in both. In `settings-and-files/`: each option is its name in bold with `Default: ...` on the right of
the same line, the text full width below, a line between options, no
header row. `/tabletist/settings-and-files/#rows-per-page` scrolls that
row under the header and tints it. `/tabletist/keyboard-shortcuts/` and
`/tabletist/omarchy/`: each key a cap, `+` between the caps of a
combination, words like `to` and `arrows` plain, every row of one table
the same height.

- [ ] **Step 9: Commit**

```bash
git add docs/package.json docs/package-lock.json docs/astro.config.mjs docs/scripts/check.mjs docs/src/markdown/tables.mjs docs/src/markdown/integration.mjs docs/src/styles/tabletist.css
git commit -m "Draw option tables as a list and keys as keycaps"
```

### Task 3: Dark copies of screenshots, and a larger view

**Files:**
- Create: `docs/src/markdown/shots.mjs`, `docs/src/components/ShotZoom.astro`
- Modify: `docs/src/markdown/integration.mjs`, `docs/src/components/Footer.astro`, `docs/src/styles/tabletist.css`

- [ ] **Step 1: Write `docs/src/markdown/shots.mjs`**

```js
// Shows a screenshot's dark copy in dark mode. A page names one picture,
// <a class="shot" href="/tabletist/assets/images/macos-filter.webp"><img ...></a>;
// where assets/screenshots/ also holds macos-filter-dark.webp, this writes a
// second link with the dark copy after it. The light one gets "dark:sl-hidden"
// and the dark one "light:sl-hidden", Starlight's classes for one theme only.
//
// A Markdown page hands the link over as three pieces of raw HTML in a
// paragraph; an MDX page (the home page) as JSX elements.

import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SCREENSHOTS = join(dirname(fileURLToPath(import.meta.url)), '../../../assets/screenshots');
const LINK = /^<a class="shot" href="\/tabletist\/assets\/images\/([\w-]+)\.webp">$/;

/** The picture's name when it has a dark copy, else undefined. */
function darkName(name) {
	return !name.endsWith('-dark') && existsSync(join(SCREENSHOTS, `${name}-dark.webp`)) ? `${name}-dark` : undefined;
}

const darken = (value, name, dark) => value.replaceAll(`/${name}.webp"`, `/${dark}.webp"`);

/** The paragraph a Markdown page puts a link in: three raw pieces, maybe with line ends. */
function markdownShot(paragraph) {
	const pieces = paragraph.children.filter((child) => !(child.type === 'text' && child.value.trim() === ''));
	if (pieces.length !== 3 || pieces.some((piece) => piece.type !== 'raw')) return;
	const match = LINK.exec(pieces[0].value);
	if (!match || pieces[2].value !== '</a>') return;
	const dark = darkName(match[1]);
	if (!dark) return;
	const raw = (value) => ({ type: 'raw', value });
	const light = [
		raw(pieces[0].value.replace('class="shot"', 'class="shot dark:sl-hidden"')),
		raw(pieces[1].value),
		raw('</a>'),
	];
	const night = [
		raw(darken(pieces[0].value, match[1], dark).replace('class="shot"', 'class="shot light:sl-hidden"')),
		raw(darken(pieces[1].value, match[1], dark)),
		raw('</a>'),
	];
	return { type: 'element', tagName: 'p', properties: {}, children: [...light, ...night] };
}

const attribute = (node, name) => node.attributes.find((item) => item.name === name)?.value;

/** A JSX copy of the link with its class and picture changed. */
function jsxShot(node, className, rename) {
	const attributes = node.attributes.map((item) => {
		if (item.name === 'class') return { ...item, value: className };
		if (item.name === 'href' || item.name === 'src') return { ...item, value: rename(item.value) };
		return { ...item };
	});
	const { position, ...rest } = node;
	return { ...rest, attributes, children: node.children.map((child) => jsxShot(child, undefined, rename)) };
}

export function shotsPlugin() {
	return {
		name: 'tabletist-shots',
		element: {
			filter: ['p'],
			visit(paragraph) {
				return markdownShot(paragraph);
			},
		},
		mdxJsxFlowElement: {
			filter: ['a'],
			visit(node, ctx) {
				if (attribute(node, 'class') !== 'shot') return;
				const match = /\/([\w-]+)\.webp$/.exec(attribute(node, 'href') ?? '');
				const dark = match && darkName(match[1]);
				if (!dark) return;
				const keep = (value) => value;
				const rename = (value) => value.replace(`/${match[1]}.webp`, `/${dark}.webp`);
				ctx.replaceNode(node, [jsxShot(node, 'shot dark:sl-hidden', keep), jsxShot(node, 'shot light:sl-hidden', rename)]);
			},
		},
	};
}
```

- [ ] **Step 2: Register it beside the tables**

Write `docs/src/markdown/integration.mjs`:

```js
// Adds the site's own Markdown transforms to Astro's Markdown processor,
// Sätteri, the way Starlight adds its asides and heading links.

import { shotsPlugin } from './shots.mjs';
import { tablesPlugin } from './tables.mjs';

export function tabletistMarkdown() {
	return {
		name: 'tabletist-markdown',
		hooks: {
			'astro:config:setup': ({ config }) => {
				const plugins = config.markdown?.processor?.options?.hastPlugins;
				if (!Array.isArray(plugins)) {
					throw new Error('tabletist-markdown: the Markdown processor is not Sätteri, which these transforms are written for');
				}
				// First, so that starlight-links-validator, which Starlight registers
				// earlier, sees the option rows' anchors.
				plugins.unshift(tablesPlugin, shotsPlugin);
			},
		},
	};
}
```

- [ ] **Step 3: Write `docs/src/components/ShotZoom.astro`**

```astro
---
// Opens a screenshot large over the page when its link is clicked, instead
// of leaving the page for the picture's file. Esc, a click or the close
// button closes it, and the keyboard goes back to the link. A click with a
// modifier key, and any click without JavaScript, still opens the file.
---

<dialog class="shot-zoom">
	<button type="button" aria-label="Close">×</button>
	<img alt="" />
</dialog>

<script>
	const dialog = document.querySelector<HTMLDialogElement>('dialog.shot-zoom')!;
	const picture = dialog.querySelector('img')!;
	let opener: HTMLAnchorElement | null = null;

	document.addEventListener('click', (event) => {
		const link = (event.target as Element | null)?.closest<HTMLAnchorElement>('a.shot');
		if (!link || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
		event.preventDefault();
		opener = link;
		picture.src = link.href;
		picture.alt = link.querySelector('img')?.alt ?? '';
		dialog.setAttribute('aria-label', picture.alt);
		dialog.showModal();
	});
	dialog.addEventListener('click', () => dialog.close());
	dialog.addEventListener('close', () => {
		picture.removeAttribute('src');
		opener?.focus();
		opener = null;
	});
</script>
```

A click with a modifier key or another button, or any click without
JavaScript, still opens the file: the link is unchanged.

- [ ] **Step 4: Put it on every page**

```diff
diff --git a/docs/src/components/Footer.astro b/docs/src/components/Footer.astro
index e2d567be..67d5fcf0 100644
--- a/docs/src/components/Footer.astro
+++ b/docs/src/components/Footer.astro
@@ -2,7 +2,9 @@
 // Starlight's own footer, then the Simple Analytics image that counts a visit
 // without JavaScript. Every page has the footer, so every page counts once.
 import Default from '@astrojs/starlight/components/Footer.astro';
+import ShotZoom from './ShotZoom.astro';
 ---
 
 <Default><slot /></Default>
+<ShotZoom />
 <noscript><img src="https://queue.simpleanalyticscdn.com/noscript.gif" alt="" referrerpolicy="no-referrer-when-downgrade" /></noscript>
```

Append to `docs/src/styles/tabletist.css`, after a blank line:

```css
/* A screenshot opened large over the page (src/components/ShotZoom.astro). */
.shot-zoom {
	max-width: 96vw;
	max-height: 96vh;
	padding: 0;
	border: 0;
	background: transparent;
	overflow: visible;
}
.shot-zoom::backdrop {
	background: rgba(0, 0, 0, 0.8);
}
.shot-zoom img {
	display: block;
	max-width: 96vw;
	max-height: 92vh;
	width: auto;
	height: auto;
	border-radius: 8px;
	cursor: zoom-out;
}
.shot-zoom button {
	/* On the picture, so a short window cannot cut it off. */
	position: absolute;
	top: 0.5rem;
	inset-inline-end: 0.5rem;
	width: 2rem;
	height: 2rem;
	color: #fff;
	background: rgba(0, 0, 0, 0.6);
	border: 0;
	border-radius: 50%;
	font-size: 1.5rem;
	line-height: 1;
	cursor: pointer;
}
.sl-markdown-content a.shot {
	cursor: zoom-in;
}

/* A screenshot's copy for the other theme (src/markdown/shots.mjs).
   Starlight's own rule for these classes is in a layer, so the unlayered
   display: block on a.shot above would win over it. */
[data-theme='light'] .sl-markdown-content a.shot.light\:sl-hidden,
[data-theme='dark'] .sl-markdown-content a.shot.dark\:sl-hidden {
	display: none;
}
```

- [ ] **Step 5: Check**

Run: `(cd docs && npm run check)`
Expected: `ℹ pass 5`, `All internal links are valid.`, `check: 17 pages`
(it also checks that every dark copy a page links to is in the site).

Run: `grep -o 'class="shot light:sl-hidden" href="[^"]*"' docs/dist/browsing-data/index.html`
Expected: one line, ending `macos-table-dark.webp"`: until Task 7 it is
the only dark copy.

- [ ] **Step 6: Use it**

Take `browsing-data/` at 1440, light and dark, as "How to look" says:
in dark mode the first screenshot is the dark one. Then count what each
theme displays (the HTML holds both copies; only the CSS hides one):

```bash
WIDTH=1440 SCRATCH=<scratchpad> node <scratchpad>/cdp.mjs http://127.0.0.1:4329/tabletist/browsing-data/ "['light','dark'].map(t => { document.documentElement.dataset.theme = t; const shown = [...document.querySelectorAll('a.shot')].filter(a => getComputedStyle(a).display !== 'none'); return t + ': ' + shown.length + ' of ' + document.querySelectorAll('a.shot').length + ' ' + shown.map(a => a.getAttribute('href').split('/').pop()).join(' '); }).join(' | ')" 3000
```

Expected: `light: 3 of 4 macos-table.webp macos-filter.webp
macos-structure.webp | dark: 3 of 4 macos-table-dark.webp
macos-filter.webp macos-structure.webp` (only the table has a dark copy
until Task 7).

Then drive the dialog:

```bash
WIDTH=1440 SCRATCH=<scratchpad> node <scratchpad>/cdp.mjs http://127.0.0.1:4329/tabletist/browsing-data/ "(async () => { const wait = () => new Promise(r => setTimeout(r, 300)); const a = document.querySelector('a.shot'); const d = document.querySelector('dialog.shot-zoom'); a.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, ctrlKey: true })); const ctrl = d.open; a.click(); await wait(); const b = d.querySelector('button').getBoundingClientRect(); const opened = [d.open, d.querySelector('img').getAttribute('src').split('/').pop(), document.activeElement.getAttribute('aria-label'), b.top >= 0 && b.right <= innerWidth]; d.click(); await wait(); return JSON.stringify({ ctrl, opened, closed: [d.open, d.querySelector('img').hasAttribute('src'), document.activeElement === a] }); })()" 3000
```

Expected: `{"ctrl":false,"opened":[true,"macos-table.webp","Close",true],"closed":[false,false,true]}`:
a Ctrl+click leaves it to the browser; a click opens the picture with the
focus on Close, inside the window; a click closes it, drops the picture
and gives the focus back to the link.

- [ ] **Step 7: Commit**

```bash
git add docs/src/markdown/shots.mjs docs/src/markdown/integration.mjs docs/src/components/ShotZoom.astro docs/src/components/Footer.astro docs/src/styles/tabletist.css
git commit -m "Show a screenshot's dark copy in dark mode, and larger on a click"
```

### Task 4: The home page

**Files:**
- Modify: `docs/src/content/docs/index.mdx`, `docs/src/styles/tabletist.css`

- [ ] **Step 1: Shorten the cards' text**

Each card keeps its links and says the same in two or three lines.

```diff
diff --git a/docs/src/content/docs/index.mdx b/docs/src/content/docs/index.mdx
index 2ca81eb8..92479135 100644
--- a/docs/src/content/docs/index.mdx
+++ b/docs/src/content/docs/index.mdx
@@ -27,31 +27,31 @@ import { Card, CardGrid } from '@astrojs/starlight/components';
 
 <CardGrid>
 	<Card title="Fast, even far away" icon="rocket">
-		Written in Rust, with no browser inside. On PostgreSQL, MySQL and MariaDB, opening a table, loading a page and running a read-only SELECT usually wait on the server once, so a remote database feels close. [Why it is fast](/tabletist/speed-and-security/)
+		Written in Rust, with no browser inside. On PostgreSQL, MySQL and MariaDB, opening a table or running a read-only SELECT usually waits on the server once. [Why it is fast](/tabletist/speed-and-security/)
 	</Card>
 	<Card title="Databases and files" icon="database">
-		PostgreSQL, MySQL (MariaDB too), SQLite and BigQuery, and folders of CSV, Parquet, JSON and Excel files, with the same grid, row panel and SQL editor for each. One query joins a file to a database's live tables. [Open files as tables](/tabletist/connections/#files)
+		PostgreSQL, MySQL, MariaDB, SQLite and BigQuery, and folders of CSV, Parquet, JSON and Excel files, in the same grid and SQL editor. [Open files as tables](/tabletist/connections/#files)
 	</Card>
 	<Card title="Secure connections" icon="padlock">
-		TLS that checks the certificate when you choose verify-full, SSH tunnels (through ProxyJump and ProxyCommand too) that check the SSH server's key, and passwords kept in the system keyring, never in a file. [How connections work](/tabletist/connections/)
+		TLS that checks the certificate when you choose verify-full, SSH tunnels that check the server's key, and passwords kept in the system keyring. [How connections work](/tabletist/connections/)
 	</Card>
 	<Card title="Careful with production" icon="warning">
-		PostgreSQL, MySQL and SQLite keep read-only themselves, not a guess from the SQL. A production connection opens read-only unless you say otherwise, and a save to production asks first, with its SQL on screen.
+		A production connection opens read-only unless you say otherwise, which PostgreSQL, MySQL and SQLite keep themselves, and a save to production asks first, with its SQL on screen.
 	</Card>
 	<Card title="Edit in the grid" icon="pencil">
-		Change values, add, duplicate and delete rows, pick dates from a calendar, and search the table a one-column foreign key points at. A save is one transaction, and stops to ask when someone else changed the row. [How editing works](/tabletist/editing-data/)
+		Change values, add, duplicate and delete rows. A save is one transaction, and stops to ask when someone else changed the row. [How editing works](/tabletist/editing-data/)
 	</Card>
 	<Card title="Made for browsing" icon="magnifier">
-		Sort, filter and page on the server. Find any table with quick open, read a row's every field, follow its foreign keys, and read a table's structure and DDL. Copy a selection as CSV, JSON, Markdown or SQL, or export a table or a result to a file. [Browse a table](/tabletist/browsing-data/)
+		Sort, filter and page on the server, follow foreign keys, read a table's DDL, and copy or export what you select. [Browse a table](/tabletist/browsing-data/)
 	</Card>
 	<Card title="SQL editor" icon="forward-slash">
-		Run the statement at the cursor or the whole script, read-only or read-write, with completion, a formatter, optional Vim keys and a history of recent runs. [Open the guide](/tabletist/sql-editor/)
+		Completion, a formatter, optional Vim keys and a history of runs, with each new tab read-only until you say otherwise. [Open the guide](/tabletist/sql-editor/)
 	</Card>
 	<Card title="Agents" icon="puzzle">
-		Let Claude Code, Cursor and other agents read the databases you choose, over MCP. Reads only, within your limits, with a log of their calls. [Connect an agent](/tabletist/agents/)
+		Let Claude Code, Cursor and other agents read the databases you choose, over MCP, within your limits. [Connect an agent](/tabletist/agents/)
 	</Card>
 	<Card title="Open and signed" icon="approve-check-circle">
-		Free under the MIT license. Each release's checksums are signed, the macOS app is signed and notarized, an update installs only once it verifies, and the dependencies are audited every day. [How releases are checked](/tabletist/speed-and-security/#releases-and-updates)
+		Free under the MIT license. Each release's checksums are signed, the macOS app is notarized, and an update installs only once it verifies. [How releases are checked](/tabletist/speed-and-security/#releases-and-updates)
 	</Card>
 </CardGrid>
 
```

- [ ] **Step 2: Less space above the headline, three cards across**

Append to `docs/src/styles/tabletist.css`, after a blank line:

```css
/* The home page: less space above the headline, and the cards three across
   on a wide screen. */
@media (min-width: 50rem) {
	.hero {
		padding-block: clamp(1.25rem, calc(0.5rem + 5vmin), 5rem);
	}
}
@media (min-width: 72rem) {
	.card-grid {
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
}
```

Starlight's hero uses `clamp(2.5rem, calc(1rem + 10vmin), 10rem)` from
50rem; this is half. Its `.card-grid` has two columns from 50rem.

- [ ] **Step 3: Check and look**

Run: `(cd docs && npm run check)`
Expected: as in Task 3 Step 5.

Take the home page (`""` as the page) at 1440, 1000 and 390 wide: at
1440 the headline about half as far below the header as before, and the
nine cards in three rows of three, each card's text four to six lines
(departure 6). At 1000 two across, three or four lines; at 390 one.

- [ ] **Step 4: Commit**

```bash
git add docs/src/content/docs/index.mdx docs/src/styles/tabletist.css
git commit -m "Set the home page's cards three across, with shorter text"
```

### Task 5: Openings, sentence-case titles and asides

**Files:**
- Modify: 13 pages in `docs/src/content/docs/`

Each page's diff below holds what changes on it:

- **Titles.** Browsing data, Build from source, Editing data, Getting
  started, Keyboard shortcuts, SQL editor, Settings and files, The Omarchy
  look. Every link whose text quotes one of them changes with it ("the
  SQL editor guide"). "Keyboard Shortcuts" and "SQL Editor button" on
  `macos.md` lines 61 and 64 name the app's menu item and button, and
  stay.
- **Openings.** A paragraph before the first heading of Browsing data,
  Build from source, Connections, Getting started, Settings and files and
  What is Tabletist?.
- **Asides.** The five in departure 8.
- **One link.** Browsing data's "Rows per page" points at
  `/tabletist/settings-and-files/#rows-per-page`, the row Task 2 anchors.
- **The macOS page's second picture** (departure 7).

- [ ] **Step 1: Apply the pages' diffs**

`docs/src/content/docs/agents.md`:

```diff
diff --git a/docs/src/content/docs/agents.md b/docs/src/content/docs/agents.md
index 5da0a9ee..a830c262 100644
--- a/docs/src/content/docs/agents.md
+++ b/docs/src/content/docs/agents.md
@@ -185,7 +185,7 @@ those tables.
 
 A change in `connections.toml` that hides less, made outside Tabletist,
 waits for your answer: see [below](#changes-made-outside-tabletist).
-[Settings and Files](/tabletist/settings-and-files/#the-connections-file)
+[Settings and files](/tabletist/settings-and-files/#the-connections-file)
 has the keys.
 
 ## Mask columns
@@ -327,7 +327,7 @@ values can hold data.
 Agents cannot change Tabletist's files through MCP. A program that edits
 `settings.toml` or `connections.toml` to let agents do more is held back
 until you answer: see
-[Settings and Files](/tabletist/settings-and-files/#agent-access-changed-outside-tabletist).
+[Settings and files](/tabletist/settings-and-files/#agent-access-changed-outside-tabletist).
 
 The Omarchy look's keys for the Agents tab and the Settings screen are in
-[The Omarchy Look](/tabletist/omarchy/#the-agents-tab).
+[The Omarchy look](/tabletist/omarchy/#the-agents-tab).
```

`docs/src/content/docs/browsing-data.md`:

```diff
diff --git a/docs/src/content/docs/browsing-data.md b/docs/src/content/docs/browsing-data.md
index 06fff907..7d8b1b67 100644
--- a/docs/src/content/docs/browsing-data.md
+++ b/docs/src/content/docs/browsing-data.md
@@ -1,8 +1,13 @@
 ---
-title: Browsing Data
+title: Browsing data
 description: The sidebar, the data grid, sorting, filters, the row panel, and the Structure and DDL views.
 ---
 
+Everything you do with a table short of changing it: find it in the sidebar,
+page, sort and filter its rows, read one row in full, look at its structure
+and DDL, and copy or export what you select. Changing it is in
+[Editing data](/tabletist/editing-data/).
+
 ## The sidebar
 
 The sidebar shows the tables and views of one schema at a time. Tables
@@ -34,7 +39,7 @@ tags.
 <a class="shot" href="/tabletist/assets/images/macos-table.webp"><img src="/tabletist/assets/images/macos-table.webp" alt="A table's data grid sorted by a column, with a row open in the row panel beside it" width="2560" height="1600" loading="lazy"></a>
 
 - **Pages.** The grid loads 1,000 rows at a time unless you change
-  [Rows per page](/tabletist/settings-and-files/#the-settings-window)
+  [Rows per page](/tabletist/settings-and-files/#rows-per-page)
   in Settings. Cmd/Ctrl+Alt+Left and Right move between pages.
 - **Moving.** The arrows move a cell at a time. Cmd/Ctrl with an arrow
   goes to the first or last row, or the first or last column, in the
@@ -128,7 +133,7 @@ Above the columns, **Label for foreign keys** names the column that this
 table's rows are read by in the list of a foreign key that points at it,
 and says whether the app picked it (**Automatic**) or you did (**Set by
 you**). The column itself is tagged **label**.
-[Editing Data](/tabletist/editing-data/#the-label-column) says
+[Editing data](/tabletist/editing-data/#the-label-column) says
 what the label does.
 
 - **Change…** (Cmd/Ctrl+L) opens the chooser of columns.
```

`docs/src/content/docs/build-from-source.md`:

```diff
diff --git a/docs/src/content/docs/build-from-source.md b/docs/src/content/docs/build-from-source.md
index 24314a5b..10a6ea3e 100644
--- a/docs/src/content/docs/build-from-source.md
+++ b/docs/src/content/docs/build-from-source.md
@@ -1,8 +1,11 @@
 ---
-title: Build from Source
+title: Build from source
 description: Build Tabletist with Cargo on Linux, macOS or Windows.
 ---
 
+Tabletist builds with Cargo on Linux, macOS and Windows. To use it rather
+than work on it, a release from [Download](/tabletist/download/) is quicker.
+
 ## What you need
 
 - [Rust](https://rustup.rs), installed with rustup. The toolchain is
```

`docs/src/content/docs/connections.md`:

```diff
diff --git a/docs/src/content/docs/connections.md b/docs/src/content/docs/connections.md
index 0160b0fd..a243fd3f 100644
--- a/docs/src/content/docs/connections.md
+++ b/docs/src/content/docs/connections.md
@@ -3,6 +3,12 @@ title: Connections
 description: Every field of a connection, connection URLs, TLS modes, SSH tunnels, host keys, passwords and read-only connections.
 ---
 
+A connection is what Tabletist needs to reach one database or one folder
+of files: where it is, how to sign in, and how careful to be with it. This
+page goes through the picker, every field, connection URLs, TLS, SSH
+tunnels, passwords and read-only connections. To save your first one,
+start with [Getting started](/tabletist/getting-started/#add-a-connection).
+
 ## The picker
 
 Cmd/Ctrl+O (Ctrl+Shift+C in the Omarchy look) opens the picker with your
@@ -148,7 +154,7 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
   file, such as a column read as text, shows under them with **Reset**
   (`R` in the Omarchy look, on the override's row); for now an override
   is written in `connections.toml` (see [Settings and
-  Files](/tabletist/settings-and-files/#the-connections-file)).
+  files](/tabletist/settings-and-files/#the-connections-file)).
   A connection that is open keeps reading its files as it did when it
   opened, Reconnect included: close it and open it again from the
   connections list to read them with the new settings.
@@ -493,7 +499,7 @@ server is on.
   changes until you save.
 
 The file keeps this in the connection's `[connections.agents]` table: see
-[Settings and Files](/tabletist/settings-and-files/#the-connections-file).
+[Settings and files](/tabletist/settings-and-files/#the-connections-file).
 
 ## Open read-only
 
@@ -502,11 +508,13 @@ Tabletist: the session itself is read-only on PostgreSQL and MySQL, and a
 SQLite file is opened read-only. A BigQuery connection is read-only with
 the box off too: see [BigQuery](#bigquery).
 
+:::caution
 An Amazon Aurora MySQL reader whose cluster does not forward writes keeps
 the session read-write whatever it is told, and refuses every write
 itself. There the SQL editor's Read-only runs and agents' reads go ahead
 on the reader's word (`innodb_read_only`), and a run fails if a failover
 makes the instance the writer while it runs.
+:::
 
 The box is ticked by default for production, and not for the other
 environments. A Files connection's is ticked whatever its environment.
```

`docs/src/content/docs/editing-data.md`:

```diff
diff --git a/docs/src/content/docs/editing-data.md b/docs/src/content/docs/editing-data.md
index 6dcb1372..fae2d2c8 100644
--- a/docs/src/content/docs/editing-data.md
+++ b/docs/src/content/docs/editing-data.md
@@ -1,11 +1,13 @@
 ---
-title: Editing Data
+title: Editing data
 description: Edit values in the grid, add, duplicate and delete rows, review the SQL before it runs, and what happens when someone else changed the same row.
 ---
 
+:::note
 Editing needs a writable connection. A connection with **Open read-only**
 ticked blocks every write, and that is the default for production.
 [Read about read-only connections](/tabletist/connections/#open-read-only).
+:::
 
 Today you can change values in existing rows, add rows, duplicate a row
 and delete rows. Pasting rows is not built yet.
@@ -35,7 +37,7 @@ Set NULL on a column that cannot be NULL does nothing, and the cell says
 why. Pressed on a field of the row panel, the field says it.
 
 The Omarchy look uses vim keys for these. They are in
-[The Omarchy Look](/tabletist/omarchy/#editing).
+[The Omarchy look](/tabletist/omarchy/#editing).
 
 What you type is checked against the column's type before anything is
 sent: numbers and their ranges, booleans, enum values, the maximum length,
@@ -309,6 +311,7 @@ Where the window leaves the bar little room, it says less, and
 **Discard all** and **Review SQL** move into the **…** menu beside
 **Save**.
 
+:::caution
 While changes are pending, Tabletist asks before anything that would drop
 them: closing the table's tab, its connection or the window, disconnecting,
 opening another connection in that tab, switching database, loading
@@ -320,6 +323,7 @@ stay, and save them first where one table holds them. With
 nothing is asked and the changes are discarded, except while a dialog is
 open, such as a production save's confirmation. While a save runs, these
 do nothing until it ends, and closing the window asks either way.
+:::
 
 A save to a production connection asks first, with every statement on
 screen.
@@ -482,9 +486,11 @@ count is in a line stands without its number.
   deleted before the row it points at, so marking a parent and its
   children deletes them together.
 
+:::note
 Rows cannot be deleted on a read-only connection, in a view, or in a
 table without a primary key or unique index. The key and the button say
 why.
+:::
 
 ## When someone else changed the row
 
```

`docs/src/content/docs/getting-started.md`:

```diff
diff --git a/docs/src/content/docs/getting-started.md b/docs/src/content/docs/getting-started.md
index d88e5e4b..dfea346e 100644
--- a/docs/src/content/docs/getting-started.md
+++ b/docs/src/content/docs/getting-started.md
@@ -1,8 +1,11 @@
 ---
-title: Getting Started
+title: Getting started
 description: Look around with the sample database, then save a connection to your own.
 ---
 
+Try Tabletist on its sample database, save a connection to your own, and
+learn the few keys that get you around.
+
 ## Look around first
 
 You do not need a database to try Tabletist. Start it from a terminal with
@@ -70,7 +73,7 @@ TLS, SSH tunnels and where passwords are kept are covered in
 
 Press `?` for a list of the keys, when no text field has the keyboard and
 no dialog is open. They are described in
-[Keyboard Shortcuts](/tabletist/keyboard-shortcuts/).
+[Keyboard shortcuts](/tabletist/keyboard-shortcuts/).
 
 ## Next
 
```

`docs/src/content/docs/keyboard-shortcuts.md`:

```diff
diff --git a/docs/src/content/docs/keyboard-shortcuts.md b/docs/src/content/docs/keyboard-shortcuts.md
index 5e130376..ca53d798 100644
--- a/docs/src/content/docs/keyboard-shortcuts.md
+++ b/docs/src/content/docs/keyboard-shortcuts.md
@@ -1,5 +1,5 @@
 ---
-title: Keyboard Shortcuts
+title: Keyboard shortcuts
 description: The keys of the macOS and Windows looks, and where the Omarchy look's keys are.
 ---
 
@@ -32,7 +32,7 @@ its status line instead.
 
 The same keys are written out for one system in
 [Tabletist on macOS](/tabletist/macos/#the-keyboard) and
-[The Omarchy Look](/tabletist/omarchy/#the-keyboard).
+[The Omarchy look](/tabletist/omarchy/#the-keyboard).
 
 ## Changing a key
 
@@ -229,7 +229,7 @@ These are the keys of the macOS and Windows looks. The Omarchy look has
 | Ctrl+Space, Mod+I | Complete |
 | Up, Down | Move in the completion list |
 | Tab | Accept the completion |
-| Enter | Accept the completion, except when it stays a line break: [the SQL Editor guide says when](/tabletist/sql-editor/#completion) |
+| Enter | Accept the completion, except when it stays a line break: [the SQL editor guide says when](/tabletist/sql-editor/#completion) |
 | Esc | Close the completion list |
 | Ctrl+[ | With [vim keybindings](/tabletist/sql-editor/#vim): as Esc |
 | Ctrl+R | With vim keybindings, in normal mode: redo |
@@ -250,4 +250,4 @@ In the [History tab](/tabletist/sql-editor/#history):
 The Omarchy look has keys of its own: vim letters, a `:` prompt, letters
 for its dialogs, and other chords where these would take one of vim's.
 All of them are listed in
-[The Omarchy Look](/tabletist/omarchy/#the-keyboard).
+[The Omarchy look](/tabletist/omarchy/#the-keyboard).
```

`docs/src/content/docs/macos.md`:

```diff
diff --git a/docs/src/content/docs/macos.md b/docs/src/content/docs/macos.md
index 95c244e5..508dd4fe 100644
--- a/docs/src/content/docs/macos.md
+++ b/docs/src/content/docs/macos.md
@@ -77,7 +77,8 @@ from the disk image as the
   font installed on the Mac (Menlo, or one of your own), which the menu
   lists after them.
 
-<a class="shot" href="/tabletist/assets/images/macos-table-dark.webp"><img src="/tabletist/assets/images/macos-table-dark.webp" alt="The same window in the dark appearance" width="2560" height="1600" loading="lazy"></a>
+<a class="shot dark:sl-hidden" href="/tabletist/assets/images/macos-table-dark.webp"><img src="/tabletist/assets/images/macos-table-dark.webp" alt="The same window in the dark appearance" width="2560" height="1600" loading="lazy"></a>
+<a class="shot light:sl-hidden" href="/tabletist/assets/images/macos-table.webp"><img src="/tabletist/assets/images/macos-table.webp" alt="The same window in the light appearance" width="2560" height="1600" loading="lazy"></a>
 
 ## The keyboard
 
@@ -275,7 +276,7 @@ In its DDL view:
 
 While the completion list is open, Up and Down move in it, Tab accepts
 and Esc closes it. Return accepts too, except when it stays a line break:
-[the SQL Editor guide says when](/tabletist/sql-editor/#completion).
+[the SQL editor guide says when](/tabletist/sql-editor/#completion).
 
 macOS may keep Ctrl+Space for switching input sources. Cmd+I always
 reaches Tabletist.
@@ -323,4 +324,4 @@ is, and **Reveal in Finder** takes you there.
 
 <a class="shot" href="/tabletist/assets/images/macos-settings.webp"><img src="/tabletist/assets/images/macos-settings.webp" alt="The Settings window, with the path of the settings file at the bottom" width="2560" height="1600" loading="lazy"></a>
 
-[Every file is described in Settings and Files](/tabletist/settings-and-files/#files).
+[Every file is described in Settings and files](/tabletist/settings-and-files/#files).
```

`docs/src/content/docs/omarchy.md`:

```diff
diff --git a/docs/src/content/docs/omarchy.md b/docs/src/content/docs/omarchy.md
index 11a01feb..04a17010 100644
--- a/docs/src/content/docs/omarchy.md
+++ b/docs/src/content/docs/omarchy.md
@@ -1,5 +1,5 @@
 ---
-title: The Omarchy Look
+title: The Omarchy look
 description: How Tabletist looks and works on Linux, the keys of the Omarchy look, how it follows the Omarchy theme, and how to use your own colors.
 ---
 
@@ -228,14 +228,14 @@ Ctrl+L brings the keyboard to its columns, as it does to the rows.
 
 The label is the column that the table's rows are read by in the list of a
 foreign key that points at it:
-[Editing Data](/tabletist/editing-data/#the-label-column) says
+[Editing data](/tabletist/editing-data/#the-label-column) says
 what it does. A key or a column of bytes is not taken, and the status line
 says why.
 
 ### The DDL view
 
 `S` (or `ddl` in a table's header) shows its definition as text, as
-[Browsing Data](/tabletist/browsing-data/#ddl) says: read-only,
+[Browsing data](/tabletist/browsing-data/#ddl) says: read-only,
 with line numbers. The header says where it comes from and from which
 server, and the outline beside the text lists its parts with how much each
 holds, the part the cursor is in marked. Click a part to go to it.
@@ -335,7 +335,7 @@ A save can ask you something first. Each question has its own keys:
 | Ctrl+C | Cancel the run, while one runs. With none running it copies |
 | Esc, Ctrl+[ | In insert mode, normal mode. In normal mode, leave the editor: the letters below are read from then on |
 | Ctrl+R | In normal mode: redo |
-| vim's keys | In normal and visual mode: moves, `d` `c` `y`, `p`, `u` and Ctrl+R, `v` and `V`, as the [SQL Editor guide](/tabletist/sql-editor/#vim) lists them |
+| vim's keys | In normal and visual mode: moves, `d` `c` `y`, `p`, `u` and Ctrl+R, `v` and `V`, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them |
 | Ctrl+J | Give the keyboard to the results. Ctrl+K gives it back to the script |
 | `]e`, `[e` | Put the cursor where the last run's error is, while the script is the one that ran |
 | `=` | Format, with the keyboard out of the text. In normal mode, `==` formats the statement at the cursor and `gg=G` all of it |
@@ -355,7 +355,7 @@ While the completion list is open:
 | --- | --- |
 | Up, Down, Ctrl+P, Ctrl+N | Move in the list |
 | Tab | Accept |
-| Enter | Accept, except when it stays a line break: [the SQL Editor guide says when](/tabletist/sql-editor/#completion) |
+| Enter | Accept, except when it stays a line break: [the SQL editor guide says when](/tabletist/sql-editor/#completion) |
 | Esc | Close the list |
 
 On a result, with the keyboard out of the editor:
@@ -446,7 +446,7 @@ stand: that command gives up the keys and gets the ones this one had. The file b
 
 The Mac's keys are in [Tabletist on macOS](/tabletist/macos/#the-keyboard),
 and the keys of the macOS and Windows looks together in
-[Keyboard Shortcuts](/tabletist/keyboard-shortcuts/).
+[Keyboard shortcuts](/tabletist/keyboard-shortcuts/).
 
 ## Themes
 
@@ -496,7 +496,7 @@ theme = "~/themes/my-theme.json"
 A pin that cannot be found or read is told in the status line once a
 connection is open, and on the theme row of Settings › Appearance, and
 Tabletist follows the desktop instead. The folder and the file are described in
-[Settings and Files](/tabletist/settings-and-files/).
+[Settings and files](/tabletist/settings-and-files/).
 
 ## Settings
 
```

`docs/src/content/docs/settings-and-files.md`:

```diff
diff --git a/docs/src/content/docs/settings-and-files.md b/docs/src/content/docs/settings-and-files.md
index b73b4f13..74231102 100644
--- a/docs/src/content/docs/settings-and-files.md
+++ b/docs/src/content/docs/settings-and-files.md
@@ -1,8 +1,12 @@
 ---
-title: Settings and Files
+title: Settings and files
 description: The Settings window, every key of settings.toml and of connections.toml, where Tabletist keeps its files, and its command-line options.
 ---
 
+Every setting, in the Settings window and in the file behind it, the
+connections file, where Tabletist keeps its files, the policy an
+administrator can set for everyone, and the command-line options.
+
 ## The Settings window
 
 Cmd/Ctrl+, opens Settings. Changes apply right away.
@@ -63,12 +67,12 @@ only Ctrl+E and the pane keys are the screen's.
 
 | Option | Choices | Default |
 | --- | --- | --- |
-| **New tabs run in** | Read-only transaction, or Follow connection. Read-only: a new SQL editor opens in Read-only on every connection, and its switch can still set it to Read-write. Follow connection: it opens in Read-write on a writable connection that is not production, as the [SQL Editor guide](/tabletist/sql-editor/#read-only-and-read-write) says. A connection that opens read-only keeps every editor read-only either way. A change is for the tabs opened after it | Read-only transaction |
+| **New tabs run in** | Read-only transaction, or Follow connection. Read-only: a new SQL editor opens in Read-only on every connection, and its switch can still set it to Read-write. Follow connection: it opens in Read-write on a writable connection that is not production, as the [SQL editor guide](/tabletist/sql-editor/#read-only-and-read-write) says. A connection that opens read-only keeps every editor read-only either way. A change is for the tabs opened after it | Read-only transaction |
 | **Row limit** | 100, 500, 1,000, 5,000 or 10,000 rows for each statement, or No limit. The rows past the limit are not fetched; nothing is added to your SQL. **Show all** under a cut result fetches the rest | 1,000 |
 | **Timeout** | 5, 15 or 30 seconds, 1 or 5 minutes, or Off. A run still going then is cancelled and rolled back; Cancel works either way. **Run without timeout** runs a stopped run again with none | 30 s |
 | **⌘↩ runs** (Omarchy: ctrl+enter runs) | Statement at cursor, or Whole tab: every statement in order, stopping at the first error. A selection (with vim keys, a visual selection) always runs what it selects, whichever is set | Statement at cursor |
 | **Confirm UPDATE or DELETE without WHERE** (Omarchy: confirm write without where) | On or off. On, a run in Read-write asks before it sends an `UPDATE` or a `DELETE` with no `WHERE` or `LIMIT` of its own (a `WHERE` inside a subquery does not count; on MySQL, an inner join of the table with its `ON` counts as one; an `UPDATE` or a `DELETE` inside a `WITH` is asked about too): "Update every row in book_covers?", with about how many rows the table holds by the database's statistics, where the sidebar has loaded that count (SQLite keeps none). Cancel (Omarchy: `n`, Enter or Esc) sends nothing; Run anyway (Omarchy: `y`) runs it. A `TRUNCATE` asks either way. A tab in Read-only never asks: its runs cannot write | On |
-| **Keybindings** | Standard or Vim. Vim gives the SQL editor vim's normal, insert and visual modes, as the [SQL Editor guide](/tabletist/sql-editor/#vim) lists them, with the mode at the start of the status line (macOS and Windows: of the footer). A change applies to the open editors at once, and one in insert mode goes to normal mode | Standard on macOS and Windows, Vim in the Omarchy look |
+| **Keybindings** | Standard or Vim. Vim gives the SQL editor vim's normal, insert and visual modes, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them, with the mode at the start of the status line (macOS and Windows: of the footer). A change applies to the open editors at once, and one in insert mode goes to normal mode | Standard on macOS and Windows, Vim in the Omarchy look |
 | **Indent** | 2 spaces, 4 spaces or Tab: what Tab puts in at the cursor, or at the start of every line a selection touches, and Shift+Tab takes off them (with [vim keys](/tabletist/sql-editor/#vim), `>` and `<` too); and how far Format sets a `CASE`'s `WHEN` and `ELSE` in (four for Tab: the layout is set in spaces), as the preview's `CASE` shows. Enter keeps the indentation the line has, whatever is set | 2 spaces |
 | **Autocomplete** | As you type, On Ctrl+Space (the list opens only when you ask), or Off. Keywords are offered in the case **Keywords** sets, upper case with Keep | As you type |
 | **Close brackets and quotes** (Omarchy: close brackets) | On or off. On, `(`, `[`, `{` and a quote (and a backtick, which quotes names on MySQL and SQLite) get their closing one after the cursor where nothing follows that it would split off. A quote is not paired inside a word, right after the same quote, or inside a string, a quoted name or a comment. A closing one typed before its twin steps over it, and Backspace takes both out while the pair is empty. Typed over a selection, the two go round it, which stays selected and undoes in one step. A paste, an input method's text, or two characters arriving at once go in as they come | On |
@@ -79,9 +83,11 @@ only Ctrl+E and the pane keys are the screen's.
 | **Commas** | Trailing (at the end of an item's line) or Leading (at the start of the next item's, on the edge of the river), in the lists Format breaks: a `SELECT`'s and a `WITH`'s. A comma with a comment after it, on its line or the next, stays at the end of its line | Trailing |
 | **Keep query history** (Omarchy: keep) | The last 100, 1,000 or 10,000 statements of each connection, on this computer, or Don't keep: every statement run from the SQL editor, a grid's save, a filter or sort you set, and agents' runs, as the [History tab](/tabletist/sql-editor/#history) shows them. Results are never kept. Don't keep records nothing more, and asks whether to delete what is kept (Omarchy: `D` deletes, `n` keeps). **Show History** beside it (Omarchy: Enter) shows the window's History tab | Last 1,000 |
 
+:::caution
 On macOS and Windows the Editor pane's **Clear history…** deletes the
 history of every connection, once you say so; a History tab's own clears
 its connection's alone.
+:::
 
 A fourth pane, **Keyboard**, lists every command's keys and the scope
 each works in, and changes them: a click on a shortcut (Enter in the
```

`docs/src/content/docs/sql-editor.md`:

```diff
diff --git a/docs/src/content/docs/sql-editor.md b/docs/src/content/docs/sql-editor.md
index c33a9cbd..8488c056 100644
--- a/docs/src/content/docs/sql-editor.md
+++ b/docs/src/content/docs/sql-editor.md
@@ -1,5 +1,5 @@
 ---
-title: SQL Editor
+title: SQL editor
 description: Run statements, choose between read-only and read-write runs, and read the results and messages.
 ---
 
```

`docs/src/content/docs/translating.md`:

```diff
diff --git a/docs/src/content/docs/translating.md b/docs/src/content/docs/translating.md
index 7c6ae67a..0db8777a 100644
--- a/docs/src/content/docs/translating.md
+++ b/docs/src/content/docs/translating.md
@@ -30,7 +30,7 @@ msgstr "Помочь с переводом"
 The `#:` line says which file uses the message: read the code around it
 when a short message could mean more than one thing.
 
-To try a change, build Tabletist ([Build from Source](/tabletist/build-from-source/))
+To try a change, build Tabletist ([Build from source](/tabletist/build-from-source/))
 and choose the language in Settings › General, or set it in
 [settings.toml](/tabletist/settings-and-files/#the-settings-file):
 
```

`docs/src/content/docs/what-is-tabletist.md`:

```diff
diff --git a/docs/src/content/docs/what-is-tabletist.md b/docs/src/content/docs/what-is-tabletist.md
index 2af35435..35912419 100644
--- a/docs/src/content/docs/what-is-tabletist.md
+++ b/docs/src/content/docs/what-is-tabletist.md
@@ -3,6 +3,10 @@ title: What is Tabletist?
 description: What Tabletist does, which databases and systems it works with, and what it does not do yet.
 ---
 
+Why Tabletist exists, what it does, what it works with, and what it does
+not do yet. To try it, go to [Download](/tabletist/download/) or
+[Getting started](/tabletist/getting-started/).
+
 ## Why Tabletist
 
 **A fast, native database client.** Tabletist connects to PostgreSQL, MySQL
```

- [ ] **Step 2: Check**

Run: `(cd docs && npm run check)`
Expected: as in Task 3 Step 5. The validator now also checks the new
`#rows-per-page` link.

Run: `grep -h '^title: ' docs/src/content/docs/*.md | grep -E ' (Data|Source|Started|Shortcuts|Editor|Files|Look)$'`
Expected: nothing. (Before the step it prints the eight old titles.)

Run: `grep -rnE '\[[^]]*(Browsing Data|Build [Ff]rom Source|Editing Data|Getting Started|Keyboard Shortcuts|SQL Editor|Settings and Files|Omarchy Look)' docs/src/content/docs README.md`
Expected: nothing: no link text quotes an old title.

Run: `grep -o 'starlight-aside--[a-z]*' docs/dist/*/index.html | sort | uniq -c`
Expected: `connections` 1 caution, `editing-data` 1 caution and 2 note,
`settings-and-files` 1 caution.

- [ ] **Step 3: Look**

Take `editing-data/`, `settings-and-files/` and `macos/` at 1440, light
and dark: the sidebar's entries in sentence case; each of the six pages
opens on its paragraph before its first heading; the caution boxes orange
and the notes blue; on `macos/` the second table picture in the other
appearance than the page's.

- [ ] **Step 4: Commit**

```bash
git add docs/src/content/docs
git commit -m "Open six pages on what they cover, set titles in sentence case and box the warnings"
```

### Task 6: AGENTS.md

**Files:**
- Modify: `AGENTS.md`

- [ ] **Step 1: Describe what a page writer now needs to know**

```diff
diff --git a/AGENTS.md b/AGENTS.md
index d1a5b312..0757ebc2 100644
--- a/AGENTS.md
+++ b/AGENTS.md
@@ -188,7 +188,7 @@ from `main`. `docs/superpowers/` is not part of the site: only
 uses 24).
 
     cd docs && npm ci
-    npm run check        # build and check, as docs.yml does
+    npm run check        # test, build and check, as docs.yml does
     npm run dev          # http://localhost:4321/tabletist/
 
 - Update the pages when user-visible behaviour, settings, files or keys
@@ -217,7 +217,24 @@ uses 24).
   `<a class="shot" href="/tabletist/assets/images/name.webp"><img src="/tabletist/assets/images/name.webp" alt="..." width="2560" height="1600" loading="lazy"></a>`,
   with the picture's size if it is not 2560 by 1600.
   The site's are lossless WebP, rendered from the scenes of `src/shots.rs`
-  (the Bookshop data, never a real project's).
+  (the Bookshop data, never a real project's). Where `name-dark.webp` sits
+  beside `name.webp`, the site shows it in dark mode by itself
+  (`docs/src/markdown/shots.mjs`): a page names the light one only. A
+  link whose class is more than `shot` is left alone, as on `macos.md`,
+  which shows the other appearance than the reader's on purpose.
+- Page titles and headings are in sentence case ("Browsing data"); a menu
+  item quoted from the app keeps its own capitals.
+- Two kinds of table are drawn by their header row
+  (`docs/src/markdown/tables.mjs`), so the pages stay plain Markdown: a
+  table whose headers are Option, Choices and Default (or Key, Values and
+  Without it) is drawn as a list, with an anchor on each row named after
+  its first cell (`#rows-per-page`), and a Keys or Press column has its keys
+  drawn as keycaps. Write keys there as `Ctrl+Shift+C`, joined by `+`;
+  `npm test` covers how a cell is split into keys and words.
+- A `:::caution` aside is for what can lose work or write where it should
+  not (production, read-only, edits discarded without asking); a `:::note`
+  for what a reader needs before a task (a writable connection, a server
+  feature). Plain paragraphs carry the rest.
 - The pages name no version, so a release does not touch them.
 - The paths that start `docs.yml` are listed twice, as in `packaging.yml`.
   Change them together.
```

- [ ] **Step 2: Commit**

```bash
git add AGENTS.md
git commit -m "Describe the website's tables, asides and dark screenshots in AGENTS.md"
```

### Task 7: The pictures

**Files:**
- Modify: 14 `assets/screenshots/macos-*.webp` (13 light, and `macos-table-dark.webp`)
- Create: 12 `assets/screenshots/macos-*-dark.webp`

- [ ] **Step 1: Add a throwaway render test**

In `src/shots.rs`, inside `mod mock`, right before the `#[test]` line of
`fn mock()`, add (it is never committed):

```rust
    #[test]
    #[ignore = "throwaway"]
    fn website() {
        type Scene = fn(&mut Harness);
        let scenes: [(&str, Scene); 12] = [
            ("table", |h| {
                let tab = workspace(h);
                production_beside(h, tab);
            }),
            ("structure", |h| {
                let tab = workspace(h);
                let object_tab = h.app.workspace(tab).unwrap().active_tab.unwrap();
                h.app.apply(Action::SetView {
                    tab,
                    object_tab,
                    view: crate::model::ObjectView::Structure,
                });
                h.answer_structure(structure());
            }),
            ("filter", |h| {
                workspace(h);
                h.press(egui::Key::F, egui::Modifiers::COMMAND);
            }),
            ("edit-pending", edit_pending),
            ("edit-review", edit_review),
            ("edit-conflict", edit_conflict),
            ("edit-production", edit_to_production),
            ("sql", |h| {
                sql_editor(h);
            }),
            ("sql-complete", |h| {
                sql_editor(h);
                h.settle();
                h.frame(vec![egui::Event::Paste(";\nSELECT * FROM ".into())]);
                h.frame(vec![egui::Event::Text("bo".into())]);
            }),
            ("sql-committed", |h| {
                let tab = writing(h, WRITES);
                let done = vec![
                    crate::testing::done_outcome(Some(12)),
                    crate::testing::done_outcome(Some(3)),
                ];
                let end = tabletist_db::ScriptEnd::Committed;
                h.answer_sql(Ok(crate::testing::write_outcome(done, end)), None);
                show_messages(h, tab);
            }),
            ("connections", pickers),
            ("settings", |h| Screen::MacSettings.stage(h)),
        ];
        for (name, scene) in scenes {
            for (light, suffix) in [(true, ""), (false, "-dark")] {
                let mut harness =
                    Harness::for_shots(egui::vec2(1280.0, 800.0), 2.0, light, Look::macos());
                crate::util::pin_now(Some(NOW));
                scene(&mut harness);
                harness.finish_animations();
                harness.shot(&out(&format!("site-m-macos-{name}{suffix}.png")));
            }
        }
        for (palette, suffix) in [(Palette::light(), ""), (Palette::dark(), "-dark")] {
            let screen = Screen::MacDialog;
            let mut harness = Harness::for_shots(egui::vec2(1440.0, 900.0), 2.0, true, screen.look());
            harness.app.palette = palette;
            harness.app.apply_style(&harness.ctx);
            screen.stage(&mut harness);
            harness.finish_animations();
            harness.shot(&out(&format!("site-l-macos-connection-edit{suffix}.png")));
        }
    }
```

Each scene is the one the pages' pictures came from, at the same size:
1280 by 800 points at scale 2 (2560 by 1600 pixels), and the connection
dialog at 1440 by 900 (2880 by 1800). The data is the Bookshop demo.

- [ ] **Step 2: Render**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --locked --features shots --lib shots::mock::website -- --ignored --exact`
Expected: `test result: ok. 1 passed`, and 26 files
`target/shots/site-{m,l}-macos-*.png`.

Run: `git checkout -- src/shots.rs`

- [ ] **Step 3: Convert**

```bash
for name in table structure filter edit-pending edit-review edit-conflict edit-production sql sql-complete sql-committed connections settings; do
  for suffix in "" -dark; do
    magick target/shots/site-m-macos-$name$suffix.png -strip -define webp:lossless=true -define webp:method=6 assets/screenshots/macos-$name$suffix.webp
  done
done
for suffix in "" -dark; do
  magick target/shots/site-l-macos-connection-edit$suffix.png -strip -define webp:lossless=true -define webp:method=6 assets/screenshots/macos-connection-edit$suffix.webp
done
```

Run: `magick identify -format '%f %wx%h\n' assets/screenshots/macos-{table,structure,filter,edit-pending,edit-review,edit-conflict,edit-production,sql,sql-complete,sql-committed,connections,settings,connection-edit}{,-dark}.webp`
Expected: 26 lines, `2560x1600` each but the two `macos-connection-edit`,
which are `2880x1800`; `git status --short assets` shows 14 `M` and 12
`??`.

- [ ] **Step 4: Check the site with them**

Run: `(cd docs && npm run check)`
Expected: as in Task 3 Step 5.

Run: `for f in docs/dist/index.html docs/dist/*/index.html; do printf '%s %s\n' $f $(grep -o 'shot light:sl-hidden' $f | wc -l); done | grep -v ' 0$'`
Expected: `index.html 5`, `browsing-data 3`, `connections 2`,
`editing-data 4`, `getting-started 2`, `macos 4`, `settings-and-files 1`,
`sql-editor 3`, `what-is-tabletist 1`.

- [ ] **Step 5: Show them to Igor**

Open each pair (light and dark) and look for: the Bookshop data only,
nothing cut off, the dark one the same scene as the light. Then send all
26 to Igor (as files, not to GitHub) and wait. Commit them only on his
yes; without it, `git checkout -- assets/screenshots` and
`git clean -n assets/screenshots` then `-f`, and the pull request says the
pictures are left out.

- [ ] **Step 6: Commit**

```bash
git add assets/screenshots
git commit -m "Render the guide's macOS screenshots again, each with a dark copy"
```

### Task 8: The pull request

- [ ] **Step 1: Wait for #419, then rebase**

`gh pr view 419 --json state` says `MERGED`. Then:

```bash
git fetch origin main
git rebase origin/main
```

#419's commits drop out as already applied. Run `(cd docs && npm ci && npm run check)` again.

- [ ] **Step 2: Look at it all once more**

As "How to look" says, at 1440 and 390 wide, light and dark: the home
page, `settings-and-files/`, `keyboard-shortcuts/`, `editing-data/` and
`macos/`. The pictures stay in the scratchpad.

- [ ] **Step 3: Push and open the pull request**

```bash
git push -u origin HEAD
gh pr create --base main --title "Make the website easier to read" --body-file <scratchpad>/pr-body.md
```

Write `<scratchpad>/pr-body.md` first: what changes for a reader (the
spec's six parts), the departures above as a list, how it was checked
(Tasks 2 to 7, on Linux), and that the spec and plan are in
`docs/superpowers/`.
