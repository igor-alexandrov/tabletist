# The website's look switch, run 2: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mark Settings window and Settings file, so each look reads its own options, names, defaults and keys there, and the reading with every look written out stays today's text.

**Architecture:** Run 1's markers (`:key`, `:look`) do most of it. Two things are new: a table row whose first cell, or a list item whose one paragraph, is made of `:look` passages alone is a passage itself (an option for one look, or one each look names its own way), and a key whose Omarchy value is Windows' is written once in the all-looks reading.

**Tech Stack:** Astro 7.3.6, Starlight 0.43.2, Sätteri 0.10.5, `node --test`.

**Spec:** `docs/superpowers/specs/2026-12-02-website-look-switch-design.md` (section 3 has the rows and list items, section 4 the key written once, and Decisions "While building run 2"). Run 1's plan: `docs/superpowers/plans/2026-12-02-website-look-switch-run-1.md`.

This is run 2 of 3. It builds on run 1 (#425); run 3 marks the other pages.

## Files

- Modify `docs/src/markdown/looks.mjs` (`rowLooks`; `writtenKey` writes a key once where the Omarchy look's is Windows'), `directives.mjs` (`looksOfBlock`, keys in such a row or item, the item's `data-looks`), `tables.mjs` (the row's `data-looks`, its anchor from the `all` words, key cells per row), `written.mjs` (rows and items in the copies), and their tests.
- Modify `docs/src/content/docs/settings-window.md`, `docs/src/content/docs/settings-file.md`, `AGENTS.md`, the spec.

Run `npm`, `node` and `npx` from `docs/` and `git` from the repository root. Every commit builds.

---

### Task 1: Rows and list items for some looks; a key written once

**Files:**
- Modify: `docs/src/markdown/looks.mjs`, `docs/src/markdown/directives.mjs`, `docs/src/markdown/tables.mjs`, `docs/src/markdown/written.mjs`
- Test: `docs/src/markdown/looks.test.mjs`, `docs/src/markdown/directives.test.mjs`, `docs/src/markdown/written.test.mjs`

- [ ] **Step 1: Write the tests**

````diff
diff --git a/docs/src/markdown/directives.test.mjs b/docs/src/markdown/directives.test.mjs
index 5c892ec4..c0e03ac9 100644
--- a/docs/src/markdown/directives.test.mjs
+++ b/docs/src/markdown/directives.test.mjs
@@ -74,6 +74,37 @@ test('a key table in no passage is drawn as written, in every look', async () =>
 	assert.match(page, /<td><kbd><kbd>Backspace<\/kbd><\/kbd>, <kbd><kbd>Delete<\/kbd><\/kbd><\/td>/);
 });
 
+test('an option row whose name is passages is shown in their looks, and keeps its anchor', async () => {
+	const page = await html(
+		'| Option | Choices | Default |\n| --- | --- | --- |\n' +
+			'| :look[**Theme** (Omarchy)]{all}:look[**Theme**]{omarchy} | Follow Omarchy | Follow Omarchy |\n' +
+			'| :look[**Row density** (Omarchy: row height)]{all}:look[**Row density**]{mac win}:look[**row height**]{omarchy} | Compact | Regular |\n' +
+			'| **Wrap** :look[(macOS)]{mac all} | On or off | Off |',
+	);
+	assert.match(page, /<tr role="row" data-looks="omarchy all" id="theme-omarchy">/);
+	assert.match(page, /<tr role="row" data-looks="mac win omarchy all" id="row-density-omarchy-row-height">/);
+	// A name with words outside a passage is every look's row.
+	assert.match(page, /<tr role="row" id="wrap-macos">/);
+});
+
+test('a row for some looks is a passage: its keys are drawn for those looks alone', async () => {
+	const page = await html('| Option | Choices |\n| --- | --- |\n| :look[**Scale** (macOS and Windows)]{all}:look[**Scale**]{mac win} | :key[Mod+=] steps it |');
+	assert.match(page, /<tr data-looks="mac win all">/);
+	assert.match(page, /<span data-looks="all"><kbd><kbd>Cmd\/Ctrl<\/kbd>\+<kbd>=<\/kbd><\/kbd><\/span>/);
+	assert.equal(variant(page, 'omarchy'), undefined);
+	// Outside such a row the Omarchy look sees the key, and needs its own.
+	await assert.rejects(html('| Option | Choices |\n| --- | --- |\n| **Scale** | :key[Mod+=] steps it |'), /Mod and no omarchy value/);
+});
+
+test('a list item made of passages alone is shown in their looks', async () => {
+	const page = await html('- Every look.\n- :look[On macOS, :key[Mod+Q].]{mac all}\n- In :look[Omarchy]{omarchy} words.');
+	assert.match(page, /<li>Every look.<\/li>/);
+	assert.match(page, /<li data-looks="mac all">/);
+	// Only macOS sees the key, so Mod needs no Omarchy value.
+	assert.equal(variant(page, 'mac'), `<kbd class="mac">${MAC_COMMAND}<kbd>Q</kbd></kbd>`);
+	assert.match(page, /<li>In <span class="look-text" data-looks="omarchy">Omarchy<\/span> words.<\/li>/);
+});
+
 test('a key cell with no keys stays as it is', async () => {
 	const page = await html('| Keys | Do |\n| --- | --- |\n| Click a row’s number | Select it |');
 	assert.match(page, /<td>Click a row’s number<\/td>/);
diff --git a/docs/src/markdown/looks.test.mjs b/docs/src/markdown/looks.test.mjs
index 6f7cf59a..8054ec72 100644
--- a/docs/src/markdown/looks.test.mjs
+++ b/docs/src/markdown/looks.test.mjs
@@ -25,7 +25,8 @@ test('the reading with every look written out', () => {
 	assert.equal(writtenKey('Esc'), 'Esc');
 	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }), 'Ctrl+Cmd+1 on macOS, Alt+1 on Windows (Ctrl+Cmd+1 in the Omarchy look)');
 	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }, only('mac', 'win')), 'Ctrl+Cmd+1 on macOS, Alt+1 on Windows');
-	assert.equal(writtenKey('Mod+P', { omarchy: 'Ctrl+P' }), 'Cmd/Ctrl+P (Ctrl+P in the Omarchy look)');
+	assert.equal(writtenKey('Mod+P', { omarchy: 'Ctrl+P' }), 'Cmd/Ctrl+P');
+	assert.equal(writtenKey('Cmd+0', { win: 'Ctrl+0', omarchy: 'Ctrl+0' }), 'Cmd+0 on macOS, Ctrl+0 on Windows and in the Omarchy look');
 	assert.equal(writtenKey('Mod+W', {}, only('mac', 'win')), 'Cmd/Ctrl+W');
 	assert.equal(writtenKey('Mod+W', {}, only('mac')), 'Cmd+W');
 	assert.equal(writtenKey('Mod+W', { omarchy: 'Ctrl+W' }, only('omarchy')), 'Ctrl+W');
diff --git a/docs/src/markdown/written.test.mjs b/docs/src/markdown/written.test.mjs
index 6a251964..e016a5b1 100644
--- a/docs/src/markdown/written.test.mjs
+++ b/docs/src/markdown/written.test.mjs
@@ -19,8 +19,19 @@ test('the .md copy writes every marker out', () => {
 		'Intro.\n\n## Tables\n\nPress Cmd/Ctrl+F.\n\n| Keys | Do |\n| --- | --- |\n| Mod+F | Filter |\n\nAfter.\n',
 	);
 	// A key's [ is escaped in the marker and plain in the copy.
-	assert.equal(writtenOut(':key[Mod+Shift+\\[]{omarchy="Ctrl+Shift+["}'), 'Cmd/Ctrl+Shift+[ (Ctrl+Shift+[ in the Omarchy look)');
+	assert.equal(writtenOut(':key[Mod+Shift+\\[]{omarchy="Alt+["}'), 'Cmd/Ctrl+Shift+[ (Alt+[ in the Omarchy look)');
 	assert.equal(writtenOut('No markers: 10:30, a :w command.\n'), 'No markers: 10:30, a :w command.\n');
+	// So is a list item: the copy keeps it when it names all.
+	assert.equal(writtenOut('- A.\n- :look[On macOS :key[Mod+Q].]{mac all}\n- :look[B.]{omarchy}\n'), '- A.\n- On macOS Cmd+Q.\n');
+	assert.equal(
+		writtenOut('| A | B |\n| --- | --- |\n| :look[**Size**]{omarchy} | 9 to 32 |\n| **Wrap** | Off |\n'),
+		'| A | B |\n| --- | --- |\n| **Wrap** | Off |\n',
+	);
+	// A row for some looks is a passage: Omarchy does not see its key.
+	assert.equal(
+		writtenOut('| A | B |\n| --- | --- |\n| :look[**Scale** (macOS and Windows)]{all}:look[**Scale**]{mac win} | :key[Mod+=] steps it |\n'),
+		'| A | B |\n| --- | --- |\n| **Scale** (macOS and Windows) | Cmd/Ctrl+= steps it |\n',
+	);
 	// Line ends written as on Windows.
 	assert.equal(writtenOut('A.\r\n\r\n:::look{omarchy}\r\nB.\r\n:::\r\n\r\nC.\r\n'), 'A.\r\n\r\nC.\r\n');
 });
````

- [ ] **Step 2: Run them and see them fail**

Run: `npm test`
Expected: FAIL: the option rows have no `data-looks` and their anchors join every look's words (`theme-omarchytheme`), the list item has none, the key in a macOS and Windows row asks for an Omarchy value, and `writtenKey('Mod+P', { omarchy: 'Ctrl+P' })` adds `(Ctrl+P in the Omarchy look)`.

- [ ] **Step 3: Write the code**

