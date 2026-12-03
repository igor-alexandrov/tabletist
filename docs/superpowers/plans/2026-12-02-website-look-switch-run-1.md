# The website's look switch, run 1: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A header switch (macOS, Windows, Omarchy) that shows one look's keys, as keycaps, and one look's text on every page, with the markers that say which, and Keyboard shortcuts converted as the first page.

**Architecture:** Pages mark keys as `:key[...]{...}` and passages as `:look[...]{...}`, text directives that Sätteri already parses. An mdast plugin (`directives.mjs`) turns them into HTML holding the all-looks words and each look's caps; the key tables' plugin (`tables.mjs`) does the same for their cells. CSS shows what names `<html data-look>`, which a head script sets before paint and the switch changes. The `.md` copies and `llms-full.txt` get the all-looks words from the same rules (`written.mjs`).

**Tech Stack:** Astro 7.3.6, Starlight 0.43.2, Sätteri 0.10.5 (Markdown), `node --test`.

**Spec:** `docs/superpowers/specs/2026-12-02-website-look-switch-design.md`. **Design:** the design canvas, page Website, "Website – Look switch and keycaps", light and dark.

This is run 1 of 3. Run 2 converts Settings window and Settings file; run 3 the other pages. Each run is its own pull request.

## Where the design and the build differ

| The design asks | Built | Why |
| --- | --- | --- |
| A vim sequence as a cap per letter (`g` `y`) | One cap (`gy`) | The Omarchy key tables already draw it so (`keys.mjs` `splitCode`); the canvas was changed to match. |
| The Omarchy view of Keyboard shortcuts: a note | The page's last section, "The Omarchy look", with its text in a `:::note` | Without JavaScript the page keeps that section, as today. |

## Files

- Create `docs/src/markdown/looks.mjs`: the looks, a key per look, the all-looks words, the Mac's caps, the build's checks. Pure functions.
- Create `docs/src/markdown/caps.mjs`: keys as HTML (hast) caps for a look and for the all-looks reading.
- Create `docs/src/markdown/directives.mjs`: the mdast plugin for `:key` and `:look`.
- Create `docs/src/markdown/written.mjs`: a page's Markdown with every look written out.
- Create tests: `looks.test.mjs`, `directives.test.mjs`, `written.test.mjs` beside them.
- Create `docs/src/components/LookSwitch.astro`, `ThemeSelect.astro` (Starlight override), `ThemeProvider.astro` (Starlight override).
- Modify `docs/src/markdown/keys.mjs` (F13 to F19 are keys), `tables.mjs` (key cells per look), `integration.mjs` (register the plugin), `docs/src/lib/markdown.ts` (copies written out), `docs/scripts/check.mjs` (no marker left, no empty page, no `:::` swallowed by a table), `docs/astro.config.mjs` (the overrides), `docs/src/styles/tabletist.css`, `docs/package.json` and `package-lock.json` (`satteri` as a direct dependency), `docs/src/content/docs/keyboard-shortcuts.md`, `AGENTS.md`.

Every commit builds. The key tables' new rule (a Mod the Omarchy look can see needs an Omarchy key) fails on today's Keyboard shortcuts, so Task 4 changes the tables and marks that page in one commit.

Run `npm`, `node` and `npx` from `docs/` and `git` from the repository root. `npm ci` first if `node_modules` is missing.

---

### Task 1: Keys per look

**Files:**
- Create: `docs/src/markdown/looks.mjs`
- Create: `docs/src/markdown/looks.test.mjs`
- Modify: `docs/src/markdown/keys.mjs`

- [ ] **Step 1: Write the tests**

`docs/src/markdown/looks.test.mjs`:

````js
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkKey, keyFor, looksOf, macKeys, seenThrough, writtenFor, writtenKey } from './looks.mjs';

const only = (...looks) => new Set(looks);

test('Mod is Cmd in the macOS look and Ctrl in the others', () => {
	assert.equal(keyFor('mac', 'Mod+Alt+C'), 'Cmd+Alt+C');
	assert.equal(keyFor('win', 'Mod+Alt+C'), 'Ctrl+Alt+C');
	assert.equal(keyFor('omarchy', 'Mod+Alt+C'), 'Ctrl+Alt+C');
	assert.equal(keyFor('mac', 'Mod'), 'Cmd');
	// A word that holds Mod is not the key.
	assert.equal(keyFor('mac', 'Modal+X'), 'Modal+X');
});

test("a look's own key stands instead of the label", () => {
	assert.equal(keyFor('omarchy', 'Mod+Alt+C', { omarchy: '`gy`' }), '`gy`');
	assert.equal(keyFor('win', 'Ctrl+Cmd+1', { win: 'Alt+1' }), 'Alt+1');
	assert.equal(keyFor('mac', 'Ctrl+Cmd+1', { win: 'Alt+1' }), 'Ctrl+Cmd+1');
});

test('the reading with every look written out', () => {
	assert.equal(writtenKey('Mod+Alt+C', { omarchy: '`gy`' }), 'Cmd/Ctrl+Alt+C (`gy` in the Omarchy look)');
	assert.equal(writtenKey('Mod+.', { omarchy: 'Ctrl+C' }), 'Cmd/Ctrl+. (Ctrl+C in the Omarchy look)');
	assert.equal(writtenKey('Esc'), 'Esc');
	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }), 'Ctrl+Cmd+1 on macOS, Alt+1 on Windows (Ctrl+Cmd+1 in the Omarchy look)');
	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }, only('mac', 'win')), 'Ctrl+Cmd+1 on macOS, Alt+1 on Windows');
	assert.equal(writtenKey('Mod+P', { omarchy: 'Ctrl+P' }), 'Cmd/Ctrl+P (Ctrl+P in the Omarchy look)');
	assert.equal(writtenKey('Mod+W', {}, only('mac', 'win')), 'Cmd/Ctrl+W');
	assert.equal(writtenKey('Mod+W', {}, only('mac')), 'Cmd+W');
	assert.equal(writtenKey('Mod+W', { omarchy: 'Ctrl+W' }, only('omarchy')), 'Ctrl+W');
	assert.equal(writtenKey('Ctrl+Space', {}, only('win', 'omarchy')), 'Ctrl+Space');
});

test('the macOS look draws modifiers as symbols, in its menus’ order, and names keys as a Mac does', () => {
	assert.deepEqual(
		macKeys(['Cmd', 'Shift', 'C']).map((key) => key.symbol ?? key.key),
		['⇧', '⌘', 'C'],
	);
	assert.deepEqual(
		macKeys(['Cmd', 'Alt', 'Ctrl', 'Shift', 'X']).map((key) => key.symbol ?? key.key),
		['⌃', '⌥', '⇧', '⌘', 'X'],
	);
	assert.deepEqual(macKeys(['Cmd']), [{ symbol: '⌘', name: 'Command' }]);
	assert.deepEqual(
		macKeys(['Option', 'Enter']).map((key) => key.symbol ?? key.key),
		['⌥', 'Return'],
	);
	assert.deepEqual(macKeys(['Backspace']), [{ key: 'Delete' }]);
	assert.deepEqual(macKeys(['Delete']), [{ key: 'Forward Delete' }]);
});

test('passages narrow the looks that see what is in them', () => {
	assert.deepEqual([...seenThrough([])], ['mac', 'win', 'omarchy']);
	assert.deepEqual([...seenThrough([['mac', 'win']])], ['mac', 'win']);
	assert.deepEqual([...seenThrough([['mac', 'win'], ['win', 'omarchy']])], ['win']);
	assert.deepEqual([...seenThrough([['all']])], []);
});

test('a Mod the Omarchy look sees needs a key of its own', () => {
	assert.throws(() => checkKey('Mod+I', {}, only('mac', 'win', 'omarchy')), /Mod and no omarchy value/);
	assert.doesNotThrow(() => checkKey('Mod+I', { omarchy: 'Enter' }, only('mac', 'win', 'omarchy')));
	assert.doesNotThrow(() => checkKey('Mod+I', {}, only('mac', 'win')));
	assert.doesNotThrow(() => checkKey('Ctrl+P', {}, only('mac', 'win', 'omarchy')));
	assert.throws(() => checkKey('', {}, only('mac')), /has no key/);
});

test('a key only the reading with every look written out sees is written, and checked, for every look', () => {
	assert.deepEqual([...writtenFor(only())], ['mac', 'win', 'omarchy']);
	assert.deepEqual([...writtenFor(only('mac'))], ['mac']);
	assert.throws(() => checkKey('Mod+C', {}, writtenFor(only())), /Mod and no omarchy value/);
});

test('a look not known fails', () => {
	assert.throws(() => checkKey('Esc', { linux: 'Esc' }, only('mac')), /names linux/);
	assert.throws(() => looksOf({ macos: '' }), /names macos/);
	assert.throws(() => looksOf({}), /names no look/);
	assert.deepEqual(looksOf({ mac: '', win: '' }), ['mac', 'win']);
});
````

- [ ] **Step 2: Run them and see them fail**

Run: `node --test src/markdown/looks.test.mjs`
Expected: FAIL, `Cannot find module '.../src/markdown/looks.mjs'`.

- [ ] **Step 3: Write `looks.mjs`**

`docs/src/markdown/looks.mjs`:

````js
// The three looks a page can be read in, and how a marked key reads in each.
//
// A page marks a key as :key[Mod+Alt+C]{omarchy="`gy`"}: the label is the
// key in every look, Mod standing for Cmd in the macOS look and Ctrl in the
// others, and mac, win or omarchy give a look a key of its own. A value in
// backticks is a vim sequence or a : command. A passage is :look[...]{omarchy}
// or a :::look{mac win} block, shown in the looks it names; it names all to
// be part of the reading with every look written out too (no JavaScript, the
// .md copies): :look[In the Omarchy look `v` selects.]{omarchy all}.