````diff
diff --git a/docs/src/markdown/directives.mjs b/docs/src/markdown/directives.mjs
index 9eb5e3fc..3f3ead87 100644
--- a/docs/src/markdown/directives.mjs
+++ b/docs/src/markdown/directives.mjs
@@ -4,17 +4,32 @@
 //   with every look written out says it, then a span per key the looks
 //   draw, as keycaps (caps.mjs);
 // - :look[...]{omarchy all} is a span, and :::look{mac win} a div, marked
-//   with the looks they are for.
+//   with the looks they are for;
+// - a table row whose first cell, or a list item whose one paragraph, is
+//   made of :look passages alone is a passage itself, for what they name
+//   together (tables.mjs marks the row, this plugin the list item).
 //
 // tabletist.css shows what names the look chosen (LookSwitch.astro), and
 // what names all while none is. A key with Mod that the Omarchy look
 // sees and gives no key of its own, or a look not known, fails the build.
 
 import { inlineNodes, lookKey } from './caps.mjs';
-import { checkKey, looksOf, seenThrough, writtenFor, writtenKey } from './looks.mjs';
+import { checkKey, looksOf, rowLooks, seenThrough, writtenFor, writtenKey } from './looks.mjs';
 
 const isLook = (node) => (node.type === 'textDirective' || node.type === 'containerDirective') && node.name === 'look';
 
+/**
+ * The looks a table row or a list item is for, when its first cell, or its
+ * one paragraph, is made of passages alone; undefined for any other node.
+ */
+export function looksOfBlock(node) {
+	let content;
+	if (node.type === 'tableRow') content = node.children?.[0]?.children;
+	else if (node.type === 'listItem' && node.children?.length === 1 && node.children[0].type === 'paragraph') content = node.children[0].children;
+	if (!content) return undefined;
+	return rowLooks(content, (child) => (child.type === 'textDirective' && child.name === 'look' ? looksOf(child.attributes) : undefined));
+}
+
 /** Whether a node sits in a table's cell. */
 function inCell(node, ctx) {
 	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) if (parent.type === 'tableCell') return true;
@@ -31,11 +46,13 @@ function checkPlace(node, ctx) {
 	}
 }
 
-/** The looks of each passage a node sits in, outermost first. */
+/** The looks of each passage a node sits in, a row for some looks too, outermost first. */
 function passagesAround(node, ctx) {
 	const passages = [];
 	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) {
 		if (isLook(parent)) passages.unshift(looksOf(parent.attributes));
+		const block = looksOfBlock(parent);
+		if (block) passages.unshift(block);
 	}
 	return passages;
 }
@@ -73,6 +90,15 @@ export function directivesPlugin({ fileURL } = {}) {
 		containerDirective(node, ctx) {
 			if (node.name === 'look') return passage(node, ctx, 'div');
 		},
+		listItem(node, ctx) {
+			let looks;
+			try {
+				looks = looksOfBlock(node);
+			} catch (error) {
+				fail(error);
+			}
+			if (looks) ctx.setProperty(node, 'data', { ...node.data, hProperties: { ...node.data?.hProperties, dataLooks: looks.join(' ') } });
+		},
 	};
 
 	function passage(node, ctx, tagName) {
diff --git a/docs/src/markdown/looks.mjs b/docs/src/markdown/looks.mjs
index b95d523c..84032351 100644
--- a/docs/src/markdown/looks.mjs
+++ b/docs/src/markdown/looks.mjs
@@ -28,6 +28,19 @@ export function seenThrough(passages) {
 	return seen;
 }
 
+/**
+ * The looks of a table row whose first cell is made of passages alone, which
+ * the row then is for: what they name together, in order. `passageLooks`
+ * gives a node's names, or undefined for anything but a passage.
+ */
+export function rowLooks(cellChildren, passageLooks) {
+	const parts = cellChildren.filter((child) => !(child.type === 'text' && !child.value.trim()));
+	const names = parts.map(passageLooks);
+	if (names.length === 0 || names.some((looks) => looks === undefined)) return undefined;
+	const named = new Set(names.flat());
+	return NAMES.filter((name) => named.has(name));
+}
+
 const MOD = /(?<![\p{L}\p{N}])Mod(?=\+|$)/gu;
 
 /** One look's key: its own value, or the label with Mod as Cmd or Ctrl. */
@@ -61,22 +74,26 @@ export const writtenFor = (seen) => (seen.size > 0 ? seen : new Set(LOOKS));
 
 /**
  * The key as the reading with every look written out says it, for the looks
- * that see it: "Cmd/Ctrl+Alt+C (`gy` in the Omarchy look)".
+ * that see it: "Cmd/Ctrl+Alt+C (`gy` in the Omarchy look)". Where the
+ * Omarchy look's key is Windows', "Cmd/Ctrl" already says it, and two
+ * systems' keys end "on Windows and in the Omarchy look".
  */
 export function writtenKey(label, attributes = {}, seen = new Set(LOOKS)) {
 	const mac = keyFor('mac', label, attributes);
 	const win = keyFor('win', label, attributes);
 	const omarchy = keyFor('omarchy', label, attributes);
+	const both = seen.has('mac') && seen.has('win');
+	const asWindows = both && seen.has('omarchy') && omarchy === win;
 	let main;
-	if (seen.has('mac') && seen.has('win')) {
+	if (both) {
 		if (mac === win) main = mac;
 		else if (hasMod(label) && !attributes.mac && !attributes.win) main = label.replace(MOD, 'Cmd/Ctrl');
-		else main = `${mac} on macOS, ${win} on Windows`;
+		else main = `${mac} on macOS, ${win} on Windows${asWindows ? ' and in the Omarchy look' : ''}`;
 	} else if (seen.has('mac')) main = mac;
 	else if (seen.has('win')) main = win;
 	if (!seen.has('omarchy')) return main ?? label;
 	if (main === undefined) return omarchy;
-	return omarchy === main ? main : `${main} (${omarchy} in the Omarchy look)`;
+	return omarchy === main || asWindows ? main : `${main} (${omarchy} in the Omarchy look)`;
 }
 
 // The macOS look draws modifiers as the symbols its menus use, in their
diff --git a/docs/src/markdown/tables.mjs b/docs/src/markdown/tables.mjs
index 09388293..161bc528 100644
--- a/docs/src/markdown/tables.mjs
+++ b/docs/src/markdown/tables.mjs
@@ -4,16 +4,21 @@
 // - An option table (Option, Choices, Default) gets the class "options",
 //   which tabletist.css draws as a list, a link anchor on each row named after
 //   the option ("Rows per page" is #rows-per-page), and its last header on
-//   each last cell, as the label the list writes before the default.
+//   each last cell, as the label the list writes before the default. Its
+//   anchor is named after the words the reading with every look written
+//   out has.
 // - A key column (Keys, Press) has its keys drawn as keycaps: in a :look
 //   passage (directives.mjs), as each look that sees it draws them; outside
 //   one, as they are written, since a page not yet marked writes its tables
 //   for one look (Omarchy keys for Omarchy, macOS for macOS).
+//
+// In any table, a row whose first cell is made of :look passages alone is
+// a passage itself (looks.mjs rowLooks): shown in the looks they name.
 
 import GithubSlugger from 'github-slugger';
 import { lookKey, writtenCodeNodes, writtenNodes } from './caps.mjs';
 import { splitKeys } from './keys.mjs';
-import { checkKey, looksOf, seenThrough, writtenFor } from './looks.mjs';
+import { checkKey, looksOf, rowLooks, seenThrough, writtenFor } from './looks.mjs';
 
 const OPTION_HEADERS = [
 	['Option', 'Key', 'Menu'],
@@ -24,6 +29,19 @@ const KEY_HEADERS = ['Keys', 'Press'];
 
 const isElement = (node, tag) => node.type === 'element' && (tag === undefined || node.tagName === tag);
 const textOf = (node) => (node.type === 'text' ? node.value : (node.children ?? []).map(textOf).join(''));
+const looksOfNode = (node) => (node.properties?.dataLooks === undefined ? undefined : String(node.properties.dataLooks).split(' '));
+const isPassage = (node) => isElement(node) && (node.properties?.className ?? []).includes('look-text');
+
+/** A node's text as the reading with every look written out has it. */
+function writtenText(node) {
+	if (node.type === 'text') return node.value;
+	const looks = looksOfNode(node);
+	if (looks && !looks.includes('all')) return '';
+	return (node.children ?? []).map(writtenText).join('');
+}
+
+/** The looks a row is for, when its first cell is made of passages alone. */
+const looksOfRow = (row) => rowLooks(cellsOf(row)[0]?.children ?? [], (node) => (isPassage(node) ? looksOfNode(node) : undefined));
 const childrenOf = (node, tag) => (node?.children ?? []).filter((child) => isElement(child, tag));
 const cellsOf = (row) => row.children.filter((child) => isElement(child, 'th') || isElement(child, 'td'));
 
@@ -94,7 +112,8 @@ export function tablesPlugin() {
 					headers.length === OPTION_HEADERS.length &&
 					headers.every((header, index) => OPTION_HEADERS[index].includes(header));
 				const keyColumns = headers.flatMap((header, index) => (KEY_HEADERS.includes(header) ? [index] : []));
-				if (!options && keyColumns.length === 0) return;
+				const body = childrenOf(childrenOf(table, 'tbody')[0], 'tr');
+				if (!options && keyColumns.length === 0 && !body.some(looksOfRow)) return;
 
 				const result = copy(table);
 				if (options) {
@@ -102,20 +121,21 @@ export function tablesPlugin() {
 					markRoles(result);
 				}
 				const passages = passagesAt(table, ctx);
-				const seen = seenThrough(passages);
-				const body = childrenOf(result, 'tbody')[0];
-				for (const row of childrenOf(body, 'tr')) {
+				for (const row of childrenOf(childrenOf(result, 'tbody')[0], 'tr')) {
 					const cells = cellsOf(row);
+					const looks = looksOfRow(row);
+					if (looks) row.properties.dataLooks = looks.join(' ');
 					if (options) {
 						// A dotted key's dots as dashes: data.page_size is #data-page_size.
-						const id = slugger.slug(textOf(cells[0]).trim().replaceAll('.', '-'));
+						const id = slugger.slug(writtenText(cells[0]).trim().replaceAll('.', '-'));
 						if (id) row.properties.id = id;
 						cells[2].properties.dataLabel = headers[2];
 					}
+					const rowPassages = looks ? [...passages, looks] : passages;
 					for (const column of keyColumns) {
 						if (!cells[column]) continue;
 						const index = row.children.indexOf(cells[column]);
-						row.children[index] = keyCell(cells[column], seen, passages.length > 0);
+						row.children[index] = keyCell(cells[column], seenThrough(rowPassages), rowPassages.length > 0);
 					}
 				}
 				return result;
diff --git a/docs/src/markdown/written.mjs b/docs/src/markdown/written.mjs
index 947732e7..f9b5ffda 100644
--- a/docs/src/markdown/written.mjs
+++ b/docs/src/markdown/written.mjs
@@ -5,6 +5,7 @@
 // chosen (directives.mjs).
 
 import { markdownToMdast } from 'satteri';
+import { looksOfBlock } from './directives.mjs';
 import { checkKey, looksOf, seenThrough, writtenFor, writtenKey } from './looks.mjs';
 
 const FEATURES = { directive: true, gfm: true };
@@ -12,14 +13,21 @@ const isLook = (node) => (node.type === 'textDirective' || node.type === 'contai
 const isKey = (node) => node.type === 'textDirective' && node.name === 'key';
 const textOf = (node) => (node.value !== undefined ? node.value : (node.children ?? []).map(textOf).join(''));
 
-/** The directives at the top of a node's subtree, the ones not inside another. */
-function outermost(node) {
+/**
+ * The directives at the top of a node's subtree, the ones not inside
+ * another, each with the looks of the rows and list items for some looks it
+ * sits in.
+ */
+function outermost(node, rows = []) {
 	return (node.children ?? []).flatMap((child) => {
 		if (isLook(child) || isKey(child)) {
 			if (node.type === 'heading') throw new Error(`:${child.name} in a heading`);
-			return [child];
+			return [{ node: child, rows }];
 		}
-		return outermost(child);
+		const block = looksOfBlock(child);
+		// A row or a list item for looks chosen alone is left out, line and all.
+		if (block && !block.includes('all')) return [{ node: child, rows, drop: true }];
+		return outermost(child, block ? [...rows, block] : rows);
 	});
 }
 
@@ -29,13 +37,20 @@ function outermost(node) {
  * leaves the page empty, while one here, in the .md copies' route, fails the
  * build.
  */
-function rewrite(source, from, to, nodes, passages) {
+function rewrite(source, from, to, nodes, outer) {
 	let result = '';
 	let at = from;
-	for (const node of nodes) {
+	for (const { node, rows, drop } of nodes) {
+		const passages = [...outer, ...rows];
 		const start = node.position.start.offset;
 		const end = node.position.end.offset;
 		result += source.slice(at, start);
+		if (drop) {
+			at = end;
+			if (source.startsWith('\r\n', at)) at += 2;
+			else if (source[at] === '\n') at += 1;
+			continue;
+		}
 		if (isKey(node)) {
 			const looks = writtenFor(seenThrough(passages));
 			checkKey(textOf(node), node.attributes ?? {}, looks);
````

- [ ] **Step 4: Run the tests and the check**

Run: `npm run check`
Expected: PASS: 28 tests, the build, `check: 24 pages`.

- [ ] **Step 5: Say it in the spec and AGENTS.md, and commit**

````diff
diff --git a/AGENTS.md b/AGENTS.md
index aece244c..2af613d3 100644
--- a/AGENTS.md
+++ b/AGENTS.md
@@ -252,7 +252,11 @@ uses 24).
   the switch only inside a `:look` passage; outside one it is drawn as
   written, in every look. Keep a marker on one line, leave a blank line
   between a table and a closing `:::`, and write a `[` or `]` key as `\[`
-  or `\]` in a label; put no marker in a heading (the build fails). `npm run check` fails on a marker left as
+  or `\]` in a label; put no marker in a heading (the build fails). A
+  table row whose first cell, or a list item whose one paragraph, is made
+  of `:look` passages alone is shown in their looks: name an option for
+  one look `:look[**Theme** (Omarchy)]{all}:look[**Theme**]{omarchy}`,
+  which keeps its anchor (`#theme-omarchy`). `npm run check` fails on a marker left as
   text, an empty page, and a `:::` a table swallowed.
 - A `:::caution` aside is for what can lose work or write where it should
   not (production, read-only, edits discarded without asking); a `:::note`
````

```bash
git add docs/src/markdown/looks.mjs docs/src/markdown/looks.test.mjs docs/src/markdown/directives.mjs docs/src/markdown/directives.test.mjs docs/src/markdown/tables.mjs docs/src/markdown/written.mjs docs/src/markdown/written.test.mjs AGENTS.md docs/superpowers/specs/2026-12-02-website-look-switch-design.md
git commit -m "Show a row or a list item made of look passages in their looks"
```

### Task 2: Settings window

**Files:**
- Modify: `docs/src/content/docs/settings-window.md`

- [ ] **Step 1: Mark the page**

The rules, in the order they come up:

- A key in a sentence is `:key`; `Cmd/Ctrl+,` is `:key[Mod+,]{omarchy="Ctrl+,"}`.
- A sentence about one look keeps its words: `:look[In the Omarchy look ...]{omarchy all}`.
- Text that mixes looks gets a version per look beside the `{all}` one: `:look[Off on macOS and Windows, on in the Omarchy look]{all}:look[Off]{mac win}:look[On]{omarchy}`.
- `(Omarchy: X)` after a button is `:look[(Omarchy: X)]{all}:look[(X)]{omarchy}`.
- An option's name: `(macOS and Windows)` and `(Omarchy)` rows name those looks; `(Omarchy: row height)` rows name every look with the Omarchy look's own name. Where the Omarchy look names an option its own way and the page did not say so (`terminal_label` in `src/ui/settings/mod.rs`), the row gets that name in that look too.
- A paragraph about one look is a `:::look` block; one in a sentence that spans lines is put on one line first.

````diff
diff --git a/docs/src/content/docs/settings-window.md b/docs/src/content/docs/settings-window.md
index 98f82d29..98cc48e0 100644
--- a/docs/src/content/docs/settings-window.md
+++ b/docs/src/content/docs/settings-window.md
@@ -3,24 +3,24 @@ title: The Settings window
 description: Every option of the Settings window, pane by pane, with its choices and its default.
 ---
 
-Cmd/Ctrl+, opens Settings. Changes apply right away. This page lists
+:key[Mod+,]{omarchy="Ctrl+,"} opens Settings. Changes apply right away. This page lists
 every option of the window, with its choices and its default.
 
 <a class="shot" href="/tabletist/assets/images/macos-settings.webp"><img src="/tabletist/assets/images/macos-settings.webp" alt="The Settings window with its General options" width="2560" height="1600" loading="lazy"></a>
 
 | Option | Choices | Default |
 | --- | --- | --- |
-| **Language** | System, English, Português (Brasil) or Русский. Menus, labels and messages change at once; data, SQL, keys and `:` commands stay as they are. System follows the first language of your system (macOS's Language & Region, `$LANG` and its kin on Linux, Windows's display language), where Tabletist has a translation of it; for any other language Tabletist is in English, the menu shows English, and the line under the label says the language is not translated yet. **Help translate** opens [Translating](/tabletist/translating/); on Omarchy the row's hint names the catalogs' folder, `assets/i18n`, instead. **Reset to defaults** leaves the language as it is | System |
+| **Language** | System, English, Português (Brasil) or Русский. Menus, labels and messages change at once; data, SQL, keys and `:` commands stay as they are. System follows the first language of your system (macOS's Language & Region, `$LANG` and its kin on Linux, Windows's display language), where Tabletist has a translation of it; for any other language Tabletist is in English, the menu shows English, and the line under the label says the language is not translated yet. :look[**Help translate** opens [Translating](/tabletist/translating/); on Omarchy the row's hint names the catalogs' folder, `assets/i18n`, instead.]{all}:look[**Help translate** opens [Translating](/tabletist/translating/).]{mac win}:look[The row's hint names the catalogs' folder, `assets/i18n`.]{omarchy} **Reset to defaults** leaves the language as it is | System |
 | **On launch** | Restore last session, Show Connections, or a saved connection, each listed with its server and database. Restore opens again the connection windows open when Tabletist last quit, in their order, each on the database it was on, connecting and asking for what it needs; with nothing kept, it shows Connections. If the chosen connection was deleted outside Tabletist, Tabletist shows Connections, says so once, and sets this back to Show Connections; deleting it in Tabletist sets it back at once. `--demo` starts as it always does | Restore last session |
 | **Restore tabs and filters** | On or off. On, a connection that opens, at launch or from Connections, opens again the table and view tabs its window had when it last closed on that database (or SQLite file), each with its sort and filters; at launch each window has its own back, on the database it was on, two windows of one connection too. The one in front loads, and each other when you first show it. SQL editors are not opened again. Off, a connection opens with its tables in the sidebar and no tab | On |
 | **Rows per page** | 100, 500, 1,000, 5,000 or 10,000. A table takes a new size when it next loads, not while you page through it | 1,000 |
 | **Timestamps** | To the second, or full precision | To the second |
-| **Time zone for timestamptz** | System, UTC or any zone. A PostgreSQL `timestamptz` is shown in this zone, a copy gives the value as the server sent it, and a value you type without an offset is sent with this zone's. In the Omarchy look `h`/`l` choose System, UTC or the last zone the file named; any other zone is set in the file | System |
-| **Numbers** | `1,240.50` or `1240.50`. Grouping is for display only: a copy gives the raw value | `1,240.50` on macOS and Windows, `1240.50` in the Omarchy look |
+| :look[**Time zone for timestamptz**]{mac win all}:look[**timestamptz zone**]{omarchy} | System, UTC or any zone. A PostgreSQL `timestamptz` is shown in this zone, a copy gives the value as the server sent it, and a value you type without an offset is sent with this zone's. :look[In the Omarchy look `h`/`l` choose System, UTC or the last zone the file named; any other zone is set in the file]{omarchy all} | System |
+| **Numbers** | `1,240.50` or `1240.50`. Grouping is for display only: a copy gives the raw value | :look[`1,240.50` on macOS and Windows, `1240.50` in the Omarchy look]{all}:look[`1,240.50`]{mac win}:look[`1240.50`]{omarchy} |
 | **Value tags** | Colors for enum, CHECK and boolean columns | On |
-| **Show a calendar when editing dates** | On or off. On, the month and the time fields stand under the editor of a date, a time or a timestamp (a date has no time fields, a time no month), with the line that says what is stored; off, the line alone. In the Omarchy look `:set calendar` and `:set nocalendar` set it too | On |
-| **New production connections open read-only** | On or off: where the **Open read-only** box of a new production connection starts. A connection you saved keeps its own box | On |
-| **Ask before closing with unsaved edits** | On or off. Off, closing a table, its connection or the window, or loading another page of it, discards its pending changes without asking | On |
+| :look[**Show a calendar when editing dates**]{mac win all}:look[**calendar for dates**]{omarchy} | On or off. On, the month and the time fields stand under the editor of a date, a time or a timestamp (a date has no time fields, a time no month), with the line that says what is stored; off, the line alone. :look[In the Omarchy look `:set calendar` and `:set nocalendar` set it too]{omarchy all} | On |
+| :look[**New production connections open read-only**]{mac win all}:look[**production opens read-only**]{omarchy} | On or off: where the **Open read-only** box of a new production connection starts. A connection you saved keeps its own box | On |
+| :look[**Ask before closing with unsaved edits**]{mac win all}:look[**confirm close with edits**]{omarchy} | On or off. Off, closing a table, its connection or the window, or loading another page of it, discards its pending changes without asking | On |
 | **Disconnect when idle** | Never, or after 5, 15 or 30 minutes, 1 hour or 4 hours unused. The server session is closed; the tabs stay, and the connection connects again when something next needs it: a refresh, a page, a table opened, a run or a save | After 30 min |
 
 A second pane, **Appearance**, sets the look, the theme, the text, and how
@@ -29,24 +29,26 @@ at once, and in the preview under the options: two rows of a table under
 the bar of a dev connection, drawn as the grid and the bar are. Its rows
 are made in the app, so it needs no connection and reads no database.
 
+:::look{all}
 Where the pane says macOS and Windows, it means their look, which Linux has
 too when **Interface** is Classic; Omarchy means the Omarchy look on any
 system.
+:::
 
 | Option | Choices | Default |
 | --- | --- | --- |
-| **Interface** | Classic or Omarchy. Classic is the system's own look: macOS's on a Mac, Windows' on Windows, and on Linux macOS's with its keys written with Ctrl. The window changes at once, and Settings stays open on Appearance. In the classic look the control is beside the theme's tiles; in the Omarchy look it is the first row. Reset to defaults leaves it as it is | Omarchy on Linux, Classic on macOS and Windows |
-| **Theme** (macOS and Windows) | System, Light or Dark. System follows the system's light or dark as it changes, Auto on macOS too | System |
-| **Theme** (Omarchy) | Follow Omarchy, or pin the theme it shows now, which then stays when Omarchy switches. The row says the theme drawn, and under it the palette it gave | Follow Omarchy |
-| **Interface scale** (macOS and Windows) | 90%, 100%, 110%, 125%, 150%, 175%, 200% or 250%: everything in the window, its text, controls, rows and spacing, on top of the display's own scale. The menu gives the body text each comes to, 12 to 33 px. Cmd+= and Cmd+- (Ctrl on Windows) step through them anywhere in the window, and Cmd+0 puts back 100% | 100% |
-| **Data font** (macOS and Windows) | The face of grid cells, the SQL editor and JSON on macOS, IBM Plex Mono or JetBrains Mono, or an installed monospace font, listed after them (Windows draws its data in Inter, and offers none), and its size, 11 to 16 points by halves. The interface scale applies on top: 12.5 points at 150% is drawn at 18.75 px | IBM Plex Mono, 12.5 pt |
-| **Font** (Omarchy) | The system's monospace, as fontconfig resolves it, or a font you name in the file by its fontconfig name. The row says the font drawn; one fontconfig does not have is drawn as the system's monospace, and the row says so | System monospace |
-| **Size** (Omarchy) | 9 to 32 points: everything in the window, which is drawn larger or smaller as a terminal's text is. Ctrl+= and Ctrl+- step it anywhere in the window, and Ctrl+0 puts back 13 | 13 |
-| **Row density** (Omarchy: row height) | Compact, Regular or Roomy. On macOS and Windows a step of 8 points either side of Regular, and taller where a large data size needs it; in the Omarchy look one, one and a half or two lines. The grid keeps the row at its top | Regular |
-| **Alternate row shading** (Omarchy: alternate rows) | On or off, in the table grid and the SQL editor's results | Off on macOS and Windows, on in the Omarchy look |
-| **Show column types** (Omarchy: column types) | On or off: the second line of the grid's header | On |
-| **Table list** | Grouped by prefix (Omarchy: tree) or Flat. The default for a connection whose list you have not switched; the sidebar's switch (Omarchy: `t`) sets the connection's own | Grouped by prefix |
-| **Window header** (Omarchy: connection bar) | Tint + stripe (Omarchy: tint + label), or Stripe only (Omarchy: label only). Production keeps its tint either way | Tint + stripe |
+| **Interface** | Classic or Omarchy. Classic is the system's own look: macOS's on a Mac, Windows' on Windows, and on Linux macOS's with its keys written with Ctrl. The window changes at once, and Settings stays open on Appearance. :look[In the classic look the control is beside the theme's tiles; in the Omarchy look it is the first row.]{all}:look[The control is beside the theme's tiles.]{mac win}:look[The control is the first row.]{omarchy} Reset to defaults leaves it as it is | Omarchy on Linux, Classic on macOS and Windows |
+| :look[**Theme** (macOS and Windows)]{all}:look[**Theme**]{mac win} | System, Light or Dark. System follows the system's light or dark as it changes, Auto on macOS too | System |
+| :look[**Theme** (Omarchy)]{all}:look[**Theme**]{omarchy} | Follow Omarchy, or pin the theme it shows now, which then stays when Omarchy switches. The row says the theme drawn, and under it the palette it gave | Follow Omarchy |
+| :look[**Interface scale** (macOS and Windows)]{all}:look[**Interface scale**]{mac win} | 90%, 100%, 110%, 125%, 150%, 175%, 200% or 250%: everything in the window, its text, controls, rows and spacing, on top of the display's own scale. The menu gives the body text each comes to, 12 to 33 px. :key[Mod+=] and :key[Mod+-] step through them anywhere in the window, and :key[Mod+0] puts back 100% | 100% |
+| :look[**Data font** (macOS and Windows)]{all}:look[**Data font**]{mac win} | The face of grid cells, the SQL editor and JSON on macOS, IBM Plex Mono or JetBrains Mono, or an installed monospace font, listed after them (Windows draws its data in Inter, and offers none), and its size, 11 to 16 points by halves. The interface scale applies on top: 12.5 points at 150% is drawn at 18.75 px | IBM Plex Mono, 12.5 pt |
+| :look[**Font** (Omarchy)]{all}:look[**Font**]{omarchy} | The system's monospace, as fontconfig resolves it, or a font you name in the file by its fontconfig name. The row says the font drawn; one fontconfig does not have is drawn as the system's monospace, and the row says so | System monospace |
+| :look[**Size** (Omarchy)]{all}:look[**Size**]{omarchy} | 9 to 32 points: everything in the window, which is drawn larger or smaller as a terminal's text is. :key[Ctrl+=] and :key[Ctrl+-] step it anywhere in the window, and :key[Ctrl+0] puts back 13 | 13 |
+| :look[**Row density** (Omarchy: row height)]{all}:look[**Row density**]{mac win}:look[**row height**]{omarchy} | Compact, Regular or Roomy. :look[On macOS and Windows a step of 8 points either side of Regular, and taller where a large data size needs it; in the Omarchy look one, one and a half or two lines.]{all}:look[A step of 8 points either side of Regular, and taller where a large data size needs it.]{mac win}:look[One, one and a half or two lines.]{omarchy} The grid keeps the row at its top | Regular |
+| :look[**Alternate row shading** (Omarchy: alternate rows)]{all}:look[**Alternate row shading**]{mac win}:look[**alternate rows**]{omarchy} | On or off, in the table grid and the SQL editor's results | :look[Off on macOS and Windows, on in the Omarchy look]{all}:look[Off]{mac win}:look[On]{omarchy} |
+| :look[**Show column types** (Omarchy: column types)]{all}:look[**Show column types**]{mac win}:look[**column types**]{omarchy} | On or off: the second line of the grid's header | On |
+| **Table list** | :look[Grouped by prefix (Omarchy: tree) or Flat]{all}:look[Grouped by prefix or Flat]{mac win}:look[tree or flat]{omarchy}. The default for a connection whose list you have not switched; the sidebar's switch :look[(Omarchy: `t`)]{all}:look[(`t`)]{omarchy} sets the connection's own | :look[Grouped by prefix]{mac win all}:look[tree]{omarchy} |
+| :look[**Window header** (Omarchy: connection bar)]{all}:look[**Window header**]{mac win}:look[**connection bar**]{omarchy} | :look[Tint + stripe (Omarchy: tint + label), or Stripe only (Omarchy: label only)]{all}:look[Tint + stripe, or Stripe only]{mac win}:look[tint + label, or label only]{omarchy}. Production keeps its tint either way | :look[Tint + stripe]{mac win all}:look[tint + label]{omarchy} |
 
 A third pane, **Editor**, sets how the SQL editor runs and types. Every
 open SQL editor follows each change at once, and so does the preview
@@ -56,37 +58,38 @@ laid out as Format would with the Keywords, Commas and Indent set (its
 the keybindings' cursor, the line numbers, the cursor's line and wrap as
 set. It can be read, selected and copied, not changed, and it never
 reaches a database. While it has the keyboard its border is in the
-accent, and Esc gives the keyboard back before a second closes the
-window; on the Omarchy screen its letters are the preview's then, and
-only Ctrl+E and the pane keys are the screen's.
+accent, and :key[Esc] gives the keyboard back before a second closes the
+window:look[; on the Omarchy screen its letters are the preview's then, and only :key[Ctrl+E] and the pane keys are the screen's]{omarchy all}.
 
 | Option | Choices | Default |
 | --- | --- | --- |
 | **New tabs run in** | Read-only transaction, or Follow connection. Read-only: a new SQL editor opens in Read-only on every connection, and its switch can still set it to Read-write. Follow connection: it opens in Read-write on a writable connection that is not production, as the [SQL editor guide](/tabletist/sql-editor/#read-only-and-read-write) says. A connection that opens read-only keeps every editor read-only either way. A change is for the tabs opened after it | Read-only transaction |
 | **Row limit** | 100, 500, 1,000, 5,000 or 10,000 rows for each statement, or No limit. The rows past the limit are not fetched; nothing is added to your SQL. **Show all** under a cut result fetches the rest | 1,000 |
 | **Timeout** | 5, 15 or 30 seconds, 1 or 5 minutes, or Off. A run still going then is cancelled and rolled back; Cancel works either way. **Run without timeout** runs a stopped run again with none | 30 s |
-| **⌘↩ runs** (Omarchy: ctrl+enter runs) | Statement at cursor, or Whole tab: every statement in order, stopping at the first error. A selection (with vim keys, a visual selection) always runs what it selects, whichever is set | Statement at cursor |
-| **Confirm UPDATE or DELETE without WHERE** (Omarchy: confirm write without where) | On or off. On, a run in Read-write asks before it sends an `UPDATE` or a `DELETE` with no `WHERE` or `LIMIT` of its own (a `WHERE` inside a subquery does not count; on MySQL, an inner join of the table with its `ON` counts as one; an `UPDATE` or a `DELETE` inside a `WITH` is asked about too): "Update every row in book_covers?", with about how many rows the table holds by the database's statistics, where the sidebar has loaded that count (SQLite keeps none). Cancel (Omarchy: `n`, Enter or Esc) sends nothing; Run anyway (Omarchy: `y`) runs it. A `TRUNCATE` asks either way. A tab in Read-only never asks: its runs cannot write | On |
-| **Keybindings** | Standard or Vim. Vim gives the SQL editor vim's normal, insert and visual modes, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them, with the mode at the start of the status line (macOS and Windows: of the footer). A change applies to the open editors at once, and one in insert mode goes to normal mode | Standard on macOS and Windows, Vim in the Omarchy look |
-| **Indent** | 2 spaces, 4 spaces or Tab: what Tab puts in at the cursor, or at the start of every line a selection touches, and Shift+Tab takes off them (with [vim keys](/tabletist/sql-editor/#vim), `>` and `<` too); and how far Format sets a `CASE`'s `WHEN` and `ELSE` in (four for Tab: the layout is set in spaces), as the preview's `CASE` shows. Enter keeps the indentation the line has, whatever is set | 2 spaces |
+| :look[**⌘↩ runs** (Omarchy: ctrl+enter runs)]{all}:look[**⌘↩ runs**]{mac}:look[**Ctrl+Enter runs**]{win}:look[**ctrl+enter runs**]{omarchy} | Statement at cursor, or Whole tab: every statement in order, stopping at the first error. A selection (with vim keys, a visual selection) always runs what it selects, whichever is set | Statement at cursor |
+| :look[**Confirm UPDATE or DELETE without WHERE** (Omarchy: confirm write without where)]{all}:look[**Confirm UPDATE or DELETE without WHERE**]{mac win}:look[**confirm write without where**]{omarchy} | On or off. On, a run in Read-write asks before it sends an `UPDATE` or a `DELETE` with no `WHERE` or `LIMIT` of its own (a `WHERE` inside a subquery does not count; on MySQL, an inner join of the table with its `ON` counts as one; an `UPDATE` or a `DELETE` inside a `WITH` is asked about too): "Update every row in book_covers?", with about how many rows the table holds by the database's statistics, where the sidebar has loaded that count (SQLite keeps none). Cancel :look[(Omarchy: `n`, Enter or Esc)]{all}:look[(`n`, :key[Enter] or :key[Esc])]{omarchy} sends nothing; Run anyway :look[(Omarchy: `y`)]{all}:look[(`y`)]{omarchy} runs it. A `TRUNCATE` asks either way. A tab in Read-only never asks: its runs cannot write | On |
+| **Keybindings** | Standard or Vim. Vim gives the SQL editor vim's normal, insert and visual modes, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them, with the mode at the start of :look[the status line (macOS and Windows: of the footer)]{all}:look[the footer]{mac win}:look[the status line]{omarchy}. A change applies to the open editors at once, and one in insert mode goes to normal mode | :look[Standard on macOS and Windows, Vim in the Omarchy look]{all}:look[Standard]{mac win}:look[Vim]{omarchy} |
+| **Indent** | 2 spaces, 4 spaces or Tab: what :key[Tab] puts in at the cursor, or at the start of every line a selection touches, and :key[Shift+Tab] takes off them (with [vim keys](/tabletist/sql-editor/#vim), `>` and `<` too); and how far Format sets a `CASE`'s `WHEN` and `ELSE` in (four for Tab: the layout is set in spaces), as the preview's `CASE` shows. :key[Enter] keeps the indentation the line has, whatever is set | 2 spaces |
 | **Autocomplete** | As you type, On Ctrl+Space (the list opens only when you ask), or Off. Keywords are offered in the case **Keywords** sets, upper case with Keep | As you type |
-| **Close brackets and quotes** (Omarchy: close brackets) | On or off. On, `(`, `[`, `{` and a quote (and a backtick, which quotes names on MySQL and SQLite) get their closing one after the cursor where nothing follows that it would split off. A quote is not paired inside a word, right after the same quote, or inside a string, a quoted name or a comment. A closing one typed before its twin steps over it, and Backspace takes both out while the pair is empty. Typed over a selection, the two go round it, which stays selected and undoes in one step. A paste, an input method's text, or two characters arriving at once go in as they come | On |
-| **Line numbers** | On or off on macOS and Windows; relative, absolute or off in the Omarchy look. On writes `absolute`; a `relative` set in the file shows as on and stays | On (absolute) on macOS and Windows, relative in the Omarchy look |
-| **Current line highlight** (macOS and Windows) | On or off: the line the cursor is on is filled while the editor has the keyboard (in the preview, with the keyboard or without it). Off, no line is filled, in the preview either. The Omarchy look has no row: it follows the key, set in the file | On |
+| :look[**Close brackets and quotes** (Omarchy: close brackets)]{all}:look[**Close brackets and quotes**]{mac win}:look[**close brackets**]{omarchy} | On or off. On, `(`, `[`, `{` and a quote (and a backtick, which quotes names on MySQL and SQLite) get their closing one after the cursor where nothing follows that it would split off. A quote is not paired inside a word, right after the same quote, or inside a string, a quoted name or a comment. A closing one typed before its twin steps over it, and :key[Backspace] takes both out while the pair is empty. Typed over a selection, the two go round it, which stays selected and undoes in one step. A paste, an input method's text, or two characters arriving at once go in as they come | On |
+| **Line numbers** | :look[On or off on macOS and Windows; relative, absolute or off in the Omarchy look]{all}:look[On or off]{mac win}:look[Relative, absolute or off]{omarchy}. :look[On writes `absolute`; a `relative` set in the file shows as on and stays]{mac win all} | :look[On (absolute) on macOS and Windows, relative in the Omarchy look]{all}:look[On (absolute)]{mac win}:look[Relative]{omarchy} |
+| :look[**Current line highlight** (macOS and Windows)]{all}:look[**Current line highlight**]{mac win} | On or off: the line the cursor is on is filled while the editor has the keyboard (in the preview, with the keyboard or without it). Off, no line is filled, in the preview either. :look[The Omarchy look has no row: it follows the key, set in the file]{all} | On |
 | **Wrap** | On or off. On, a line longer than the editor wraps at its width and the editor scrolls down alone. The line keeps one number, on its first row, and a click in the gutter beside any of its rows puts the cursor at its start. Off, long lines scroll sideways | Off |
-| **Keywords** (in Format · Cmd/Ctrl+Shift+F; Omarchy: format · `=` in normal mode) | UPPERCASE, lowercase or Keep: the case Format writes reserved words in. Keep leaves them as you typed them. Names, strings and comments never change | UPPERCASE on macOS and Windows, lowercase in the Omarchy look |
+| :look[**Keywords** (in Format · Cmd/Ctrl+Shift+F; Omarchy: format · `=` in normal mode)]{all}:look[**Keywords** (in Format · :key[Mod+Shift+F])]{mac win}:look[**Keywords** (in format · `=` in normal mode)]{omarchy} | UPPERCASE, lowercase or Keep: the case Format writes reserved words in. Keep leaves them as you typed them. Names, strings and comments never change | :look[UPPERCASE on macOS and Windows, lowercase in the Omarchy look]{all}:look[UPPERCASE]{mac win}:look[lowercase]{omarchy} |
 | **Commas** | Trailing (at the end of an item's line) or Leading (at the start of the next item's, on the edge of the river), in the lists Format breaks: a `SELECT`'s and a `WITH`'s. A comma with a comment after it, on its line or the next, stays at the end of its line | Trailing |
-| **Keep query history** (Omarchy: keep) | The last 100, 1,000 or 10,000 statements of each connection, on this computer, or Don't keep: every statement run from the SQL editor, a grid's save, a filter or sort you set, and agents' runs, as the [History tab](/tabletist/sql-editor/#history) shows them. Results are never kept. Don't keep records nothing more, and asks whether to delete what is kept (Omarchy: `D` deletes, `n` keeps). **Show History** beside it (Omarchy: Enter) shows the window's History tab | Last 1,000 |
+| :look[**Keep query history** (Omarchy: keep)]{all}:look[**Keep query history**]{mac win}:look[**keep**]{omarchy} | The last 100, 1,000 or 10,000 statements of each connection, on this computer, or Don't keep: every statement run from the SQL editor, a grid's save, a filter or sort you set, and agents' runs, as the [History tab](/tabletist/sql-editor/#history) shows them. Results are never kept. Don't keep records nothing more, and asks whether to delete what is kept :look[(Omarchy: `D` deletes, `n` keeps)]{all}:look[(`D` deletes, `n` keeps)]{omarchy}. **Show History** beside it :look[(Omarchy: Enter)]{all}:look[(:key[Enter])]{omarchy} shows the window's History tab | Last 1,000 |
 
+::::look{mac win all}
 :::caution
 On macOS and Windows the Editor pane's **Clear history…** deletes the
 history of every connection, once you say so; a History tab's own clears
 its connection's alone.
 :::
+::::
 
 A fourth pane, **Keyboard**, lists every command's keys and the scope
-each works in, and changes them: a click on a shortcut (Enter in the
-Omarchy look) records new keys, which are saved at once.
+each works in, and changes them: a click on a shortcut :look[(Enter in the Omarchy look)]{all}:look[(:key[Enter])]{omarchy}
+records new keys, which are saved at once.
 [Changing a key](/tabletist/keyboard-shortcuts/#changing-a-key)
 says how, and [The keys](/tabletist/settings-file/#the-keys) how they are kept.
 
@@ -112,14 +115,13 @@ Tabletist cannot replace itself (another tool's copy, a release with no
 build for this computer, and Windows, which updates from the release
 page), **Release notes on GitHub** takes the place of **Download and
 install**. While a version is offered, Updates has a dot in the window's
-list of panes (Omarchy: a `●` after `updates`), and the Omarchy look's
-status line says `0.4.0 available · :update` for 8 seconds, once a day
-at most. Nothing opens over your work.
+list of panes :look[(Omarchy: a `●` after `updates`)]{all}:look[(a `●` after `updates`)]{omarchy}:look[, and the Omarchy look's status line says `0.4.0 available · :update` for 8 seconds, once a day at most]{omarchy all}.
+Nothing opens over your work.
 
-**Download and install** (Omarchy: `U`) downloads the version offered
+**Download and install** :look[(Omarchy: `U`)]{all}:look[(`U`)]{omarchy} downloads the version offered
 beside the app, in a folder of its own (`.tabletist-update-…`, deleted on
 a cancel or a failure, and by the next download), and the card shows how
-much came and about how long is left, with **Cancel** (Omarchy: Ctrl+C).
+much came and about how long is left, with **Cancel** :look[(Omarchy: Ctrl+C)]{all}:look[(:key[Ctrl+C])]{omarchy}.
 When the network goes, or is not there as the download starts, the card
 says **Waiting for the network** and the download tries again every 2
 seconds, and goes on where it stopped once the network is back; after 10
@@ -137,7 +139,7 @@ that never came whole says **Couldn't download 0.4.0**, with **Try
 again**.
 
 Once it verified, the card says **0.4.0 is ready to install**, with
-**Restart now** (Omarchy: `U`) and **Later**, which closes Settings and
+**Restart now** :look[(Omarchy: `U`)]{all}:look[(`U`)]{omarchy} and **Later**, which closes Settings and
 keeps it ready; on macOS the start screen says `0.4.0 is ready ·
 Restart`. It installs only when you choose Restart now: a quit does not
 install it, and the next launch offers it again. Restart now first looks
@@ -149,12 +151,12 @@ its save dialog. With any of them, the card says **Finish your
 work first** and lists them (`Bookshop · dev: 3 unsaved edits in
 book_covers`, `Bookshop · dev: query running for 1 min 12 s`,
 `Bookshop · dev: exporting reviews.csv`), with
-**Restart when done** (Omarchy: `U`), which restarts as soon as the list
+**Restart when done** :look[(Omarchy: `U`)]{all}:look[(`U`)]{omarchy}, which restarts as soon as the list
 is empty and no other dialog is open, and **Show them**, which closes Settings and
 brings the first window with work forward, on its tab. Nothing is
 dropped to restart. Once Restart when done is chosen, the card says
-`Tabletist restarts once this is done:`, and **Don't restart** (Omarchy:
-`U` again) takes it back. Where only another dialog is open, such as About
+`Tabletist restarts once this is done:`, and **Don't restart**
+:look[(Omarchy: `U` again)]{all}:look[(`U` again)]{omarchy} takes it back. Where only another dialog is open, such as About
 or quick open, the restart waits for it to close.
 
 While the restart begins, the card says **Installing 0.4.0…**. Tabletist
@@ -173,14 +175,16 @@ back too. The card says Couldn't install too where the installer did not
 start. `relaunch.json` is then deleted, as it is by the new version once
 read.
 
+:::look{omarchy all}
 `:update` in the Omarchy look shows the pane and checks; where it finds a
 version Tabletist can install, the footer asks `install 0.4.0 and
 restart? [y] yes [N] no`. `y` downloads it and restarts once it is ready,
-with the same look for work first; `n`, `N` or Esc leaves it offered.
+with the same look for work first; `n`, `N` or :key[Esc] leaves it offered.
+:::
 
 | Option | Choices | Default |
 | --- | --- | --- |
-| **Check for updates** | Every day, Every week or Only when I ask. A check runs at launch when the last one that worked is older than that, then again at that interval while Tabletist is open, and waits for a running query to end. **Check now** under it (Omarchy: `c`) checks whatever it says, and so do **Tabletist › Check for Updates…** on macOS, **Help › Check for Updates…** on Windows and `:update` in the Omarchy look | Every day |
+| **Check for updates** | Every day, Every week or Only when I ask. A check runs at launch when the last one that worked is older than that, then again at that interval while Tabletist is open, and waits for a running query to end. **Check now** under it :look[(Omarchy: `c`)]{all}:look[(`c`)]{omarchy} checks whatever it says, and so :look[do **Tabletist › Check for Updates…** on macOS, **Help › Check for Updates…** on Windows and `:update` in the Omarchy look]{all}:look[does **Tabletist › Check for Updates…**]{mac}:look[does **Help › Check for Updates…**]{win}:look[does `:update`]{omarchy} | Every day |
 
 The check is one request to
 `https://api.github.com/repos/igor-alexandrov/tabletist/releases/latest`,
@@ -189,13 +193,11 @@ which sends a user agent of this version, the system and the processor
 and nothing else: no cookie, no ID, nothing of your databases. It gives
 up after 10 seconds. A check that fails does not count as a check: a
 scheduled one tries again an interval later. Drafts and pre-releases are
-never offered. **Skip this version** (Omarchy: `S`) sets `updates.skip`:
+never offered. **Skip this version** :look[(Omarchy: `S`)]{all}:look[(`S`)]{omarchy} sets `updates.skip`:
 that version is not offered by a scheduled check, and a newer one is. A
 check you ask for offers it anyway.
 
-On macOS and Windows the window shows where the settings file is, and can
-reveal it in your file manager, export it, or reset the options of the
-pane it shows (on the Editor pane, every key of the `[editor.…]` tables). On the Agents pane, a reset leaves the server's switch as
-it is. In the Omarchy look the file is shown beside the options.
+:look[On macOS and Windows the window shows where the settings file is, and can reveal it in your file manager, export it, or reset the options of the pane it shows (on the Editor pane, every key of the `[editor.…]` tables). On the Agents pane, a reset leaves the server's switch as it is.]{mac win all}
+:look[In the Omarchy look the file is shown beside the options.]{omarchy all}
 
 <a class="shot" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look, with settings.toml beside the options" width="2880" height="1800" loading="lazy"></a>
````

- [ ] **Step 2: Check the reading with every look written out**

Run: `npm run check`
Expected: PASS, `check: 24 pages`.

Compare `dist/settings-window.md` with the page before this task, spaces collapsed and the title line dropped. Expected: one difference, the Interface scale keys, `Cmd+= and Cmd+- (Ctrl on Windows) ... Cmd+0` now `Cmd/Ctrl+= and Cmd/Ctrl+- ... Cmd/Ctrl+0`.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/settings-window.md
git commit -m "Mark the Settings window page for each look"
```

### Task 3: Settings file

**Files:**
- Modify: `docs/src/content/docs/settings-file.md`

- [ ] **Step 1: Mark the page**

The same rules. The list of lines that are ignored has an item for macOS and Windows and one for the Omarchy look: each is a list item made of passages alone. A key with an Omarchy value that is not Windows' and sits in parentheses gets a version per look, so the reading with every look written out keeps `(Cmd+1 to 9)`.

````diff
diff --git a/docs/src/content/docs/settings-file.md b/docs/src/content/docs/settings-file.md
index a1d0d385..d4d558bc 100644
--- a/docs/src/content/docs/settings-file.md
+++ b/docs/src/content/docs/settings-file.md
@@ -82,9 +82,9 @@ check = "daily"
 | `data.page_size` | 10 to 10000. A table takes a new size when it next loads (opened, refreshed, sorted, filtered or reconnected), not while you page through it | `1000` |
 | `data.timestamps` | `"second"` or `"full"` | `"second"` |
 | `data.tz` | `"system"`, `"utc"` or a zone such as `"America/New_York"`. A name the zone database does not know is a line that cannot be read. A PostgreSQL `timestamptz` value is shown and edited in this zone, a copy gives it as the server sent it, and one you type without an offset is sent with this zone's | `"system"` |
-| `data.group_digits` | `true` or `false` | Not set: grouped on macOS and Windows, not in the Omarchy look |
+| `data.group_digits` | `true` or `false` | :look[Not set: grouped on macOS and Windows, not in the Omarchy look]{all}:look[Not set: grouped]{mac win}:look[Not set: not grouped]{omarchy} |
 | `data.value_tags` | `true` or `false` | `true` |
-| `data.date_picker` | `true` or `false`. The calendar (the month and the time fields) under the editor of a date, a time or a timestamp; the line that says what is stored shows either way. `:set calendar` and `:set nocalendar` set it in the Omarchy look | `true` |
+| `data.date_picker` | `true` or `false`. The calendar (the month and the time fields) under the editor of a date, a time or a timestamp; the line that says what is stored shows either way. :look[`:set calendar` and `:set nocalendar` set it in the Omarchy look]{omarchy all} | `true` |
 | `safety.production_read_only` | `true` or `false`. Where the **Open read-only** box of a new production connection starts; the connection is saved with its box set, so a change here changes no saved connection | `true` |
 | `safety.confirm_close_edits` | `true` asks before pending changes are dropped; `false` discards them without asking. While a save runs, what would drop them does nothing until it ends, and closing the window asks either way | `true` |
 | `safety.idle_disconnect` | `"never"`, `"5m"`, `"15m"`, `"30m"`, `"1h"` or `"4h"`. A connection left unused that long has its server session closed; its tabs stay as they were, and it connects again when you next refresh, page, open a table, run or save. Never while changes are pending or something is still loading, running or saving | `"30m"` |
@@ -92,25 +92,25 @@ check = "daily"
 | `editor.run.new_tab` | `"read-only"` or `"connection"` | `"read-only"` |
 | `editor.run.limit` | 1 to 10000 rows for each statement, or `0` for no limit | `1000` |
 | `editor.run.timeout` | `"1s"` … `"3600s"` or `"1m"` … `"60m"`, or `"off"`. A longer one is a line that cannot be read | `"30s"` |
-| `editor.run.run` | `"statement"` or `"all"`: what Cmd/Ctrl+Return runs | `"statement"` |
+| `editor.run.run` | `"statement"` or `"all"`: what :key[Mod+Enter]{omarchy="Ctrl+Enter"} runs | `"statement"` |
 | `editor.run.confirm_unsafe_writes` | `true` or `false` | `true` |
-| `editor.typing.keys` | `"standard"` or `"vim"` | Not set: standard on macOS and Windows, vim in the Omarchy look |
+| `editor.typing.keys` | `"standard"` or `"vim"` | :look[Not set: standard on macOS and Windows, vim in the Omarchy look]{all}:look[Not set: standard]{mac win}:look[Not set: vim]{omarchy} |
 | `editor.typing.indent` | `2`, `4` or `"tab"` | `2` |
 | `editor.typing.autocomplete` | `"typing"`, `"manual"` or `"off"` | `"typing"` |
 | `editor.typing.close_pairs` | `true` or `false` | `true` |
-| `editor.typing.line_numbers` | `"absolute"`, `"relative"` or `"off"` | Not set: absolute on macOS and Windows, relative in the Omarchy look |
+| `editor.typing.line_numbers` | `"absolute"`, `"relative"` or `"off"` | :look[Not set: absolute on macOS and Windows, relative in the Omarchy look]{all}:look[Not set: absolute]{mac win}:look[Not set: relative]{omarchy} |
 | `editor.typing.highlight_line` | `true` or `false` | `true` |
 | `editor.typing.wrap` | `true` or `false` | `false` |
-| `editor.format.keywords` | `"upper"`, `"lower"` or `"keep"` | Not set: upper on macOS and Windows, lower in the Omarchy look |
+| `editor.format.keywords` | `"upper"`, `"lower"` or `"keep"` | :look[Not set: upper on macOS and Windows, lower in the Omarchy look]{all}:look[Not set: upper]{mac win}:look[Not set: lower]{omarchy} |
 | `editor.format.commas` | `"trailing"` or `"leading"` | `"trailing"` |
 | `editor.history.keep` | 0 to 100000 statements kept for each connection, from every source; `0` keeps none. A smaller number deletes the oldest past it | `1000` |
 | `appearance.look` | `"classic"` or `"omarchy"`. Written once you set it; an edit of the file switches the window at once | Not set: the system's own look, the Omarchy look on Linux |
 | `appearance.ui_scale` | `0.9`, `1.0`, `1.1`, `1.25`, `1.5`, `1.75`, `2.0` or `2.5`, where **Interface** is Classic, on every system. The `interface_size` of older versions (`"small"`, `"default"`, `"large"`) is read as `0.9`, `1.0` and `1.1`, and the first start writes it as `ui_scale` in its place; `"default"` leaves no line at all, since `1.0` is not written. Where the file has both, `ui_scale` is read and `interface_size` stays until the scale is next changed. Any other value is reported and read as if the line were not there: an `interface_size` beside it stands for it, and neither line moves until the scale is changed; with none, a start draws 100% and a live edit keeps the last good scale | `1.0` |
-| `appearance.font` | On macOS the data's face, `"IBM Plex Mono"`, `"JetBrains Mono"` or the family name of an installed font (`"Menlo"`); `"monospace"` is IBM Plex Mono too, and a name no installed font has is drawn as IBM Plex Mono, which the window says. Linux's classic look offers `"IBM Plex Mono"` and `"JetBrains Mono"`, and draws another name the file gives as fontconfig finds it. Windows draws its data in Inter, whatever it says. In the Omarchy look a fontconfig name (`"Fira Code"`); `"monospace"` is the system's. Written once you set it | Not set: IBM Plex Mono, or the system's monospace |
-| `appearance.font_size` | Points, whole or by halves (`13`, `12.5`). On macOS and Windows the data's, 11 to 16; in the Omarchy look all of it, 9 to 32. A size past a look's range is drawn at its nearest end. Written once you set it | Not set: 12.5 on macOS and Windows, 13 in the Omarchy look |
-| `appearance.theme` | On macOS and Windows `"system"`, `"light"` or `"dark"`. In the Omarchy look `"omarchy"`, or a theme to pin: an Omarchy theme's name (`"Tokyo Night"`), a palette file in the `themes` folder (`"Nord.json"`; its name alone where no Omarchy theme has it), or a path that starts with `/` or `~/` to a palette file or an Omarchy theme's folder. A value meant for the other looks is drawn as not set and stays in the file | Not set: the system's light or dark, or the Omarchy theme |
+| `appearance.font` | :look[On macOS the data's face, `"IBM Plex Mono"`, `"JetBrains Mono"` or the family name of an installed font (`"Menlo"`); `"monospace"` is IBM Plex Mono too, and a name no installed font has is drawn as IBM Plex Mono, which the window says. Linux's classic look offers `"IBM Plex Mono"` and `"JetBrains Mono"`, and draws another name the file gives as fontconfig finds it. Windows draws its data in Inter, whatever it says.]{mac win all} :look[In the Omarchy look a fontconfig name (`"Fira Code"`); `"monospace"` is the system's.]{omarchy all} Written once you set it | :look[Not set: IBM Plex Mono, or the system's monospace]{all}:look[Not set: IBM Plex Mono]{mac win}:look[Not set: the system's monospace]{omarchy} |
+| `appearance.font_size` | Points, whole or by halves (`13`, `12.5`). :look[On macOS and Windows the data's, 11 to 16; in the Omarchy look all of it, 9 to 32.]{all}:look[The data's, 11 to 16.]{mac win}:look[All of it, 9 to 32.]{omarchy} A size past a look's range is drawn at its nearest end. Written once you set it | :look[Not set: 12.5 on macOS and Windows, 13 in the Omarchy look]{all}:look[Not set: 12.5]{mac win}:look[Not set: 13]{omarchy} |
+| `appearance.theme` | :look[On macOS and Windows `"system"`, `"light"` or `"dark"`.]{mac win all} :look[In the Omarchy look `"omarchy"`, or a theme to pin: an Omarchy theme's name (`"Tokyo Night"`), a palette file in the `themes` folder (`"Nord.json"`; its name alone where no Omarchy theme has it), or a path that starts with `/` or `~/` to a palette file or an Omarchy theme's folder.]{omarchy all} A value meant for the other looks is drawn as not set and stays in the file | :look[Not set: the system's light or dark, or the Omarchy theme]{all}:look[Not set: the system's light or dark]{mac win}:look[Not set: the Omarchy theme]{omarchy} |
 | `appearance.grid.row_height` | `"compact"`, `"regular"` or `"roomy"` | `"regular"` |
-| `appearance.grid.zebra` | `true` or `false`. Written once you set it; without it, the look's default | Not set: off on macOS and Windows, on in the Omarchy look |
+| `appearance.grid.zebra` | `true` or `false`. Written once you set it; without it, the look's default | :look[Not set: off on macOS and Windows, on in the Omarchy look]{all}:look[Not set: off]{mac win}:look[Not set: on]{omarchy} |
 | `appearance.grid.column_types` | `true` or `false` | `true` |
 | `appearance.grid.table_list` | `"tree"` or `"flat"`: how a connection lists its tables until you switch its own | `"tree"` |
 | `appearance.env.bar` | `"tint"` or `"label"`. Production is tinted either way | `"tint"` |
@@ -119,15 +119,14 @@ check = "daily"
 | `mcp.notify` | `true` tells you when an agent connects: a notification on Linux, the Dock icon bouncing on macOS, the taskbar button flashing on Windows | `true` |
 | `updates.check` | `"daily"`, `"weekly"` or `"never"`. `"never"` checks only when you ask | `"daily"` |
 | `updates.skip` | A version, `"0.4.0"` (a `v` before it is read too): the one **Skip this version** stops offering. An empty string skips none | Not set |
-| `connections.group_by` | `"groups"` or `"environment"`: how the connection picker heads its connections. Tabletist sets it when you switch the picker between **Groups** and **Environment** (`g` in the Omarchy look) | `"groups"` |
+| `connections.group_by` | `"groups"` or `"environment"`: how the connection picker heads its connections. Tabletist sets it when you switch the picker between **Groups** and **Environment** :look[(`g` in the Omarchy look)]{omarchy all} | `"groups"` |
 
 `show_system_schemas` is set only in the file, and so is a pin by a
 name or a path other than the Omarchy theme of the moment, and a font by
 its fontconfig name. The SQL editor's **Limit** and **Timeout** menus set
 `editor.run.limit` and `editor.run.timeout`, which every open SQL editor
-follows. The size keys, wherever the keyboard is, set `ui_scale` on
-macOS (Cmd+= Cmd+- Cmd+0) and Windows (Ctrl+= Ctrl+- Ctrl+0), and
-`font_size` in the Omarchy look (`ctrl+=` `ctrl+-` `ctrl+0`).
+follows. The size keys, wherever the keyboard is, set
+:look[`ui_scale` on macOS (Cmd+= Cmd+- Cmd+0) and Windows (Ctrl+= Ctrl+- Ctrl+0), and `font_size` in the Omarchy look (`ctrl+=` `ctrl+-` `ctrl+0`)]{all}:look[`ui_scale` (:key[Mod+=] :key[Mod+-] :key[Mod+0])]{mac win}:look[`font_size` (:key[Ctrl+=] :key[Ctrl+-] :key[Ctrl+0])]{omarchy}.
 
 A line that cannot be read is ignored and reported in the Settings window,
 and its key keeps its last good value: the one it had before the edit, or
@@ -162,14 +161,13 @@ table = ["cmd+'"]
 
 A line gives a command keys in a scope: the keys, then the command's id,
 its name in snake case (`delete_row`, `run_all`, `open_referenced_row`,
-`toggle_sidebar`). `:keys default` in the Omarchy look lists every one
-with its keys. Keys are what is held, `cmd`, `ctrl`, `alt` and `shift`,
+`toggle_sidebar`). :look[`:keys default` in the Omarchy look lists every one with its keys.]{omarchy all} Keys are what is held, `cmd`, `ctrl`, `alt` and `shift`,
 joined by `+`, then the key: a letter or a digit, one of `,` `.` `'` `[`
 `]` `/` `=` `-` `;` `` ` `` `\`, or one of `enter`, `esc`, `tab`, `space`,
 `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`,
-`pgup`, `pgdn` and `f1` to `f19`. On Windows `cmd` is Ctrl. The Omarchy
-look also takes typed keys (`gd`, `D`) and lines of its prompt (`:w`).
-The window writes the Mac's keys as symbols (⌥⌘D); the file never does.
+`pgup`, `pgdn` and `f1` to `f19`. :look[On Windows `cmd` is Ctrl.]{win all}
+:look[The Omarchy look also takes typed keys (`gd`, `D`) and lines of its prompt (`:w`).]{omarchy all}
+:look[The window writes the Mac's keys as symbols (⌥⌘D); the file never does.]{mac all}
 
 | Scope | Table on macOS and Windows | Table in the Omarchy look |
 | --- | --- | --- |
@@ -188,29 +186,22 @@ The window writes the Mac's keys as symbols (⌥⌘D); the file never does.
 Each look reads the other's names too; a table Tabletist adds has the
 name of the look it runs in. A line's keys take the place of the
 command's keys of their kind in that scope: a chord of its chords, typed
-keys of its typed keys, a line of its lines, so
-`"ctrl+alt+s" = "save_changes"` in the Omarchy look leaves `:w` as it is.
+keys of its typed keys, a line of its
+lines:look[, so `"ctrl+alt+s" = "save_changes"` in the Omarchy look leaves `:w` as it is]{omarchy all}.
 `[keys.unbind]` lists, by scope, default keys that do nothing; a command
 whose keys are all there has none. A swap writes both lines, the moved one
 with a comment that says whose keys they were.
 
 A line is ignored, the command keeps its default keys, and the line is
-reported (red in the Omarchy look's file pane, by its number in the
-window's footer on macOS and Windows) when:
+reported :look[(red in the Omarchy look's file pane, by its number in the window's footer on macOS and Windows)]{all}:look[(by its number in the window's footer)]{mac win}:look[(red in the file pane)]{omarchy} when:
 
 - its table, its keys or its command is one Tabletist does not know;
 - the command has no keys in that scope, or its keys cannot be changed:
-  the keys that move, a range of digits (Cmd+1 to 9), a key that works only
+  the keys that move, a range of digits :look[(Cmd+1 to 9)]{all}:look[(:key[Mod+1 to 9])]{mac win}:look[(:key[Ctrl+Shift+1 to 9])]{omarchy}, a key that works only
   while something shows (the completion list, the large editor);
 - the keys are of a kind the command is not read by in the look;
-- the system keeps them: on macOS Cmd+Q, Cmd+W, Cmd+H, Cmd+Option+H,
-  Cmd+M, Cmd+Tab, Cmd+Space, Ctrl+Cmd+F, Cmd+, and Cmd+C, Cmd+V, Cmd+X,
-  Cmd+Z, Cmd+Shift+Z, Cmd+A; on Windows Alt+F4 and Ctrl+C, Ctrl+V, Ctrl+X,
-  Ctrl+Z, Ctrl+Shift+Z, Ctrl+A. On macOS and Windows a key alone needs
-  Cmd, Ctrl or Alt with it, or is a function key;
-- in the Omarchy look they hold Super, are Esc, are one of vim's insert
-  keys (`ctrl+w`, `ctrl+h`, `ctrl+u`, `ctrl+r`) in an editor, or are
-  letters that start with a digit;
+- :look[the system keeps them: on macOS Cmd+Q, Cmd+W, Cmd+H, Cmd+Option+H, Cmd+M, Cmd+Tab, Cmd+Space, Ctrl+Cmd+F, Cmd+, and Cmd+C, Cmd+V, Cmd+X, Cmd+Z, Cmd+Shift+Z, Cmd+A; on Windows Alt+F4 and Ctrl+C, Ctrl+V, Ctrl+X, Ctrl+Z, Ctrl+Shift+Z, Ctrl+A. On macOS and Windows a key alone needs Cmd, Ctrl or Alt with it, or is a function key;]{all}:look[the system keeps them: :key[Cmd+Q], :key[Cmd+W], :key[Cmd+H], :key[Cmd+Option+H], :key[Cmd+M], :key[Cmd+Tab], :key[Cmd+Space], :key[Ctrl+Cmd+F], :key[Cmd+,] and :key[Cmd+C], :key[Cmd+V], :key[Cmd+X], :key[Cmd+Z], :key[Cmd+Shift+Z], :key[Cmd+A]. A key alone needs :key[Cmd], :key[Ctrl] or :key[Option] with it, or is a function key;]{mac}:look[the system keeps them: :key[Alt+F4] and :key[Ctrl+C], :key[Ctrl+V], :key[Ctrl+X], :key[Ctrl+Z], :key[Ctrl+Shift+Z], :key[Ctrl+A]. A key alone needs :key[Ctrl] or :key[Alt] with it, or is a function key;]{win}
+- :look[in the Omarchy look they hold Super, are Esc, are one of vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`, `ctrl+r`) in an editor, or are letters that start with a digit;]{all}:look[they hold :key[Super], are :key[Esc], are one of vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`, `ctrl+r`) in an editor, or are letters that start with a digit;]{omarchy}
 - another command has them where both work: in the same scope, or in the
   whole window. Of two lines, the later gives way. Two lines that trade
   keys stand together.
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS, `check: 24 pages`. `dist/settings-file.md` against the page before: one difference, `Cmd/Ctrl+Return runs` now `Cmd/Ctrl+Enter runs`.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/settings-file.md
git commit -m "Mark the settings file page for each look"
```

### Task 4: Check by eye, then the pull request

Not a test: in headless Chromium (`playwright-core`, `executablePath: '/usr/bin/chromium'`, outside the repository), with `npx astro preview --port 4329`:

1. Each look on both pages: the option rows shown (macOS and Windows 40 on Settings window, Omarchy 39, no JavaScript 43), `#theme-omarchy` hidden in macOS and shown in Omarchy, the Omarchy look's names ("row height", "connection bar"), keys as caps.
2. The words of other looks left in each view are about systems (the Interface option, the Dock icon, update checks) or compare the looks on purpose (the scope table).
3. No console error. Light and dark.

Stop the preview after. Screenshots stay out of the repository. Commit this plan, push, and open the pull request against `main`, saying it holds run 1's commits until #425 merges.