export const LOOKS = ['mac', 'win', 'omarchy'];
const NAMES = [...LOOKS, 'all'];

/** The looks a passage's attributes name, or an error for a name not known. */
export function looksOf(attributes) {
	const names = Object.keys(attributes ?? {});
	const unknown = names.filter((name) => !NAMES.includes(name));
	if (unknown.length > 0) throw new Error(`:look names ${unknown.join(', ')}, not one of ${NAMES.join(', ')}`);
	if (names.length === 0) throw new Error(':look names no look');
	return names;
}

/** The looks that see what sits inside passages naming these looks, outermost first. */
export function seenThrough(passages) {
	let seen = new Set(LOOKS);
	for (const names of passages) seen = new Set([...seen].filter((look) => names.includes(look)));
	// What only the reading with every look written out shows, no look sees.
	return seen;
}

const MOD = /(?<![\p{L}\p{N}])Mod(?=\+|$)/gu;

/** One look's key: its own value, or the label with Mod as Cmd or Ctrl. */
export function keyFor(look, label, attributes = {}) {
	const own = attributes[look];
	if (own !== undefined && own !== '') return own;
	return label.replace(MOD, look === 'mac' ? 'Cmd' : 'Ctrl');
}

const hasMod = (label) => new RegExp(MOD.source, 'u').test(label);

/**
 * Fails when the Omarchy look sees a key with Mod and the key gives it none
 * of its own: its Mod is not Ctrl often enough to take it for one.
 */
export function checkKey(label, attributes, seen) {
	if (label.trim() === '') throw new Error(':key[] has no key');
	const unknown = Object.keys(attributes ?? {}).filter((name) => !LOOKS.includes(name));
	if (unknown.length > 0) throw new Error(`:key[${label}] names ${unknown.join(', ')}, not one of ${LOOKS.join(', ')}`);
	if (seen.has('omarchy') && hasMod(label) && !attributes?.omarchy) {
		throw new Error(`:key[${label}] has Mod and no omarchy value, and the Omarchy look sees it`);
	}
}

/**
 * The looks a key is written for in the reading with every look written out:
 * those that see it, or every look for a key only that reading sees (in an
 * {all} passage), so that it reads as it would anywhere else.
 */
export const writtenFor = (seen) => (seen.size > 0 ? seen : new Set(LOOKS));

/**
 * The key as the reading with every look written out says it, for the looks
 * that see it: "Cmd/Ctrl+Alt+C (`gy` in the Omarchy look)".
 */
export function writtenKey(label, attributes = {}, seen = new Set(LOOKS)) {
	const mac = keyFor('mac', label, attributes);
	const win = keyFor('win', label, attributes);
	const omarchy = keyFor('omarchy', label, attributes);
	let main;
	if (seen.has('mac') && seen.has('win')) {
		if (mac === win) main = mac;
		else if (hasMod(label) && !attributes.mac && !attributes.win) main = label.replace(MOD, 'Cmd/Ctrl');
		else main = `${mac} on macOS, ${win} on Windows`;
	} else if (seen.has('mac')) main = mac;
	else if (seen.has('win')) main = win;
	if (!seen.has('omarchy')) return main ?? label;
	if (main === undefined) return omarchy;
	return omarchy === main ? main : `${main} (${omarchy} in the Omarchy look)`;
}

// The macOS look draws modifiers as the symbols its menus use, in their
// order, and names a few keys as a Mac keyboard does.
const MAC_MODIFIERS = [
	{ names: ['Ctrl'], symbol: '⌃', name: 'Control' },
	{ names: ['Alt', 'Option'], symbol: '⌥', name: 'Option' },
	{ names: ['Shift'], symbol: '⇧', name: 'Shift' },
	{ names: ['Cmd', 'Cmd/Ctrl', 'Mod'], symbol: '⌘', name: 'Command' },
];
const MAC_NAMES = { Enter: 'Return', Backspace: 'Delete', Delete: 'Forward Delete' };

/**
 * One combination's keys as the macOS look draws them:
 * [{ symbol: '⇧', name: 'Shift' }, { symbol: '⌘', name: 'Command' }, { key: 'C' }].
 */
export function macKeys(keys) {
	const modifiers = MAC_MODIFIERS.filter((modifier) => keys.some((key) => modifier.names.includes(key)));
	const rest = keys.filter((key) => !MAC_MODIFIERS.some((modifier) => modifier.names.includes(key)));
	return [
		...modifiers.map(({ symbol, name }) => ({ symbol, name })),
		...rest.map((key) => ({ key: MAC_NAMES[key] ?? key })),
	];
}

/** One combination's keys as the Windows and Omarchy looks draw them. */
export function otherKeys(keys) {
	return keys.map((key) => ({ key: key === 'Cmd/Ctrl' || key === 'Mod' ? 'Ctrl' : key }));
}
````

And let F13 to F19 be keys in `keys.mjs` (Keyboard shortcuts names "F1 to F19"):

````diff
diff --git a/docs/src/markdown/keys.mjs b/docs/src/markdown/keys.mjs
index 6035b375..ebb26d42 100644
--- a/docs/src/markdown/keys.mjs
+++ b/docs/src/markdown/keys.mjs
@@ -29,7 +29,7 @@ const NAMED = [
 	'Down',
 	'Left',
 	'Right',
-	'F1[0-2]',
+	'F1[0-9]',
 	'F[1-9]',
 ];
 
````

- [ ] **Step 4: Run the tests**

Run: `npm test`
Expected: PASS, every test, `keys.test.mjs`'s too.

- [ ] **Step 5: Commit**

```bash
git add docs/src/markdown/looks.mjs docs/src/markdown/looks.test.mjs docs/src/markdown/keys.mjs
git commit -m "Work out a key for each look of the website"
```

### Task 2: The Markdown copies with every look written out

**Files:**
- Create: `docs/src/markdown/written.mjs`
- Create: `docs/src/markdown/written.test.mjs`
- Modify: `docs/package.json`, `docs/package-lock.json`, `docs/src/lib/markdown.ts`, `docs/scripts/check.mjs`

- [ ] **Step 1: Make `satteri` a direct dependency**

`written.mjs` and the tests import it; today it comes in only through Astro.

Run: `npm install --save-exact satteri@0.10.5`
Expected: `package.json` gains `"satteri": "0.10.5"` and `package-lock.json` one line in the root package's dependencies:

````diff
diff --git a/docs/package-lock.json b/docs/package-lock.json
index 4d457e30..a336410e 100644
--- a/docs/package-lock.json
+++ b/docs/package-lock.json
@@ -9,6 +9,7 @@
         "@astrojs/starlight": "0.43.2",
         "astro": "7.3.6",
         "github-slugger": "2.0.0",
+        "satteri": "0.10.5",
         "sharp": "0.35.3",
         "starlight-links-validator": "0.27.1"
       }
diff --git a/docs/package.json b/docs/package.json
index 0a73ed7a..201cb070 100644
--- a/docs/package.json
+++ b/docs/package.json
@@ -14,6 +14,7 @@
     "@astrojs/starlight": "0.43.2",
     "astro": "7.3.6",
     "github-slugger": "2.0.0",
+    "satteri": "0.10.5",
     "sharp": "0.35.3",
     "starlight-links-validator": "0.27.1"
   }
````

- [ ] **Step 2: Write the tests**

`docs/src/markdown/written.test.mjs`:

````js
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { writtenOut } from './written.mjs';

test('the .md copy writes every marker out', () => {
	assert.equal(
		writtenOut('Open it with :key[Mod+Alt+C]{omarchy="`gy`"} and pick.\n'),
		'Open it with Cmd/Ctrl+Alt+C (`gy` in the Omarchy look) and pick.\n',
	);
	assert.equal(
		writtenOut(':look[On macOS and Windows,]{all} :key[Mod+C]{omarchy="`y`"} copies. :look[In the Omarchy look `v` selects.]{omarchy all}\n'),
		'On macOS and Windows, Cmd/Ctrl+C (`y` in the Omarchy look) copies. In the Omarchy look `v` selects.\n',
	);
	// A passage that does not name all is for a look chosen only.
	assert.equal(writtenOut('Hold :look[Mod or Alt]{all}:look[:key[Cmd] or :key[Alt]]{mac}.\n'), 'Hold Mod or Alt.\n');
	assert.equal(writtenOut('A.\n\n:::look{omarchy}\nB.\n:::\n\nC.\n'), 'A.\n\nC.\n');
	assert.equal(
		writtenOut('Intro.\n\n:::look{mac win all}\n## Tables\n\nPress :key[Mod+F].\n\n| Keys | Do |\n| --- | --- |\n| Mod+F | Filter |\n\n:::\n\nAfter.\n'),
		'Intro.\n\n## Tables\n\nPress Cmd/Ctrl+F.\n\n| Keys | Do |\n| --- | --- |\n| Mod+F | Filter |\n\nAfter.\n',
	);
	// A key's [ is escaped in the marker and plain in the copy.
	assert.equal(writtenOut(':key[Mod+Shift+\\[]{omarchy="Ctrl+Shift+["}'), 'Cmd/Ctrl+Shift+[ (Ctrl+Shift+[ in the Omarchy look)');
	assert.equal(writtenOut('No markers: 10:30, a :w command.\n'), 'No markers: 10:30, a :w command.\n');
	// Line ends written as on Windows.
	assert.equal(writtenOut('A.\r\n\r\n:::look{omarchy}\r\nB.\r\n:::\r\n\r\nC.\r\n'), 'A.\r\n\r\nC.\r\n');
});

test('the .md copy fails where the page would', () => {
	// The page's own error is only logged; this one, in the copies' route, fails the build.
	assert.throws(() => writtenOut('Press :key[Mod+F].\n'), /Mod and no omarchy value/);
	assert.throws(() => writtenOut(':look[Hold :key[Mod+C].]{all}\n'), /Mod and no omarchy value/);
	assert.throws(() => writtenOut('## Press :key[Esc]\n'), /:key in a heading/);
});
````

- [ ] **Step 3: Run them and see them fail**

Run: `node --test src/markdown/written.test.mjs`
Expected: FAIL, `Cannot find module '.../src/markdown/written.mjs'`.

- [ ] **Step 4: Write `written.mjs`**

`docs/src/markdown/written.mjs`:

````js
// A page's Markdown with every look written out, for the .md copies,
// llms.txt and llms-full.txt: each :key as writtenKey says it, each :look
// passage that names all as its own words, the marker gone, and the other
// passages left out. The page itself shows the same words while no look is
// chosen (directives.mjs).

import { markdownToMdast } from 'satteri';
import { checkKey, looksOf, seenThrough, writtenFor, writtenKey } from './looks.mjs';

const FEATURES = { directive: true, gfm: true };
const isLook = (node) => (node.type === 'textDirective' || node.type === 'containerDirective') && node.name === 'look';
const isKey = (node) => node.type === 'textDirective' && node.name === 'key';
const textOf = (node) => (node.value !== undefined ? node.value : (node.children ?? []).map(textOf).join(''));

/** The directives at the top of a node's subtree, the ones not inside another. */
function outermost(node) {
	return (node.children ?? []).flatMap((child) => {
		if (isLook(child) || isKey(child)) {
			if (node.type === 'heading') throw new Error(`:${child.name} in a heading`);
			return [child];
		}
		return outermost(child);
	});
}

/**
 * The source between `from` and `to` with each marker in `nodes` written out.
 * It checks each key as directives.mjs does: an error there is logged and
 * leaves the page empty, while one here, in the .md copies' route, fails the
 * build.
 */
function rewrite(source, from, to, nodes, passages) {
	let result = '';
	let at = from;
	for (const node of nodes) {
		const start = node.position.start.offset;
		const end = node.position.end.offset;
		result += source.slice(at, start);
		if (isKey(node)) {
			const looks = writtenFor(seenThrough(passages));
			checkKey(textOf(node), node.attributes ?? {}, looks);
			result += writtenKey(textOf(node), node.attributes ?? {}, looks);
		} else {
			const inner = node.children ?? [];
			const names = looksOf(node.attributes);
			// A passage that does not name all is for a look chosen, not for this reading.
			if (inner.length > 0 && names.includes('all')) {
				const looks = [...passages, names];
				const innerFrom = inner[0].position.start.offset;
				const innerTo = inner[inner.length - 1].position.end.offset;
				result += rewrite(source, innerFrom, innerTo, outermost(node), looks);
			}
		}
		at = end;
		if (isLook(node) && node.type === 'containerDirective' && !looksOf(node.attributes).includes('all')) {
			// A block left out takes its blank lines with it.
			while (/^\r?\n/.test(source.slice(at)) && /\r?\n\r?\n$/.test(result)) at += source[at] === '\r' ? 2 : 1;
		}
	}
	return result + source.slice(at, to);
}

/** The page's Markdown with its look markers written out. */
export function writtenOut(source) {
	if (!/:(?:key|look)\b/.test(source)) return source;
	const tree = markdownToMdast(source, { features: FEATURES });
	return rewrite(source, 0, source.length, outermost(tree), []);
}
````

- [ ] **Step 5: Use it for the copies, and check the built site**

`check.mjs` fails on a marker left as text in a page, a copy or `llms*.txt`; on a page (but the 404 page) whose content is empty, which is what Astro leaves when a Markdown plugin's error is only logged; and on a `:::` line drawn as a table cell or a paragraph, which is what a closing `:::` with no blank line after a table leaves.

````diff
diff --git a/docs/scripts/check.mjs b/docs/scripts/check.mjs
index 0abb3db0..4a0c64ee 100644
--- a/docs/scripts/check.mjs
+++ b/docs/scripts/check.mjs
@@ -91,6 +91,29 @@ for (const [old, map] of Object.entries(moved)) {
 	}
 }
 
+// A look marker (src/markdown/directives.mjs) is HTML in a page and words in
+// the Markdown copies (src/markdown/written.mjs). One left as it is was not
+// read as one: a typo in its name, a table that swallowed a ::: line, or
+// a label broken over two lines, which leaves its {omarchy=...} as text.
+const MARKER = /:key\[|:look\[|:::look\b|\{(?:mac|win|omarchy|all)\b/;
+// A ::: a table swallowed shows as a cell (or a paragraph) of colons. The
+// .md copies keep their asides' ::: lines, so only the pages are looked at.
+const SWALLOWED = /<(?:td|p)>:{3,}/;
+for (const file of files.filter((file) => /\.(html|md|txt)$/.test(file))) {
+	const text = readFileSync(join(dist, file), 'utf8');
+	if (MARKER.test(text)) fail(`${file}: a :key or :look marker is left as it is`);
+	if (file.endsWith('.html') && SWALLOWED.test(text)) fail(`${file}: a ::: line is a table's cell or a paragraph`);
+}
+
+// A Markdown plugin's error (src/markdown/) is logged, and the page built
+// with nothing in it: every page has its text (Starlight's 404 page draws
+// its own).
+for (const page of pages.filter((file) => file !== '404.html')) {
+	if (/<div class="sl-markdown-content">\s*<\/div>/.test(readFileSync(join(dist, page), 'utf8'))) {
+		fail(`${page}: the page has no text; the build logged why`);
+	}
+}
+
 // docs/ also holds the project's specs and plans. They are not the website.
 if (files.some((file) => file.startsWith('superpowers'))) fail('docs/superpowers was published');
 
diff --git a/docs/src/lib/markdown.ts b/docs/src/lib/markdown.ts
index 72bd1b75..b43f2210 100644
--- a/docs/src/lib/markdown.ts
+++ b/docs/src/lib/markdown.ts
@@ -1,6 +1,7 @@
 // The pages as Markdown, for the .md copies, llms.txt and llms-full.txt.
 
 import { getCollection, type CollectionEntry } from 'astro:content';
+import { writtenOut } from '../markdown/written.mjs';
 import { sidebar } from '../sidebar.mjs';
 
 export type Page = CollectionEntry<'docs'>;
@@ -30,12 +31,12 @@ export function url(page: Page): string {
 }
 
 /**
- * The page's own text. The home page's MDX parts (its imports, the feature
- * cards and the footer) are left out, as the Jekyll site's copy had none.
+ * The page's own text, with every look written out (src/markdown/written.mjs).
+ * The home page's MDX parts (its imports, the feature cards and the footer)
+ * are left out, as the Jekyll site's copy had none.
  */
 export function body(page: Page): string {
-	return (page.body ?? '')
-		.replace(/\r\n/g, '\n')
+	return writtenOut((page.body ?? '').replace(/\r\n/g, '\n'))
 		.replace(/^import .*\n/gm, '')
 		.replace(/^<CardGrid>\n[\s\S]*?^<\/CardGrid>\n/m, '')
 		.replace(/^<footer class="home-footer">\n[\s\S]*?^<\/footer>\n?/m, '')
````

- [ ] **Step 6: Run the tests and the check**

Run: `npm run check`
Expected: PASS: every test, the build, then `check: 24 pages`. No page has a marker yet, so the site is as it was.

- [ ] **Step 7: Commit**

```bash
git add docs/package.json docs/package-lock.json docs/src/markdown/written.mjs docs/src/markdown/written.test.mjs docs/src/lib/markdown.ts docs/scripts/check.mjs
git commit -m "Write every look out in the website's Markdown copies"
```

### Task 3: The switch

**Files:**
- Create: `docs/src/components/LookSwitch.astro`, `docs/src/components/ThemeSelect.astro`, `docs/src/components/ThemeProvider.astro`
- Modify: `docs/astro.config.mjs`, `docs/src/styles/tabletist.css`

No test: the switch's look is checked by eye (Task 5), never in a test.

- [ ] **Step 1: The switch**

`docs/src/components/LookSwitch.astro`:

````astro
---
// The look switch: which of the three looks, macOS, Windows or Omarchy, the
// pages show keys and text for (src/markdown/looks.mjs). ThemeSelect.astro
// puts it in the header and in the menu's footer on a narrow screen.
// ThemeProvider.astro sets the look before the page is drawn; a click here
// changes it on <html data-look>, which tabletist.css reads, and keeps it
// for every page. Without JavaScript it is hidden and the pages read with
// every look written out.
const looks = [
	{ value: 'mac', label: 'macOS' },
	{ value: 'win', label: 'Windows' },
	{ value: 'omarchy', label: 'Omarchy' },
];
---

<tabletist-look-switch class="look-switch" title="Show the keys and text of one look">
	<fieldset>
		<legend class="sr-only">Look</legend>
		<svg class="look-switch-icon" width="16" height="16" viewBox="0 0 18 18" aria-hidden="true">
			<rect x="1.5" y="4" width="15" height="10" rx="2" fill="none" stroke="currentColor" stroke-width="1.4"></rect>
			<path d="M4.5 7h1M8.5 7h1M12.5 7h1M5 11h8" stroke="currentColor" stroke-width="1.4"></path>
		</svg>
		{
			looks.map(({ value, label }) => (
				<label>
					<input type="radio" value={value} autocomplete="off" />
					<span>{label}</span>
				</label>
			))
		}
	</fieldset>
</tabletist-look-switch>

<script>
	const KEY = 'tabletist-look';
	const LOOKS = ['mac', 'win', 'omarchy'];

	/** Hides the "On this page" entries whose heading this look does not show. */
	function followToc() {
		for (const link of document.querySelectorAll<HTMLAnchorElement>('starlight-toc a, mobile-starlight-toc a')) {
			let id = link.hash.slice(1);
			try {
				id = decodeURIComponent(id);
			} catch {
				// A malformed hash is looked up as it is written.
			}
			const heading = id ? document.getElementById(id) : null;
			const hidden = heading !== null && heading.closest('[data-looks]') !== null && heading.getClientRects().length === 0;
			const item = link.closest('li');
			if (item) item.style.display = hidden ? 'none' : '';
		}
	}

	function show(look: string) {
		document.documentElement.dataset.look = look;
		for (const input of document.querySelectorAll<HTMLInputElement>('tabletist-look-switch input')) {
			input.checked = input.value === look;
		}
		followToc();
	}

	let switches = 0;

	class LookSwitch extends HTMLElement {
		connectedCallback() {
			// Each copy (the header's, the menu's) is a radio group of its own.
			const name = `tabletist-look-${switches++}`;
			for (const input of this.querySelectorAll<HTMLInputElement>('input')) {
				input.name = name;
				input.checked = input.value === document.documentElement.dataset.look;
				input.addEventListener('change', () => {
					if (!input.checked || !LOOKS.includes(input.value)) return;
					try {
						localStorage.setItem(KEY, input.value);
					} catch {
						// Without storage the choice lasts for this page.
					}
					show(input.value);
				});
			}
		}
	}
	customElements.define('tabletist-look-switch', LookSwitch);
	followToc();
</script>
````

`docs/src/components/ThemeSelect.astro`, which puts it before Starlight's theme menu, in the header and in the menu's footer:

````astro
---
// Starlight's theme menu, with the look switch before it: in the header,
// and in the menu's footer on a narrow screen.
import Default from '@astrojs/starlight/components/ThemeSelect.astro';
import LookSwitch from './LookSwitch.astro';
---

<LookSwitch />
<Default />
````

`docs/src/components/ThemeProvider.astro`, which sets the look before the page is drawn:

````astro
---
// Starlight's theme script, then the look's: before the page is drawn, the
// look chosen on an earlier page (LookSwitch.astro), or a guess from the
// system: a Mac, an iPhone or an iPad gets macOS, Windows gets Windows,
// Linux gets Omarchy (Tabletist's look there), and anything else macOS.
// Without JavaScript no look is set, and the pages read with every look
// written out.
import Default from '@astrojs/starlight/components/ThemeProvider.astro';
---

<Default />
<script is:inline>
	(() => {
		const LOOKS = ['mac', 'win', 'omarchy'];
		let look = null;
		try {
			look = localStorage.getItem('tabletist-look');
		} catch {
			// Storage refused: guess, for this page.
		}
		if (!LOOKS.includes(look)) {
			const platform = navigator.userAgentData?.platform || navigator.platform || '';
			if (/win/i.test(platform)) look = 'win';
			else if (/linux/i.test(platform) && !/android/i.test(navigator.userAgent)) look = 'omarchy';
			else look = 'mac';
		}
		document.documentElement.dataset.look = look;
	})();
</script>
````

- [ ] **Step 2: Use the overrides, and style the switch and the looks**

````diff
diff --git a/docs/astro.config.mjs b/docs/astro.config.mjs
index f6e900a1..32485ae2 100644
--- a/docs/astro.config.mjs
+++ b/docs/astro.config.mjs
@@ -28,6 +28,10 @@ export default defineConfig({
 			components: {
 				// Adds the Simple Analytics image for visits without JavaScript.
 				Footer: './src/components/Footer.astro',
+				// The look switch (LookSwitch.astro) before the theme menu, and
+				// the script that sets the look before the page is drawn.
+				ThemeSelect: './src/components/ThemeSelect.astro',
+				ThemeProvider: './src/components/ThemeProvider.astro',
 			},
 			head: [
 				// Simple Analytics: cookie-free visit counts, in igor.works'
diff --git a/docs/src/styles/tabletist.css b/docs/src/styles/tabletist.css
index 99f565ab..0e585143 100644
--- a/docs/src/styles/tabletist.css
+++ b/docs/src/styles/tabletist.css
@@ -224,3 +224,98 @@
 		grid-template-columns: repeat(3, minmax(0, 1fr));
 	}
 }
+
+/* The look switch (src/components/LookSwitch.astro): three radio buttons
+   drawn as one pill, the chosen one filled as the sidebar marks the page
+   you are on. Without JavaScript no look is set, and it is hidden. */
+:root:not([data-look]) .look-switch {
+	display: none;
+}
+.look-switch fieldset {
+	display: inline-flex;
+	align-items: center;
+	gap: 0.375rem;
+	margin: 0;
+	padding: 0;
+	border: 0;
+	color: var(--sl-color-gray-3);
+}
+.look-switch label {
+	position: relative;
+	display: inline-flex;
+}
+.look-switch label:first-of-type {
+	margin-inline-start: 0.125rem;
+}
+.look-switch input {
+	position: absolute;
+	inset: 0;
+	opacity: 0;
+	margin: 0;
+	cursor: pointer;
+}
+.look-switch label span {
+	display: inline-flex;
+	align-items: center;
+	height: 1.625rem;
+	padding: 0 0.625rem;
+	border-radius: 999px;
+	font-size: var(--sl-text-sm);
+	color: var(--sl-color-gray-2);
+}
+.look-switch label:hover span {
+	color: var(--sl-color-white);
+	background: var(--sl-color-gray-6);
+}
+.look-switch input:checked + span {
+	/* No bolder weight: the pill keeps its width as the choice moves. */
+	color: var(--sl-color-text-accent);
+	background: var(--sl-color-accent-low);
+}
+.look-switch input:focus-visible + span {
+	outline: 2px solid var(--sl-color-accent);
+	outline-offset: 2px;
+}
+.look-switch .look-switch-icon {
+	flex: none;
+}
+/* The three as one pill: a hairline around them. */
+.look-switch fieldset {
+	position: relative;
+}
+.look-switch fieldset::after {
+	content: '';
+	position: absolute;
+	inset: -2px -2px -2px calc(16px + 0.375rem - 2px);
+	border: 1px solid var(--sl-color-gray-5);
+	border-radius: 999px;
+	pointer-events: none;
+}
+/* In the menu's footer on a narrow screen, first, on a line of its own. */
+.mobile-preferences .look-switch {
+	order: -1;
+	flex-basis: 100%;
+	padding-block: 0.75rem 0.25rem;
+}
+
+/* What the look chosen shows (src/markdown/directives.mjs): the passages
+   that name it, and its keys. With no look chosen, the passages that name
+   all, and the keys as every look writes them. */
+:root:not([data-look]) [data-looks]:not([data-looks~='all']),
+:root[data-look='mac'] [data-looks]:not([data-looks~='mac']),
+:root[data-look='win'] [data-looks]:not([data-looks~='win']),
+:root[data-look='omarchy'] [data-looks]:not([data-looks~='omarchy']) {
+	display: none;
+}
+
+/* Keys in a sentence are caps too, and a combination never wraps. */
+.sl-markdown-content .look-key {
+	white-space: nowrap;
+}
+.sl-markdown-content .look-key [data-looks='all'] {
+	white-space: normal;
+}
+/* The macOS look's caps sit side by side, with no + between. */
+.sl-markdown-content kbd.mac > kbd + kbd {
+	margin-inline-start: 0.125em;
+}
````

- [ ] **Step 3: Build and check**

Run: `npm run check`
Expected: PASS, `check: 24 pages`. No page has a marker yet: the switch is drawn and remembered, and the pages read as before.

- [ ] **Step 4: Commit**

```bash
git add docs/src/components/LookSwitch.astro docs/src/components/ThemeSelect.astro docs/src/components/ThemeProvider.astro docs/astro.config.mjs docs/src/styles/tabletist.css
git commit -m "Add a look switch to the website's header"
```

### Task 4: The markers as HTML, key tables per look, and Keyboard shortcuts marked

**Files:**
- Create: `docs/src/markdown/caps.mjs`
- Create: `docs/src/markdown/directives.mjs`
- Create: `docs/src/markdown/directives.test.mjs`
- Modify: `docs/src/markdown/tables.mjs`, `docs/src/markdown/integration.mjs`, `docs/src/content/docs/keyboard-shortcuts.md`, `AGENTS.md`

- [ ] **Step 1: Write the tests**

`docs/src/markdown/directives.test.mjs`:

````js
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { markdownToHtml } from 'satteri';
import { directivesPlugin } from './directives.mjs';
import { tablesPlugin } from './tables.mjs';

// A page's HTML as the site builds it, with the look markers and key tables.
const html = async (markdown) => {
	const result = await markdownToHtml(markdown, {
		features: { directive: true, gfm: true },
		mdastPlugins: [directivesPlugin({})],
		hastPlugins: [tablesPlugin],
	});
	return (result.html ?? result).trim();
};

// The HTML of the span for these looks, or undefined when there is none.
const variant = (page, looks) => {
	const match = new RegExp(`<span class="look-variant" data-looks="${looks}" data-pagefind-ignore="">(.*?)</span>(?=<span class="look-variant"|</span>)`).exec(page);
	return match ? match[1] : undefined;
};

const MAC_OPTION = '<kbd title="Option"><span aria-hidden="true">⌥</span><span class="sr-only">Option</span></kbd>';
const MAC_COMMAND = '<kbd title="Command"><span aria-hidden="true">⌘</span><span class="sr-only">Command</span></kbd>';
const MAC_SHIFT = '<kbd title="Shift"><span aria-hidden="true">⇧</span><span class="sr-only">Shift</span></kbd>';

test('a key reads as every look writes it, then as each look draws it', async () => {
	const page = await html('Open it with :key[Mod+Alt+C]{omarchy="`gy`"} and pick.');
	assert.match(page, /<span class="look-key"><span data-looks="all">Cmd\/Ctrl\+Alt\+C \(<code>gy<\/code> in the Omarchy look\)<\/span>/);
	assert.equal(variant(page, 'mac'), `<kbd class="mac">${MAC_OPTION}${MAC_COMMAND}<kbd>C</kbd></kbd>`);
	assert.equal(variant(page, 'win'), '<kbd><kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>C</kbd></kbd>');
	// A vim sequence is one cap, as the Omarchy look's key tables draw it.
	assert.equal(variant(page, 'omarchy'), '<kbd><kbd>gy</kbd></kbd>');
});

test('looks that draw a key alike share one span, and the macOS look draws its own', async () => {
	const page = await html('Press :key[Esc].');
	assert.equal(variant(page, 'mac'), '<kbd class="mac"><kbd>Esc</kbd></kbd>');
	assert.equal(variant(page, 'win omarchy'), '<kbd><kbd>Esc</kbd></kbd>');
	assert.equal((page.match(/look-variant/g) ?? []).length, 2);
});

test('a key the macOS look names its own way keeps its name in the other looks', async () => {
	const page = await html('| Keys | Do |\n| --- | --- |\n| Arrows, Enter | Pick |\n| Ctrl+Shift+C | Open |');
	assert.equal(variant(page, 'mac'), 'Arrows, <kbd class="mac"><kbd>Return</kbd></kbd>');
	assert.equal(variant(page, 'win omarchy'), 'Arrows, <kbd><kbd>Enter</kbd></kbd>');
	assert.match(page, /data-looks="win omarchy" data-pagefind-ignore=""><kbd><kbd>Ctrl<\/kbd>\+<kbd>Shift<\/kbd>\+<kbd>C<\/kbd><\/kbd>/);
});

test('a key in a passage is drawn only for the looks that see it', async () => {
	const page = await html(':look[Press :key[Mod+F] to filter.]{mac win all}');
	assert.match(page, /^<p><span class="look-text" data-looks="mac win all">Press <span class="look-key"><span data-looks="all">Cmd\/Ctrl\+F<\/span>/);
	assert.equal(variant(page, 'omarchy'), undefined);
	assert.equal((page.match(/look-variant/g) ?? []).length, 2);
});

test('a passage block is a div for its looks', async () => {
	const page = await html(':::look{omarchy}\nThe Omarchy look has keys of its own.\n:::');
	assert.equal(page, '<div class="look-text" data-looks="omarchy"><p>The Omarchy look has keys of its own.</p></div>');
});

test('a key table draws its keys for each look that sees it', async () => {
	const page = await html(':::look{mac win}\n| Keys | Do |\n| --- | --- |\n| Mod+Shift+C, Esc | Copy |\n\n:::');
	assert.match(page, /<td><span class="look-key"><span data-looks="all"><kbd><kbd>Mod<\/kbd>\+<kbd>Shift<\/kbd>\+<kbd>C<\/kbd><\/kbd>, <kbd><kbd>Esc<\/kbd><\/kbd><\/span>/);
	assert.equal(variant(page, 'mac'), `<kbd class="mac">${MAC_SHIFT}${MAC_COMMAND}<kbd>C</kbd></kbd>, <kbd class="mac"><kbd>Esc</kbd></kbd>`);
	assert.equal(variant(page, 'win'), '<kbd><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd></kbd>, <kbd><kbd>Esc</kbd></kbd>');
	assert.equal(variant(page, 'omarchy'), undefined);
});

test('a key cell with no keys stays as it is', async () => {
	const page = await html('| Keys | Do |\n| --- | --- |\n| Click a row’s number | Select it |');
	assert.match(page, /<td>Click a row’s number<\/td>/);
});

test('a Mod the Omarchy look sees, and a look not known, fail the build', async () => {
	await assert.rejects(html('Press :key[Mod+F].'), /Mod and no omarchy value/);
	await assert.rejects(html('| Keys | Do |\n| --- | --- |\n| Mod+F | Filter |'), /Mod and no omarchy value/);
	await assert.rejects(html(':look[Hi]{linux}'), /names linux/);
	// What only the reading with every look written out shows is written for every look.
	await assert.rejects(html(':look[Hold :key[Mod+C] to copy.]{all}'), /Mod and no omarchy value/);
});

test('a marker in a heading fails the build', async () => {
	await assert.rejects(html('## Press :key[Esc] to close'), /:key in a heading/);
	await assert.rejects(html('## Keys :look[for macOS]{mac}'), /:look in a heading/);
});
````

- [ ] **Step 2: Run them and see them fail**

Run: `node --test src/markdown/directives.test.mjs`
Expected: FAIL, `Cannot find module '.../src/markdown/directives.mjs'`.

- [ ] **Step 3: Write `caps.mjs` and `directives.mjs`**

`docs/src/markdown/caps.mjs`:

````js
// Keys as keycaps, as HTML (hast) nodes: one <kbd> per combination holding a
// <kbd> per key, as HTML writes a combination. Key tables (tables.mjs) and
// marked keys (directives.mjs) draw theirs here, for every look and for the
// reading with every look written out.

import { LOOKS, keyFor, macKeys, otherKeys } from './looks.mjs';
import { splitCode, splitKeys } from './keys.mjs';

export const element = (tagName, properties, children) => ({ type: 'element', tagName, properties, children });
export const text = (value) => ({ type: 'text', value });

/** <kbd><kbd>Ctrl</kbd>+<kbd>P</kbd></kbd>, keys as the page writes them. */
function writtenCaps(keys) {
	const children = keys.flatMap((key, index) => [...(index > 0 ? [text('+')] : []), element('kbd', {}, [text(key)])]);
	return element('kbd', {}, children);
}

/** A cap for each key as a look draws it: the Mac's side by side, the others joined by +. */
function lookCaps(look, keys) {
	if (look === 'mac') {
		const caps = macKeys(keys).map((key) =>
			key.symbol
				? element('kbd', { title: key.name }, [
						element('span', { ariaHidden: 'true' }, [text(key.symbol)]),
						element('span', { className: ['sr-only'] }, [text(key.name)]),
					])
				: element('kbd', {}, [text(key.key)]),
		);
		return element('kbd', { className: ['mac'] }, caps);
	}
	return writtenCaps(otherKeys(keys).map((key) => key.key));
}

/** Parts of keys.mjs as nodes, the keys drawn by `caps`. */
function partsToNodes(parts, caps) {
	return parts.map((part) =>
		part.keys ? caps(part.keys) : part.code !== undefined ? element('code', {}, [text(part.code)]) : text(part.text),
	);
}

/** A cell's or a key's text as nodes, with its keys as caps written as they are. */
export function writtenNodes(value) {
	return partsToNodes(splitKeys(value), writtenCaps);
}

/** A code span's text as nodes, its keys as caps written as they are. */
export function writtenCodeNodes(value) {
	return partsToNodes(splitCode(value), writtenCaps);
}

const BACKTICKED = /^`([^`]+)`$/;

/** A key's value as one look draws it: a combination, a vim sequence or a : command. */
export function lookNodes(look, value) {
	const code = BACKTICKED.exec(value);
	const caps = (keys) => lookCaps(look, keys);
	return code ? partsToNodes(splitCode(code[1]), caps) : partsToNodes(splitKeys(value), caps);
}

/**
 * Text with `code` spans in it as nodes: "Cmd/Ctrl+Alt+C (`gy` in the
 * Omarchy look)". In a key table (`caps`) its keys are caps, as the table's
 * other keys are.
 */
export function inlineNodes(value, caps = false) {
	return value
		.split(/(`[^`]+`)/)
		.filter((piece) => piece !== '')
		.flatMap((piece) => {
			const code = BACKTICKED.test(piece) ? piece.slice(1, -1) : undefined;
			if (caps) return code !== undefined ? writtenCodeNodes(code) : writtenNodes(piece);
			return [code !== undefined ? element('code', {}, [text(code)]) : text(piece)];
		});
}

/**
 * A key for every look that sees it: the reading with every look written out
 * (`written`, nodes) in a span for no look chosen, then a span per key the
 * looks draw. tabletist.css shows the one for the look chosen.
 */
export function lookKey(label, attributes, seen, written) {
	// Looks that draw the key alike share a span: the macOS look draws it
	// its own way even where its key is written as another look's.
	const groups = [];
	for (const look of LOOKS.filter((look) => seen.has(look))) {
		const nodes = lookNodes(look, keyFor(look, label, attributes));
		const drawn = JSON.stringify(nodes);
		const group = groups.find((group) => group.drawn === drawn);
		if (group) group.looks.push(look);
		else groups.push({ looks: [look], drawn, nodes });
	}
	const spans = groups.map(({ looks, nodes }) =>
		element('span', { className: ['look-variant'], dataLooks: looks.join(' '), dataPagefindIgnore: '' }, nodes),
	);
	return element('span', { className: ['look-key'] }, [element('span', { dataLooks: 'all' }, written), ...spans]);
}
````

`docs/src/markdown/directives.mjs`:

````js
// The look markers of a page (looks.mjs says what they mean) as HTML:
//
// - :key[Mod+I]{omarchy="Enter"} is a span holding the key as the reading
//   with every look written out says it, then a span per key the looks
//   draw, as keycaps (caps.mjs);
// - :look[...]{omarchy all} is a span, and :::look{mac win} a div, marked
//   with the looks they are for.
//
// tabletist.css shows what names the look chosen (LookSwitch.astro), and
// what names all while none is. A key with Mod that the Omarchy look
// sees and gives no key of its own, or a look not known, fails the build.

import { inlineNodes, lookKey } from './caps.mjs';
import { checkKey, looksOf, seenThrough, writtenFor, writtenKey } from './looks.mjs';

const isLook = (node) => (node.type === 'textDirective' || node.type === 'containerDirective') && node.name === 'look';

/** Whether a node sits in a table's cell. */
function inCell(node, ctx) {
	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) if (parent.type === 'tableCell') return true;
	return false;
}

/**
 * Fails for a marker in a heading: its words would go into the heading's
 * anchor and its "On this page" entry once for every look.
 */
function checkPlace(node, ctx) {
	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) {
		if (parent.type === 'heading') throw new Error(`:${node.name} in a heading`);
	}
}

/** The looks of each passage a node sits in, outermost first. */
function passagesAround(node, ctx) {
	const passages = [];
	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) {
		if (isLook(parent)) passages.unshift(looksOf(parent.attributes));
	}
	return passages;
}

/** The plugin for one page; `where` names the page in a build error. */
export function directivesPlugin({ fileURL } = {}) {
	const where = fileURL ? `${fileURL.pathname.split('/').pop()}: ` : '';
	const fail = (error) => {
		throw new Error(`${where}${error.message}`);
	};
	return {
		name: 'tabletist-looks',
		textDirective(node, ctx) {
			if (node.name === 'look') return passage(node, ctx, 'span');
			if (node.name !== 'key') return;
			const label = ctx.textContent(node);
			const attributes = node.attributes ?? {};
			let seen;
			try {
				checkPlace(node, ctx);
				seen = seenThrough(passagesAround(node, ctx));
				checkKey(label, attributes, writtenFor(seen));
			} catch (error) {
				fail(error);
			}
			const written = writtenKey(label, attributes, writtenFor(seen));
			// In a key table, the reading with every look written out has caps too.
			const key = lookKey(label, attributes, seen, inlineNodes(written, inCell(node, ctx)));
			ctx.replaceNode(node, {
				type: 'lookKey',
				data: { hName: 'span', hProperties: key.properties, hChildren: key.children },
				children: [],
			});
		},
		containerDirective(node, ctx) {
			if (node.name === 'look') return passage(node, ctx, 'div');
		},
	};

	function passage(node, ctx, tagName) {
		let looks;
		try {
			checkPlace(node, ctx);
			looks = looksOf(node.attributes);
		} catch (error) {
			fail(error);
		}
		ctx.setProperty(node, 'data', {
			hName: tagName,
			hProperties: { className: ['look-text'], dataLooks: looks.join(' ') },
		});
	}
}
````

- [ ] **Step 4: Draw key cells per look, and register the plugin**

````diff
diff --git a/docs/src/markdown/integration.mjs b/docs/src/markdown/integration.mjs
index 8858d4ec..a4e6ab1f 100644
--- a/docs/src/markdown/integration.mjs
+++ b/docs/src/markdown/integration.mjs
@@ -1,6 +1,7 @@
 // Adds the site's own Markdown transforms to Astro's Markdown processor,
 // Sätteri, the way Starlight adds its asides and heading links.
 
+import { directivesPlugin } from './directives.mjs';
 import { shotsPlugin } from './shots.mjs';
 import { tablesPlugin } from './tables.mjs';
 
@@ -10,12 +11,16 @@ export function tabletistMarkdown() {
 		hooks: {
 			'astro:config:setup': ({ config }) => {
 				const plugins = config.markdown?.processor?.options?.hastPlugins;
-				if (!Array.isArray(plugins)) {
+				const mdastPlugins = config.markdown?.processor?.options?.mdastPlugins;
+				if (!Array.isArray(plugins) || !Array.isArray(mdastPlugins)) {
 					throw new Error('tabletist-markdown: the Markdown processor is not Sätteri, which these transforms are written for');
 				}
 				// First, so that starlight-links-validator, which Starlight registers
 				// earlier, sees the option rows' anchors.
 				plugins.unshift(tablesPlugin, shotsPlugin);
+				// First, so that the look markers are HTML before Starlight turns
+				// the directives it does not know back into text.
+				mdastPlugins.unshift(directivesPlugin);
 			},
 		},
 	};
diff --git a/docs/src/markdown/tables.mjs b/docs/src/markdown/tables.mjs
index adf1cfee..ba33f1c0 100644
--- a/docs/src/markdown/tables.mjs
+++ b/docs/src/markdown/tables.mjs
@@ -8,7 +8,9 @@
 // - A key column (Keys, Press) has its keys drawn as keycaps.
 
 import GithubSlugger from 'github-slugger';
-import { splitCode, splitKeys } from './keys.mjs';
+import { lookKey, writtenCodeNodes, writtenNodes } from './caps.mjs';
+import { splitKeys } from './keys.mjs';
+import { checkKey, looksOf, seenThrough, writtenFor } from './looks.mjs';
 
 const OPTION_HEADERS = [
 	['Option', 'Key', 'Menu'],
@@ -32,34 +34,36 @@ function copy(node) {
 	};
 }
 
-const element = (tagName, properties, children) => ({ type: 'element', tagName, properties, children });
-const text = (value) => ({ type: 'text', value });
-
-/** One combination: <kbd><kbd>Ctrl</kbd>+<kbd>P</kbd></kbd>, as HTML writes one. */
-function keycaps(keys) {
-	const children = keys.flatMap((key, index) => [
-		...(index > 0 ? [text('+')] : []),
-		element('kbd', {}, [text(key)]),
-	]);
-	return element('kbd', {}, children);
-}
-
-function partsToNodes(parts) {
-	return parts.map((part) =>
-		part.keys ? keycaps(part.keys) : part.code !== undefined ? element('code', {}, [text(part.code)]) : text(part.text),
-	);
-}
-
-/** A key cell's children, with its keys as keycaps. */
-function keyCell(cell) {
+/**
+ * A key cell's children: its text as keys for every look that sees the
+ * table (`seen`), its code spans as keycaps, and anything else, such as a
+ * marked key, as it is.
+ */
+function keyCell(cell, seen) {
 	const children = cell.children.flatMap((child) => {
-		if (child.type === 'text') return partsToNodes(splitKeys(child.value));
-		if (isElement(child, 'code')) return partsToNodes(splitCode(textOf(child)));
+		if (child.type === 'text') {
+			if (!splitKeys(child.value).some((part) => part.keys)) return [copy(child)];
+			checkKey(child.value, {}, writtenFor(seen));
+			return [lookKey(child.value, {}, seen, writtenNodes(child.value))];
+		}
+		if (isElement(child, 'code')) return writtenCodeNodes(textOf(child));
 		return [copy(child)];
 	});
 	return { ...copy(cell), children };
 }
 
+/** The looks that see a node, by the passages (directives.mjs) it sits in. */
+function seenAt(node, ctx) {
+	const passages = [];
+	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) {
+		const looks = parent.properties?.dataLooks;
+		if (parent.type === 'element' && (parent.properties?.className ?? []).includes('look-text') && looks) {
+			passages.unshift(looksOf(Object.fromEntries(String(looks).split(' ').map((look) => [look, '']))));
+		}
+	}
+	return seenThrough(passages);
+}
+
 // A table drawn with display: block or flex is no longer a table to some
 // screen readers (WebKit's), so the option list says what each part is.
 const ROLES = { table: 'table', thead: 'rowgroup', tbody: 'rowgroup', tr: 'row', th: 'columnheader', td: 'cell' };
@@ -77,7 +81,7 @@ export function tablesPlugin() {
 		name: 'tabletist-tables',
 		element: {
 			filter: ['table'],
-			visit(table) {
+			visit(table, ctx) {
 				const head = childrenOf(childrenOf(table, 'thead')[0], 'tr')[0];
 				if (!head) return;
 				const headers = cellsOf(head).map((cell) => textOf(cell).trim());
@@ -92,6 +96,7 @@ export function tablesPlugin() {
 					result.properties.className = [...(result.properties.className ?? []), 'options'];
 					markRoles(result);
 				}
+				const seen = seenAt(table, ctx);
 				const body = childrenOf(result, 'tbody')[0];
 				for (const row of childrenOf(body, 'tr')) {
 					const cells = cellsOf(row);
@@ -104,7 +109,7 @@ export function tablesPlugin() {
 					for (const column of keyColumns) {
 						if (!cells[column]) continue;
 						const index = row.children.indexOf(cells[column]);
-						row.children[index] = keyCell(cells[column]);
+						row.children[index] = keyCell(cells[column], seen);
 					}
 				}
 				return result;
````

- [ ] **Step 5: Run the tests**

Run: `npm test`
Expected: PASS, every test.

- [ ] **Step 6: Mark Keyboard shortcuts**

Its sections go in `::::look{mac win all}` and its last, "The Omarchy look", in `::::look{omarchy all}` with its text in a note (four colons, as they hold a `:::` block). Every key in a sentence or a Do cell is `:key`; "Mod, Ctrl or Alt" gets a wording per look; sentences that speak of the Omarchy look, the Mod paragraph and the pointer to the one-look pages are `{all}`. The rows that name two systems take a `win` value. "Changing a key" stays a heading in every look, as other pages link to it: its body goes in `::::look{mac win all}`, and a `:::look{omarchy}` note in its place points to Omarchy keys' Settings keyboard section.

````diff
diff --git a/docs/src/content/docs/keyboard-shortcuts.md b/docs/src/content/docs/keyboard-shortcuts.md
index 02c20f52..213ac3d7 100644
--- a/docs/src/content/docs/keyboard-shortcuts.md
+++ b/docs/src/content/docs/keyboard-shortcuts.md
@@ -3,58 +3,71 @@ title: Keyboard shortcuts
 description: The keys of the macOS and Windows looks, and where the Omarchy look's keys are.
 ---
 
-Press `?` in the app for a shorter version of this list, with the keys of
+::::look{mac win all}
+Press :key[?] in the app for a shorter version of this list, with the keys of
 the look you are using. It leaves out the keys of the dialogs and of the
 lists that open in an editor, which are here. Type in its search field
 to find a command by its name, its group or its keys (`ctrl+r`, `cmd r`,
-`⌘R`), or press keys in it with Mod, Ctrl or Alt held to list the commands
-they are keys of. Esc clears the search, and closes the list once it is
+`⌘R`), or press keys in it with :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win} held to list the commands
+they are keys of. :key[Esc] clears the search, and closes the list once it is
 clear.
 
-The menu bar on macOS and Windows shows the keys of this page, and your
+The menu bar:look[ on macOS and Windows]{all} shows the keys of this page, and your
 own from **Settings › Keyboard**.
 
 A button with a key says it in its tooltip, dimmed after its name: the
 key that does the same in the pane the button is in. The tree's reload
-button says **Reload ⌘R** on macOS and **Reload Ctrl+R** on Windows:
+button says :look[**Reload ⌘R** on macOS and **Reload Ctrl+R** on Windows]{all}:look[**Reload ⌘R**]{mac}:look[**Reload Ctrl+R**]{win}:
 that key reloads the tree while the tree has the keyboard, and the rows
-while a table has it. A tab's close button names Mod+W on the tab in
+while a table has it. A tab's close button names :key[Mod+W] on the tab in
 front only, the one that key closes.
 
+:::look{all}
 In this page, **Mod** is Cmd on macOS and Ctrl on Windows and Linux. Keys
 written with Ctrl are Ctrl on every system.
+:::
 
 The left end of the status bar names the part of the window that takes a
 shortcut now: Tables, Data, Structure, DDL, SQL editor, Results, Row panel,
-Agents or Start. It says the same after a click, F6 or a key, and shows
-nothing while a dialog is open. The Omarchy look names that part's keys on
-its status line instead.
+Agents or Start. It says the same after a click, :key[F6] or a key, and shows
+nothing while a dialog is open.
+:look[The Omarchy look names that part's keys on its status line instead.]{all}
 
+:::look{all}
 The same keys are written out for one system in
 [Tabletist on macOS](/tabletist/macos/#the-keyboard) and
 [Omarchy keys](/tabletist/omarchy-keys/).
+:::
+::::
 
 ## Changing a key
 
+:::look{omarchy}
+**Settings › Keyboard** changes the keys in the Omarchy look too, with
+keys of its own:
+[Omarchy keys](/tabletist/omarchy-keys/#settings--keyboard) lists them.
+:::
+
+::::look{mac win all}
 Every key in this page is a default. **Settings › Keyboard** lists the
 commands with their keys and the scope each key works in: the same keys
-can do different things in different scopes (Mod+N is New connection in
+can do different things in different scopes (:key[Mod+N] is New connection in
 the picker and Add row on a table), and a key of the whole window counts
 in every scope. Click a shortcut and press the new keys: they are saved at
 once, and every list, hint and tooltip names them from then on. A key
-needs Mod, Ctrl or Alt with it, or is a function key (F1 to F19).
+needs :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win} with it, or is a function key (:key[F1] to :key[F19]).
 
 A key the system keeps, or one Tabletist keeps for itself (the keys that
-move, Mod+1 to 9), is refused, and so is one another command has in the
+move, :key[Mod+1] to :key[9]), is refused, and so is one another command has in the
 same scope or in the whole window: for that one the pane offers **Swap**,
 an exchange that gives the other command the keys yours had in that key's
-place, where both can stand. Esc gives up, and Backspace leaves the
+place, where both can stand. :key[Esc] gives up, and :key[Backspace] leaves the
 command with no key. A changed row has a dot before its keys and, under
 the pointer, a button that puts its defaults back (a default another
 command has been given since stays that command's); **Reset all…** puts
 every key back. The search field finds a command by
 its name or its group, or by its keys when you type them (`ctrl+r`) or
-press them in it with Mod, Ctrl or Alt held, and **Changed** lists the keys you changed. **Export cheat sheet**
+press them in it with :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win} held, and **Changed** lists the keys you changed. **Export cheat sheet**
 saves the keys in force as a Markdown file.
 
 A few commands are not built yet, among them Ask AI, Explain and Commit:
@@ -65,6 +78,9 @@ still change them. The cheat sheet marks them too.
 Some keys cannot be changed: they are dimmed. The keys you change are kept
 in `settings.toml`, in
 [tables of their own](/tabletist/settings-file/#the-keys).
+::::
+
+::::look{mac win all}
 
 ## Connections
 
@@ -79,12 +95,12 @@ In the picker:
 
 | Keys | Do |
 | --- | --- |
-| Arrows, Enter | Pick a connection. Mod+Up and Mod+Down go to the first and the last |
+| Arrows, Enter | Pick a connection. :key[Mod+Up] and :key[Mod+Down] go to the first and the last |
 | Shift+Enter | Open one more window of it |
 | Mod+N | New connection |
 | Mod+E | Edit |
 | Mod+D | Duplicate |
-| Mod+Backspace | Delete, once you say so. Esc keeps the connection |
+| Mod+Backspace | Delete, once you say so. :key[Esc] keeps the connection |
 
 In the menu of the server's databases:
 
@@ -101,15 +117,15 @@ In the connection dialog:
 | Mod+T | Test |
 | Mod+Enter | Save and connect |
 | Backspace, Delete | In the empty Password field: forget the saved password |
-| Up, Down | In Add table…'s or Add column…'s list: move. Enter adds the one chosen, or in Add column…'s puts a table chosen in the field for its columns, and Esc closes the field |
+| Up, Down | In Add table…'s or Add column…'s list: move. :key[Enter] adds the one chosen, or in Add column…'s puts a table chosen in the field for its columns, and :key[Esc] closes the field |
 | Esc | Cancel |
 
 ## The window
 
 | Keys | Do |
 | --- | --- |
-| Mod+P | Quick open (Ctrl+P in the Omarchy look too). In it, Up and Down move, Enter opens, Tab searches every open connection and Esc closes. On macOS and Windows, Alt+Enter opens a SQL editor reading the rows, and `>` typed first lists the commands alone (and, with a word after it, the settings). Mod+Shift+E ([Export](/tabletist/browsing-data/#exporting), Ctrl+E in the Omarchy look) opens the table or view picked, with the export over it |
-| Mod+Shift+' | Move the keyboard to the newest [export's toast](/tabletist/browsing-data/#exporting). Tab and Shift+Tab go round every toast's buttons, Esc gives the keyboard back. The Omarchy look has no such key: its status line has no buttons |
+| Mod+P | Quick open:look[ (Ctrl+P in the Omarchy look too)]{all}. In it, :key[Up] and :key[Down] move, :key[Enter] opens, :key[Tab] searches every open connection and :key[Esc] closes. :look[On macOS and Windows, ]{all}:key[Alt+Enter] opens a SQL editor reading the rows, and `>` typed first lists the commands alone (and, with a word after it, the settings). :key[Mod+Shift+E] ([Export](/tabletist/browsing-data/#exporting):look[, Ctrl+E in the Omarchy look]{all}) opens the table or view picked, with the export over it |
+| Mod+Shift+' | Move the keyboard to the newest [export's toast](/tabletist/browsing-data/#exporting). :key[Tab] and :key[Shift+Tab] go round every toast's buttons, :key[Esc] gives the keyboard back.:look[ The Omarchy look has no such key: its status line has no buttons]{all} |
 | Mod+B | Show or hide the sidebar |
 | Mod+Alt+A | Show the Agents tab |
 | Mod+Y | Show the [History tab](/tabletist/sql-editor/#history). Not while you type in a text field, where it is redo |
@@ -121,7 +137,7 @@ In the connection dialog:
 | ? | This list |
 
 With no tab open the window shows the start screen, whose search field
-takes what you type (Mod+P opens the same search from anywhere):
+takes what you type (:key[Mod+P] opens the same search from anywhere):
 
 | Keys | Do |
 | --- | --- |
@@ -134,20 +150,20 @@ takes what you type (Mod+P opens the same search from anywhere):
 
 | Keys | Do |
 | --- | --- |
-| Arrows, Home, End | Move in the sidebar. Right opens a group, Left closes it or goes from a table up to its group. Mod+Up and Mod+Down go to the top and the bottom, as Home and End do |
+| Arrows, Home, End | Move in the sidebar. :key[Right] opens a group, :key[Left] closes it or goes from a table up to its group. :key[Mod+Up] and :key[Mod+Down] go to the top and the bottom, as :key[Home] and :key[End] do |
 | Enter | In the sidebar, open the table or view, or fold or open a group |
 | Arrows, Page Up, Page Down, Home, End | Move in the grid |
-| Mod+Up, Mod+Down | First and last row, as Home and End |
+| Mod+Up, Mod+Down | First and last row, as :key[Home] and :key[End] |
 | Mod+Left, Mod+Right | First and last column |
 | Mod+Alt+Left and Right | Previous and next page |
 | Mod+F | Filter bar |
 | Mod+R | Reload |
 | Mod+. | Cancel the running query |
-| Mod+I | Open the row panel, with the keyboard on its fields. Esc goes back to the rows |
+| Mod+I | Open the row panel, with the keyboard on its fields. :key[Esc] goes back to the rows |
 | Mod+Shift+R | Show or hide the row panel |
 | Mod+C | Copy the selection, or the cell |
 | Mod+Shift+C | Copy the selected rows |
-| Ctrl+Cmd+1, 2, 3 on macOS, Alt+1, 2, 3 on Windows | Show the rows, the structure, the DDL |
+| :key[Ctrl+Cmd+1, 2, 3]{win="Alt+1, 2, 3"} | Show the rows, the structure, the DDL |
 
 On a JSON field of the row panel, Right goes into its tree. There:
 
@@ -157,7 +173,7 @@ On a JSON field of the row panel, Right goes into its tree. There:
 | Right | Open a folded node, or go to an open one's first child |
 | Left | Fold an open node, or go up to its parent. On the folded root, back to the field |
 | Mod+C | [Copy the line's value](/tabletist/browsing-data/#the-row-panel) |
-| Cmd+Alt+C on macOS, Ctrl+Shift+C on Windows | Copy the line's path |
+| :key[Cmd+Alt+C]{win="Ctrl+Shift+C"} | Copy the line's path |
 | Shift+F10 | Open the line's menu |
 | Esc | Back to the field |
 
@@ -170,7 +186,7 @@ In a table's [Structure view](/tabletist/browsing-data/#structure):
 | Mod+Alt+L | Use the column under the cursor as that label |
 
 The last two work with the keyboard on the view's columns: click a
-column's line, or come to them with Tab or F6.
+column's line, or come to them with :key[Tab] or :key[F6].
 
 In a table's [DDL view](/tabletist/browsing-data/#ddl):
 
@@ -181,8 +197,10 @@ In a table's [DDL view](/tabletist/browsing-data/#ddl):
 
 ## Editing
 
+:::look{all}
 These are the keys of the macOS and Windows looks. The Omarchy look has
 [its own](/tabletist/omarchy-keys/#editing).
+:::
 
 | Keys | Do |
 | --- | --- |
@@ -191,17 +209,17 @@ These are the keys of the macOS and Windows looks. The Omarchy look has
 | Down | On the table's last row, on its last page: add a row below it |
 | Mod+D | [Duplicate the selected rows](/tabletist/editing-data/#duplicate-a-row), as new rows at the top of the grid |
 | Backspace, Delete | [Delete the row](/tabletist/editing-data/#delete-a-row): mark it for deletion, or restore a marked row. A new row that is not saved yet is dropped |
-| Shift+arrows | [Select cells](/tabletist/browsing-data/#selecting) from the selected one. Shift with a click, or a drag, selects through to the clicked cell. Backspace then [deletes their rows](/tabletist/editing-data/#delete-a-row) |
-| Click a row's number | Select the row. Shift-click selects through to another, Mod-click adds or takes out one |
+| Shift+arrows | [Select cells](/tabletist/browsing-data/#selecting) from the selected one. :key[Shift] with a click, or a drag, selects through to the clicked cell. :key[Backspace] then [deletes their rows](/tabletist/editing-data/#delete-a-row) |
+| Click a row's number | Select the row. Shift-click selects through to another, :look[Mod-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win} adds or takes out one |
 | Shift+Space | Select the rows of the selected cells |
 | Mod+A | Select every row loaded |
 | Mod+C, Mod+Shift+C | Copy the selection as tab-separated values, or its rows whole. One cell is copied as it is |
-| Mod+Alt+C | [Copy as](/tabletist/browsing-data/#copying): the selection in CSV (C), TSV (T), JSON (J), Markdown (M), SQL INSERT (S), or its column names (N). Up and Down move, Return picks, Esc closes |
-| Mod+Shift+E | [Export](/tabletist/browsing-data/#exporting) the table in front, the one selected in the sidebar, or [a SQL editor's result](/tabletist/browsing-data/#exporting-a-sql-result); on the row panel, its row alone. In the sheet Return exports, Esc closes, and Alt+Up and Alt+Down move a chosen column |
+| Mod+Alt+C | [Copy as](/tabletist/browsing-data/#copying): the selection in CSV (C), TSV (T), JSON (J), Markdown (M), SQL INSERT (S), or its column names (N). :key[Up] and :key[Down] move, :key[Return] picks, :key[Esc] closes |
+| Mod+Shift+E | [Export](/tabletist/browsing-data/#exporting) the table in front, the one selected in the sidebar, or [a SQL editor's result](/tabletist/browsing-data/#exporting-a-sql-result); on the row panel, its row alone. In the sheet :key[Return] exports, :key[Esc] closes, and :key[Alt+Up] and :key[Alt+Down] move a chosen column |
 | Enter, Tab, Shift+Tab | Keep the edit and move down, right or left |
-| Alt+Enter | Open the large editor. In it, Mod+Enter applies and Esc cancels |
+| Alt+Enter | Open the large editor. In it, :key[Mod+Enter] applies and :key[Esc] cancels |
 | Esc | Cancel the edit |
-| Mod+L | In a foreign key cell's list: [choose the column that labels it](/tabletist/editing-data/#the-label-column). In the chooser, Up and Down move, Enter chooses and Esc closes |
+| Mod+L | In a foreign key cell's list: [choose the column that labels it](/tabletist/editing-data/#the-label-column). In the chooser, :key[Up] and :key[Down] move, :key[Enter] chooses and :key[Esc] closes |
 | Mod+Backspace | Set NULL |
 | Mod+' | Set DEFAULT, where the column has a default |
 | Space | Flip a boolean cell: true, false, NULL |
@@ -231,7 +249,7 @@ These are the keys of the macOS and Windows looks. The Omarchy look has
 | Tab | Accept the completion |
 | Enter | Accept the completion, except when it stays a line break: [the SQL editor guide says when](/tabletist/sql-editor/#completion) |
 | Esc | Close the completion list |
-| Ctrl+[ | With [vim keybindings](/tabletist/sql-editor/#vim): as Esc |
+| Ctrl+[ | With [vim keybindings](/tabletist/sql-editor/#vim): as :key[Esc] |
 | Ctrl+R | With vim keybindings, in normal mode: redo |
 
 In the [History tab](/tabletist/sql-editor/#history):
@@ -245,9 +263,15 @@ In the [History tab](/tabletist/sql-editor/#history):
 | Mod+Alt+A | On an agent's statement: show its call in the Agents Log |
 | Esc | Keep the history, when Clear history… asks |
 
+::::
+
+::::look{omarchy all}
 ## The Omarchy look
 
+:::note
 The Omarchy look has keys of its own: vim letters, a `:` prompt, letters
 for its dialogs, and other chords where these would take one of vim's.
 All of them are listed in
 [Omarchy keys](/tabletist/omarchy-keys/).
+:::
+::::
````

- [ ] **Step 7: Say how to mark keys in AGENTS.md**

````diff
diff --git a/AGENTS.md b/AGENTS.md
index e0cd6826..dab58fb8 100644
--- a/AGENTS.md
+++ b/AGENTS.md
@@ -237,6 +237,22 @@ uses 24).
   its first cell (`#rows-per-page`), and a Keys or Press column has its keys
   drawn as keycaps. Write keys there as `Ctrl+Shift+C`, joined by `+`;
   `npm test` covers how a cell is split into keys and words.
+- The header's look switch (macOS, Windows, Omarchy) shows one look's keys
+  and text. A key in a sentence is `:key[Mod+Alt+C]{omarchy="`gy`"}`: the
+  label is the key in every look, with Mod as Cmd or Ctrl, and `mac`,
+  `win` or `omarchy` give a look its own (in backticks, a vim sequence or
+  a `:` command). Text for some looks is `:look[...]{omarchy all}` or a
+  `:::look{mac win all}` block, shown in the looks it names; `all` keeps it
+  in the reading with every look written out, which pages show without
+  JavaScript and the `.md` copies and `llms-full.txt` are built from
+  (`docs/src/markdown/written.mjs`). Leave out `all` for a look's own
+  wording of what an `all` passage beside it says for every look. A key
+  with Mod that the Omarchy look sees needs an `omarchy` value, or the
+  build fails; a key table's Mod follows the same rule. Keep a marker on
+  one line, leave a blank line between a table and a closing `:::`, and
+  write a `[` or `]` key as `\[` or `\]` in a label; put no marker in a
+  heading (the build fails). `npm run check` fails on a marker left as
+  text, an empty page, and a `:::` a table swallowed.
 - A `:::caution` aside is for what can lose work or write where it should
   not (production, read-only, edits discarded without asking); a `:::note`
   for what a reader needs before a task (a writable connection, a server
````

- [ ] **Step 8: Check**

Run: `npm run check`
Expected: PASS, every test, the build, `check: 24 pages`.

Run: `grep -c 'Cmd/Ctrl+W' dist/keyboard-shortcuts.md && grep -c ':key\[' dist/keyboard-shortcuts.md`
Expected: `1`, then `0` (the copy has the words, not the markers).

- [ ] **Step 9: Commit**

```bash
git add docs/src/markdown/caps.mjs docs/src/markdown/directives.mjs docs/src/markdown/directives.test.mjs docs/src/markdown/tables.mjs docs/src/markdown/integration.mjs docs/src/content/docs/keyboard-shortcuts.md AGENTS.md
git commit -m "Draw the website's keys for each look, starting with Keyboard shortcuts"
```

### Task 5: Check by eye, then the pull request

Not a test (design checks never are): look at the pages in headless Chromium.

- [ ] **Step 1: Serve the build**

Run: `npx astro preview --port 4329` (in the background).

- [ ] **Step 2: Look**

With Playwright (`playwright-core`, `executablePath: '/usr/bin/chromium'`, installed outside the repository), at 1440 by 1000 and at 390 by 844:

1. A first visit to `/tabletist/keyboard-shortcuts/` on Linux shows Omarchy chosen, the page down to "The Omarchy look" and its note, "Changing a key" with its pointer to Omarchy keys, and "On this page" listing Overview, Changing a key and The Omarchy look only.
2. A click on macOS: `<html data-look="mac">`, `localStorage['tabletist-look'] === 'mac'`, the tables with ⌘ caps side by side (⇧⌘C, ⌃⌘1, 2, 3), no "on macOS" left.
3. `/tabletist/browsing-data/`, then back and a reload: still macOS, its radio checked.
4. Right arrow on the checked radio: Windows, stored; caps joined by +, Alt+1, 2, 3 for the views.
5. Dark: the same in dark, caps and the pill legible.
6. JavaScript off: no switch; the page reads as before, with Mod in the Keys column and every look written out.
7. Phone, menu open: the switch first in the menu's footer, then GitHub and the theme menu.
8. No console error on any of these.

Stop the preview after (`npx astro preview stop`). Screenshots stay out of the repository.

- [ ] **Step 3: Push and open the pull request**

Commit the plan first (`git add docs/superpowers/plans/2026-12-02-website-look-switch-run-1.md`), then push the branch and open the pull request against `main`. Say in it what each look shows, what the reading without JavaScript is, and that runs 2 and 3 convert the other pages.
