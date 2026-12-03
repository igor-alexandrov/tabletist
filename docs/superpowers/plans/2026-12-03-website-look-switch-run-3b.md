# The website's look switch, run 3b: Linux's classic look, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give Linux's classic look a look of its own on the website: a fourth look, `linux`, in a menu that replaces the radio group, with the pages marked so far read again for it.

**Architecture:** `linux` joins the markers' looks (`looks.mjs`). It reads Windows' keys, as the app binds them (`Layout::Windows`), so a `:key` gives it no value of its own and the reading with every look written out does not change. The switch becomes a `<select>` drawn as Starlight's theme menu. A sweep names `linux` in every passage for the classic looks, but for what macOS or Windows does as a system, and gives Linux its own words where its system differs.

**Tech Stack:** Astro 7.3.6, Starlight 0.43.2, `node --test`.

**Spec:** `docs/superpowers/specs/2026-12-02-website-look-switch-design.md`, section 11 and How it ships. Run 3a's plan: `docs/superpowers/plans/2026-12-03-website-look-switch-run-3a.md`.

This is run 3b of 5. It builds on run 3a (#427), which builds on run 2 (#426); run 3c marks Connections and the other pages for four looks, run 4 the Looks group.

## Files

- Modify `docs/src/markdown/looks.mjs`, its tests and `directives.test.mjs`, `written.test.mjs`; `docs/scripts/check.mjs`; `AGENTS.md`.
- Modify `docs/src/components/LookSwitch.astro`, `ThemeProvider.astro`, `docs/src/styles/tabletist.css`.
- Modify the pages marked so far: `keyboard-shortcuts.md`, `settings-window.md`, `settings-file.md`, `browsing-data.md`, `editing-data.md`, `sql-editor.md`, `agents.md`.

Run `npm`, `node` and `npx` from `docs/` and `git` from the repository root. Every commit builds.

## What the app does in Linux's classic look

Checked against the code, so the sweep needs no guess:

- Keys: `Layout::Windows` (`crates/tabletist-core/src/keymap.rs`) binds and writes them, so they are Windows' keys, written out, with Windows' names. The keys the system keeps are Windows' (`reserved`), and `cmd` in the settings file is Ctrl.
- No menu bar: `crates/tabletist-menubar` builds one on macOS and Windows only. So no **File**, **View**, **Help** or **Tabletist** menu.
- The window is the classic look's (the macOS one): quick open, toasts, the Settings window and its panes, the footer.
- The export toast's button says **Show in folder** (`src/ui/export_toast.rs`: Show in Finder on macOS only); the save panel is the desktop's.

## The sweep's rules

- A passage that names `mac` and `win`, or `win` alone, names `linux` too, right after `win`.
- Not for macOS or Windows the system: the File menu's **Export…** and **Export a Table…**, **Help › Check for Updates…**, the font Windows draws in Inter, "On Windows `cmd` is Ctrl".
- Where an `all` passage's words say "On macOS and Windows", Linux gets its own words beside it: the settings file's `appearance.theme` values, the Settings window's settings-file sentence and the caution about **Clear history…**, `cmd` being Ctrl.
- Where Linux's system differs, Linux gets its own words: the desktop's save panel, the toasts' passage without **File › Export…**, quick open without the File menu in a SQL editor's export, Check now alone for updates, IBM Plex Mono as the font's default.
- **File › Import…** and the menu bar's sentence on Keyboard shortcuts become passages for macOS and Windows (and the reading with every look written out), as Linux's classic look and the Omarchy look have no menu bar.

---

### Task 1: The `linux` look in the markers

**Files:**
- Modify: `docs/src/markdown/looks.mjs`, `docs/scripts/check.mjs`, `AGENTS.md`
- Test: `docs/src/markdown/looks.test.mjs`, `docs/src/markdown/directives.test.mjs`, `docs/src/markdown/written.test.mjs`

- [ ] **Step 1: Write the failing tests**

````diff
diff --git i/docs/src/markdown/looks.test.mjs w/docs/src/markdown/looks.test.mjs
index 827867ef..ebe7ccf2 100644
--- i/docs/src/markdown/looks.test.mjs
+++ w/docs/src/markdown/looks.test.mjs
@@ -8,6 +8,7 @@ test('Mod is Cmd in the macOS look and Ctrl in the others', () => {
 	assert.equal(keyFor('mac', 'Mod+Alt+C'), 'Cmd+Alt+C');
 	assert.equal(keyFor('win', 'Mod+Alt+C'), 'Ctrl+Alt+C');
 	assert.equal(keyFor('omarchy', 'Mod+Alt+C'), 'Ctrl+Alt+C');
+	assert.equal(keyFor('linux', 'Mod+Alt+C'), 'Ctrl+Alt+C');
 	assert.equal(keyFor('mac', 'Mod'), 'Cmd');
 	// So is a Mod alone before a comma or a word.
 	assert.equal(keyFor('mac', 'Mod, Alt'), 'Cmd, Alt');
@@ -20,6 +21,8 @@ test("a look's own key stands instead of the label", () => {
 	assert.equal(keyFor('omarchy', 'Mod+Alt+C', { omarchy: '`gy`' }), '`gy`');
 	assert.equal(keyFor('win', 'Ctrl+Cmd+1', { win: 'Alt+1' }), 'Alt+1');
 	assert.equal(keyFor('mac', 'Ctrl+Cmd+1', { win: 'Alt+1' }), 'Ctrl+Cmd+1');
+	// Linux's classic look binds the Windows look's keys.
+	assert.equal(keyFor('linux', 'Ctrl+Cmd+1', { win: 'Alt+1' }), 'Alt+1');
 });
 
 test('the reading with every look written out', () => {
@@ -34,6 +37,11 @@ test('the reading with every look written out', () => {
 	assert.equal(writtenKey('Mod+W', {}, only('mac')), 'Cmd+W');
 	assert.equal(writtenKey('Mod+W', { omarchy: 'Ctrl+W' }, only('omarchy')), 'Ctrl+W');
 	assert.equal(writtenKey('Ctrl+Space', {}, only('win', 'omarchy')), 'Ctrl+Space');
+	// Linux's classic look reads as Windows: "Ctrl" and "on Windows" say its keys.
+	assert.equal(writtenKey('Mod+W', {}, only('mac', 'win', 'linux')), 'Cmd/Ctrl+W');
+	assert.equal(writtenKey('Mod+W', {}, only('linux')), 'Ctrl+W');
+	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }, only('linux')), 'Alt+1');
+	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }, only('mac', 'linux')), 'Ctrl+Cmd+1 on macOS, Alt+1 on Windows');
 });
 
 test('the macOS look draws modifiers as symbols, in its menus’ order, and names keys as a Mac does', () => {
@@ -55,7 +63,8 @@ test('the macOS look draws modifiers as symbols, in its menus’ order, and name
 });
 
 test('passages narrow the looks that see what is in them', () => {
-	assert.deepEqual([...seenThrough([])], ['mac', 'win', 'omarchy']);
+	assert.deepEqual([...seenThrough([])], ['mac', 'win', 'linux', 'omarchy']);
+	assert.deepEqual([...seenThrough([['mac', 'win', 'linux']])], ['mac', 'win', 'linux']);
 	assert.deepEqual([...seenThrough([['mac', 'win']])], ['mac', 'win']);
 	assert.deepEqual([...seenThrough([['mac', 'win'], ['win', 'omarchy']])], ['win']);
 	assert.deepEqual([...seenThrough([['all']])], []);
@@ -69,10 +78,13 @@ test('a Mod the Omarchy look sees needs a key of its own', () => {
 	assert.doesNotThrow(() => checkKey('Mod+I', {}, only('mac', 'win')));
 	assert.doesNotThrow(() => checkKey('Ctrl+P', {}, only('mac', 'win', 'omarchy')));
 	assert.throws(() => checkKey('', {}, only('mac')), /has no key/);
+	// Linux's classic look reads Mod as Ctrl, and takes Windows' key, not one of its own.
+	assert.doesNotThrow(() => checkKey('Mod+I', {}, only('mac', 'win', 'linux')));
+	assert.throws(() => checkKey('Mod+I', { linux: 'Ctrl+I' }, only('linux')), /names linux, not one of mac, win, omarchy/);
 });
 
 test('a key only the reading with every look written out sees is written, and checked, for every look', () => {
-	assert.deepEqual([...writtenFor(only())], ['mac', 'win', 'omarchy']);
+	assert.deepEqual([...writtenFor(only())], ['mac', 'win', 'linux', 'omarchy']);
 	assert.deepEqual([...writtenFor(only('mac'))], ['mac']);
 	assert.throws(() => checkKey('Mod+C', {}, writtenFor(only())), /Mod and no omarchy value/);
 });
````

````diff
diff --git i/docs/src/markdown/directives.test.mjs w/docs/src/markdown/directives.test.mjs
index c0e03ac9..3b3c4b89 100644
--- i/docs/src/markdown/directives.test.mjs
+++ w/docs/src/markdown/directives.test.mjs
@@ -28,7 +28,7 @@ test('a key reads as every look writes it, then as each look draws it', async ()
 	const page = await html('Open it with :key[Mod+Alt+C]{omarchy="`gy`"} and pick.');
 	assert.match(page, /<span class="look-key"><span data-looks="all">Cmd\/Ctrl\+Alt\+C \(<code>gy<\/code> in the Omarchy look\)<\/span>/);
 	assert.equal(variant(page, 'mac'), `<kbd class="mac">${MAC_OPTION}${MAC_COMMAND}<kbd>C</kbd></kbd>`);
-	assert.equal(variant(page, 'win'), '<kbd><kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>C</kbd></kbd>');
+	assert.equal(variant(page, 'win linux'), '<kbd><kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>C</kbd></kbd>');
 	// A vim sequence is one cap, as the Omarchy look's key tables draw it.
 	assert.equal(variant(page, 'omarchy'), '<kbd><kbd>gy</kbd></kbd>');
 });
@@ -36,7 +36,7 @@ test('a key reads as every look writes it, then as each look draws it', async ()
 test('looks that draw a key alike share one span, and the macOS look draws its own', async () => {
 	const page = await html('Press :key[Esc].');
 	assert.equal(variant(page, 'mac'), '<kbd class="mac"><kbd>Esc</kbd></kbd>');
-	assert.equal(variant(page, 'win omarchy'), '<kbd><kbd>Esc</kbd></kbd>');
+	assert.equal(variant(page, 'win linux omarchy'), '<kbd><kbd>Esc</kbd></kbd>');
 	assert.equal((page.match(/look-variant/g) ?? []).length, 2);
 });
 
@@ -105,6 +105,13 @@ test('a list item made of passages alone is shown in their looks', async () => {
 	assert.match(page, /<li>In <span class="look-text" data-looks="omarchy">Omarchy<\/span> words.<\/li>/);
 });
 
+test("Linux's classic look draws its keys as the Windows look does", async () => {
+	const page = await html(':::look{mac win linux}\n| Keys | Do |\n| --- | --- |\n| Mod+Shift+C | Copy |\n\n:::\n\n:look[Press :key[Ctrl+Cmd+1]{win="Alt+1"}.]{linux}');
+	assert.match(page, /<div class="look-text" data-looks="mac win linux">/);
+	assert.equal(variant(page, 'win linux'), '<kbd><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd></kbd>');
+	assert.match(page, /<span class="look-text" data-looks="linux">Press <span class="look-key"><span data-looks="all">Alt\+1<\/span><span class="look-variant" data-looks="linux" data-pagefind-ignore=""><kbd><kbd>Alt<\/kbd>\+<kbd>1<\/kbd><\/kbd>/);
+});
+
 test('a key cell with no keys stays as it is', async () => {
 	const page = await html('| Keys | Do |\n| --- | --- |\n| Click a row’s number | Select it |');
 	assert.match(page, /<td>Click a row’s number<\/td>/);
@@ -113,7 +120,8 @@ test('a key cell with no keys stays as it is', async () => {
 test('a Mod the Omarchy look sees, and a look not known, fail the build', async () => {
 	await assert.rejects(html('Press :key[Mod+F].'), /Mod and no omarchy value/);
 	await assert.rejects(html('| Keys | Do |\n| --- | --- |\n| Mod+F | Filter |'), /Mod and no omarchy value/);
-	await assert.rejects(html(':look[Hi]{linux}'), /names linux/);
+	await assert.rejects(html(':look[Hi]{gnome}'), /names gnome/);
+	await assert.rejects(html('Press :key[Mod+R]{omarchy="`R`" linux="Ctrl+R"}.'), /names linux/);
 	// What only the reading with every look written out shows is written for every look.
 	await assert.rejects(html(':look[Hold :key[Mod+C] to copy.]{all}'), /Mod and no omarchy value/);
 });
````

````diff
diff --git i/docs/src/markdown/written.test.mjs w/docs/src/markdown/written.test.mjs
index 5ba72894..6b9607ea 100644
--- i/docs/src/markdown/written.test.mjs
+++ w/docs/src/markdown/written.test.mjs
@@ -32,6 +32,8 @@ test('the .md copy writes every marker out', () => {
 		writtenOut('| A | B |\n| --- | --- |\n| :look[**Scale** (macOS and Windows)]{all}:look[**Scale**]{mac win} | :key[Mod+=] steps it |\n'),
 		'| A | B |\n| --- | --- |\n| **Scale** (macOS and Windows) | Cmd/Ctrl+= steps it |\n',
 	);
+	// Linux's classic look's keys read as Windows'.
+	assert.equal(writtenOut(':look[Press :key[Mod+F].]{linux all}\n'), 'Press Ctrl+F.\n');
 	// A nested item left out takes its indent: the next item keeps its level.
 	assert.equal(writtenOut('- Parent\n  - :look[Hidden]{omarchy}\n- Sibling\n'), '- Parent\n- Sibling\n');
 	// Line ends written as on Windows.
````

- [ ] **Step 2: Run them to see them fail**

Run: `node --test src/markdown/*.test.mjs`
Expected: FAIL, among others "Linux's classic look draws its keys as the Windows look does" with `:look names linux, not one of mac, win, omarchy, all`, and `keyFor('linux', 'Ctrl+Cmd+1', { win: 'Alt+1' })` giving `Ctrl+Cmd+1`.

- [ ] **Step 3: Add the look**

````diff
diff --git i/docs/src/markdown/looks.mjs w/docs/src/markdown/looks.mjs
index f6b3c26d..77318e6b 100644
--- i/docs/src/markdown/looks.mjs
+++ w/docs/src/markdown/looks.mjs
@@ -1,15 +1,20 @@
-// The three looks a page can be read in, and how a marked key reads in each.
+// The four looks a page can be read in, and how a marked key reads in each:
+// macOS, Windows, Linux's classic look (linux) and the Omarchy look.
 //
 // A page marks a key as :key[Mod+Alt+C]{omarchy="`gy`"}: the label is the
 // key in every look, Mod standing for Cmd in the macOS look and Ctrl in the
-// others, and mac, win or omarchy give a look a key of its own. A value in
-// backticks is a vim sequence or a : command. A passage is :look[...]{omarchy}
-// or a :::look{mac win} block, shown in the looks it names; it names all to
+// others, and mac, win or omarchy give a look a key of its own. Linux's
+// classic look binds the Windows look's keys (the app's Layout::Windows), so
+// it reads win's and has no value of its own. A value in backticks is a vim
+// sequence or a : command. A passage is :look[...]{omarchy} or a
+// :::look{mac win linux} block, shown in the looks it names; it names all to
 // be part of the reading with every look written out too (no JavaScript, the
 // .md copies): :look[In the Omarchy look `v` selects.]{omarchy all}.
 
-export const LOOKS = ['mac', 'win', 'omarchy'];
+export const LOOKS = ['mac', 'win', 'linux', 'omarchy'];
 const NAMES = [...LOOKS, 'all'];
+// The looks a :key can give a key of their own.
+const KEY_LOOKS = ['mac', 'win', 'omarchy'];
 
 /** The looks a passage's attributes name, or an error for a name not known. */
 export function looksOf(attributes) {
@@ -45,9 +50,9 @@ export function rowLooks(cellChildren, passageLooks) {
 // inside a word ("Modal").
 const MOD = /(?<![\p{L}\p{N}])Mod(?![\p{L}\p{N}])/gu;
 
-/** One look's key: its own value, or the label with Mod as Cmd or Ctrl. */
+/** One look's key: its own value (Windows' for Linux's classic look), or the label with Mod as Cmd or Ctrl. */
 export function keyFor(look, label, attributes = {}) {
-	const own = attributes[look];
+	const own = attributes[look === 'linux' ? 'win' : look];
 	if (own !== undefined && own !== '') return own;
 	return label.replace(MOD, look === 'mac' ? 'Cmd' : 'Ctrl');
 }
@@ -60,8 +65,8 @@ const hasMod = (label) => new RegExp(MOD.source, 'u').test(label);
  */
 export function checkKey(label, attributes, seen) {
 	if (label.trim() === '') throw new Error(':key[] has no key');
-	const unknown = Object.keys(attributes ?? {}).filter((name) => !LOOKS.includes(name));
-	if (unknown.length > 0) throw new Error(`:key[${label}] names ${unknown.join(', ')}, not one of ${LOOKS.join(', ')}`);
+	const unknown = Object.keys(attributes ?? {}).filter((name) => !KEY_LOOKS.includes(name));
+	if (unknown.length > 0) throw new Error(`:key[${label}] names ${unknown.join(', ')}, not one of ${KEY_LOOKS.join(', ')}`);
 	if (seen.has('omarchy') && hasMod(label) && !attributes?.omarchy) {
 		throw new Error(`:key[${label}] has Mod and no omarchy value, and the Omarchy look sees it`);
 	}
@@ -84,7 +89,9 @@ export function writtenKey(label, attributes = {}, seen = new Set(LOOKS)) {
 	const mac = keyFor('mac', label, attributes);
 	const win = keyFor('win', label, attributes);
 	const omarchy = keyFor('omarchy', label, attributes);
-	const both = seen.has('mac') && seen.has('win');
+	// Linux's classic look has Windows' keys, which "Ctrl" and "on Windows" already say.
+	const seesWin = seen.has('win') || seen.has('linux');
+	const both = seen.has('mac') && seesWin;
 	const asWindows = both && seen.has('omarchy') && omarchy === win;
 	let main;
 	if (both) {
@@ -92,7 +99,7 @@ export function writtenKey(label, attributes = {}, seen = new Set(LOOKS)) {
 		else if (hasMod(label) && !attributes.mac && !attributes.win) main = label.replace(MOD, 'Cmd/Ctrl');
 		else main = `${mac} on macOS, ${win} on Windows${asWindows ? ' and in the Omarchy look' : ''}`;
 	} else if (seen.has('mac')) main = mac;
-	else if (seen.has('win')) main = win;
+	else if (seesWin) main = win;
 	if (!seen.has('omarchy')) return main ?? label;
 	if (main === undefined) return omarchy;
 	return omarchy === main || asWindows ? main : `${main} (${omarchy} in the Omarchy look)`;
@@ -121,7 +128,7 @@ export function macKeys(keys) {
 	];
 }
 
-/** One combination's keys as the Windows and Omarchy looks draw them. */
+/** One combination's keys as the Windows, Linux classic and Omarchy looks draw them. */
 export function otherKeys(keys) {
 	return keys.map((key) => ({ key: key === 'Cmd/Ctrl' || key === 'Mod' ? 'Ctrl' : key }));
 }
````

````diff
diff --git i/docs/scripts/check.mjs w/docs/scripts/check.mjs
index d1a67428..63714d19 100644
--- i/docs/scripts/check.mjs
+++ w/docs/scripts/check.mjs
@@ -95,7 +95,7 @@ for (const [old, map] of Object.entries(moved)) {
 // the Markdown copies (src/markdown/written.mjs). One left as it is was not
 // read as one: a typo in its name, a table that swallowed a ::: line, or
 // a label broken over two lines, which leaves its {omarchy=...} as text.
-const MARKER = /:key\[|:look\[|:::look\b|\{(?:mac|win|omarchy|all)\b/;
+const MARKER = /:key\[|:look\[|:::look\b|\{(?:mac|win|linux|omarchy|all)\b/;
 // A ::: a table swallowed shows as a cell (or a paragraph) of colons. The
 // .md copies keep their asides' ::: lines, so only the pages are looked at.
 // A cell has attributes (src/markdown/tables.mjs gives it role="cell").
````

````diff
diff --git i/AGENTS.md w/AGENTS.md
index 36f30f91..1e6903e7 100644
--- i/AGENTS.md
+++ w/AGENTS.md
@@ -237,12 +237,16 @@ uses 24).
   its first cell (`#rows-per-page`), and a Keys or Press column has its keys
   drawn as keycaps. Write keys there as `Ctrl+Shift+C`, joined by `+`;
   `npm test` covers how a cell is split into keys and words.
-- The header's look switch (macOS, Windows, Omarchy) shows one look's keys
-  and text. A key in a sentence is ``:key[Mod+Alt+C]{omarchy="`gy`"}``: the
+- The header's look switch (macOS, Windows, Linux (Omarchy), Linux
+  (Classic)) shows one look's keys and text. A key in a sentence is ``:key[Mod+Alt+C]{omarchy="`gy`"}``: the
   label is the key in every look, with Mod as Cmd or Ctrl, and `mac`,
   `win` or `omarchy` give a look its own (in backticks, a vim sequence or
-  a `:` command). Text for some looks is `:look[...]{omarchy all}` or a
-  `:::look{mac win all}` block, shown in the looks it names; `all` keeps it
+  a `:` command). Linux's classic look, `linux`, binds Windows' keys: it
+  reads `win`'s value and takes none of its own. Text for some looks is
+  `:look[...]{omarchy all}` or a `:::look{mac win linux all}` block, shown
+  in the looks it names; name `linux` with `mac` and `win` for the classic
+  looks, but not for macOS or Windows the system (the menu bar, Finder,
+  the taskbar, `%APPDATA%`); `all` keeps it
   in the reading with every look written out, which pages show without
   JavaScript and the `.md` copies and `llms-full.txt` are built from
   (`docs/src/markdown/written.mjs`). Leave out `all` for a look's own
````

- [ ] **Step 4: Run the tests and the check**

Run: `npm run check`
Expected: PASS, `tests 29`, `fail 0`, `check: 24 pages`.

- [ ] **Step 5: Commit**

```bash
git add docs/src/markdown/looks.mjs docs/src/markdown/looks.test.mjs docs/src/markdown/directives.test.mjs docs/src/markdown/written.test.mjs docs/scripts/check.mjs AGENTS.md
git commit -m "Add Linux's classic look to the markers, with Windows' keys"
```

### Task 2: The switch as a menu of four looks

**Files:**
- Modify: `docs/src/components/LookSwitch.astro`, `docs/src/components/ThemeProvider.astro`, `docs/src/styles/tabletist.css`

- [ ] **Step 1: The menu**

````diff
diff --git i/docs/src/components/LookSwitch.astro w/docs/src/components/LookSwitch.astro
index 9298a867..e2bb34b1 100644
--- i/docs/src/components/LookSwitch.astro
+++ w/docs/src/components/LookSwitch.astro
@@ -1,39 +1,39 @@
 ---
-// The look switch: which of the three looks, macOS, Windows or Omarchy, the
-// pages show keys and text for (src/markdown/looks.mjs). ThemeSelect.astro
-// puts it in the header and in the menu's footer on a narrow screen.
-// ThemeProvider.astro sets the look before the page is drawn; a click here
-// changes it on <html data-look>, which tabletist.css reads, and keeps it
-// for every page. Without JavaScript it is hidden and the pages read with
-// every look written out.
+// The look switch: which of the four looks, macOS, Windows, Linux (Omarchy)
+// or Linux (Classic), the pages show keys and text for
+// (src/markdown/looks.mjs). A menu, drawn as Starlight's theme menu beside
+// it; ThemeSelect.astro puts it in the header and in the menu's footer on a
+// narrow screen. ThemeProvider.astro sets the look before the page is
+// drawn; a choice here changes it on <html data-look>, which tabletist.css
+// reads, and keeps it for every page. Without JavaScript it is hidden and
+// the pages read with every look written out.
 const looks = [
 	{ value: 'mac', label: 'macOS' },
 	{ value: 'win', label: 'Windows' },
-	{ value: 'omarchy', label: 'Omarchy' },
+	{ value: 'omarchy', label: 'Linux (Omarchy)' },
+	{ value: 'linux', label: 'Linux (Classic)' },
 ];
 ---
 
 <tabletist-look-switch class="look-switch" title="Show the keys and text of one look">
-	<fieldset>
-		<legend class="sr-only">Look</legend>
+	<label>
+		<span class="sr-only">Look</span>
 		<svg class="look-switch-icon" width="16" height="16" viewBox="0 0 18 18" aria-hidden="true">
 			<rect x="1.5" y="4" width="15" height="10" rx="2" fill="none" stroke="currentColor" stroke-width="1.4"></rect>
 			<path d="M4.5 7h1M8.5 7h1M12.5 7h1M5 11h8" stroke="currentColor" stroke-width="1.4"></path>
 		</svg>
-		{
-			looks.map(({ value, label }) => (
-				<label>
-					<input type="radio" value={value} autocomplete="off" />
-					<span>{label}</span>
-				</label>
-			))
-		}
-	</fieldset>
+		<select autocomplete="off">
+			{looks.map(({ value, label }) => <option value={value}>{label}</option>)}
+		</select>
+		<svg class="look-switch-caret" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
+			<path d="M4.5 6.5 8 10l3.5-3.5" fill="none" stroke="currentColor" stroke-width="1.4"></path>
+		</svg>
+	</label>
 </tabletist-look-switch>
 
 <script>
 	const KEY = 'tabletist-look';
-	const LOOKS = ['mac', 'win', 'omarchy'];
+	const LOOKS = ['mac', 'win', 'linux', 'omarchy'];
 
 	/** Hides the "On this page" entries whose heading this look does not show. */
 	function followToc() {
@@ -53,31 +53,27 @@ const looks = [
 
 	function show(look: string) {
 		document.documentElement.dataset.look = look;
-		for (const input of document.querySelectorAll<HTMLInputElement>('tabletist-look-switch input')) {
-			input.checked = input.value === look;
+		// Both copies (the header's, the menu's) name the look chosen.
+		for (const select of document.querySelectorAll<HTMLSelectElement>('tabletist-look-switch select')) {
+			select.value = look;
 		}
 		followToc();
 	}
 
-	let switches = 0;
-
 	class LookSwitch extends HTMLElement {
 		connectedCallback() {
-			// Each copy (the header's, the menu's) is a radio group of its own.
-			const name = `tabletist-look-${switches++}`;
-			for (const input of this.querySelectorAll<HTMLInputElement>('input')) {
-				input.name = name;
-				input.checked = input.value === document.documentElement.dataset.look;
-				input.addEventListener('change', () => {
-					if (!input.checked || !LOOKS.includes(input.value)) return;
-					try {
-						localStorage.setItem(KEY, input.value);
-					} catch {
-						// Without storage the choice lasts for this page.
-					}
-					show(input.value);
-				});
-			}
+			const select = this.querySelector('select');
+			if (!select) return;
+			select.value = document.documentElement.dataset.look ?? 'mac';
+			select.addEventListener('change', () => {
+				if (!LOOKS.includes(select.value)) return;
+				try {
+					localStorage.setItem(KEY, select.value);
+				} catch {
+					// Without storage the choice lasts for this page.
+				}
+				show(select.value);
+			});
 		}
 	}
 	customElements.define('tabletist-look-switch', LookSwitch);
````

````diff
diff --git i/docs/src/components/ThemeProvider.astro w/docs/src/components/ThemeProvider.astro
index bf07dc21..5702f430 100644
--- i/docs/src/components/ThemeProvider.astro
+++ w/docs/src/components/ThemeProvider.astro
@@ -2,7 +2,8 @@
 // Starlight's theme script, then the look's: before the page is drawn, the
 // look chosen on an earlier page (LookSwitch.astro), or a guess from the
 // system: a Mac, an iPhone or an iPad gets macOS, Windows gets Windows,
-// Linux gets Omarchy (Tabletist's look there), and anything else macOS.
+// Linux gets the Omarchy look (Tabletist's look there until you choose its
+// classic one), and anything else macOS.
 // Without JavaScript no look is set, and the pages read with every look
 // written out.
 import Default from '@astrojs/starlight/components/ThemeProvider.astro';
@@ -11,7 +12,7 @@ import Default from '@astrojs/starlight/components/ThemeProvider.astro';
 <Default />
 <script is:inline>
 	(() => {
-		const LOOKS = ['mac', 'win', 'omarchy'];
+		const LOOKS = ['mac', 'win', 'linux', 'omarchy'];
 		let look = null;
 		try {
 			look = localStorage.getItem('tabletist-look');
````

- [ ] **Step 2: Its style, and what the `linux` look hides**

````diff
diff --git i/docs/src/styles/tabletist.css w/docs/src/styles/tabletist.css
index 0e585143..7161d8eb 100644
--- i/docs/src/styles/tabletist.css
+++ w/docs/src/styles/tabletist.css
@@ -225,71 +225,55 @@
 	}
 }
 
-/* The look switch (src/components/LookSwitch.astro): three radio buttons
-   drawn as one pill, the chosen one filled as the sidebar marks the page
-   you are on. Without JavaScript no look is set, and it is hidden. */
+/* The look switch (src/components/LookSwitch.astro): a menu drawn as
+   Starlight's theme menu beside it, the keyboard icon before the look
+   chosen and a caret after it. Without JavaScript no look is set, and it
+   is hidden. */
 :root:not([data-look]) .look-switch {
 	display: none;
 }
-.look-switch fieldset {
-	display: inline-flex;
-	align-items: center;
-	gap: 0.375rem;
-	margin: 0;
-	padding: 0;
-	border: 0;
-	color: var(--sl-color-gray-3);
-}
 .look-switch label {
 	position: relative;
-	display: inline-flex;
-}
-.look-switch label:first-of-type {
-	margin-inline-start: 0.125rem;
-}
-.look-switch input {
-	position: absolute;
-	inset: 0;
-	opacity: 0;
-	margin: 0;
-	cursor: pointer;
-}
-.look-switch label span {
-	display: inline-flex;
+	display: flex;
 	align-items: center;
-	height: 1.625rem;
-	padding: 0 0.625rem;
-	border-radius: 999px;
-	font-size: var(--sl-text-sm);
 	color: var(--sl-color-gray-2);
 }
-.look-switch label:hover span {
+.look-switch label:hover {
 	color: var(--sl-color-white);
-	background: var(--sl-color-gray-6);
 }
-.look-switch input:checked + span {
-	/* No bolder weight: the pill keeps its width as the choice moves. */
-	color: var(--sl-color-text-accent);
-	background: var(--sl-color-accent-low);
-}
-.look-switch input:focus-visible + span {
-	outline: 2px solid var(--sl-color-accent);
-	outline-offset: 2px;
+.look-switch svg {
+	position: absolute;
+	pointer-events: none;
 }
 .look-switch .look-switch-icon {
-	flex: none;
+	inset-inline-start: 0;
 }
-/* The three as one pill: a hairline around them. */
-.look-switch fieldset {
-	position: relative;
+.look-switch .look-switch-caret {
+	inset-inline-end: 0;
 }
-.look-switch fieldset::after {
-	content: '';
-	position: absolute;
-	inset: -2px -2px -2px calc(16px + 0.375rem - 2px);
-	border: 1px solid var(--sl-color-gray-5);
-	border-radius: 999px;
-	pointer-events: none;
+.look-switch select {
+	border: 0;
+	padding-block: 0.625rem;
+	padding-inline: calc(16px + 0.375rem) calc(16px + 0.25rem);
+	background-color: transparent;
+	color: inherit;
+	font: inherit;
+	cursor: pointer;
+	appearance: none;
+}
+.look-switch select:focus-visible {
+	outline: 2px solid var(--sl-color-accent);
+	outline-offset: 2px;
+	border-radius: 0.25rem;
+}
+.look-switch option {
+	background-color: var(--sl-color-bg-nav);
+	color: var(--sl-color-gray-1);
+}
+@media (min-width: 50rem) {
+	.look-switch select {
+		font-size: var(--sl-text-sm);
+	}
 }
 /* In the menu's footer on a narrow screen, first, on a line of its own. */
 .mobile-preferences .look-switch {
@@ -304,6 +288,7 @@
 :root:not([data-look]) [data-looks]:not([data-looks~='all']),
 :root[data-look='mac'] [data-looks]:not([data-looks~='mac']),
 :root[data-look='win'] [data-looks]:not([data-looks~='win']),
+:root[data-look='linux'] [data-looks]:not([data-looks~='linux']),
 :root[data-look='omarchy'] [data-looks]:not([data-looks~='omarchy']) {
 	display: none;
 }
````

- [ ] **Step 3: Check**

Run: `npm run check`
Expected: PASS, `check: 24 pages`. Task 6 looks at the menu in a browser.

- [ ] **Step 4: Commit**

```bash
git add docs/src/components/LookSwitch.astro docs/src/components/ThemeProvider.astro docs/src/styles/tabletist.css
git commit -m "Make the look switch a menu of four looks, with Linux (Classic)"
```

### Task 3: Keyboard shortcuts and the Settings pages

**Files:**
- Modify: `docs/src/content/docs/keyboard-shortcuts.md`, `settings-window.md`, `settings-file.md`

- [ ] **Step 1: Mark the pages**

````diff
--- a/docs/src/content/docs/keyboard-shortcuts.md
+++ b/docs/src/content/docs/keyboard-shortcuts.md
@@ -3,21 +3,20 @@
 description: The keys of the macOS and Windows looks, and where the Omarchy look's keys are.
 ---
 
-::::look{mac win all}
+::::look{mac win linux all}
 Press :key[?] in the app for a shorter version of this list, with the keys of
 the look you are using. It leaves out the keys of the dialogs and of the
 lists that open in an editor, which are here. Type in its search field
 to find a command by its name, its group or its keys (`ctrl+r`, `cmd r`,
-`⌘R`), or press keys in it with :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win} held to list the commands
+`⌘R`), or press keys in it with :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win linux} held to list the commands
 they are keys of. :key[Esc] clears the search, and closes the list once it is
 clear.
 
-The menu bar:look[ on macOS and Windows]{all} shows the keys of this page, and your
-own from **Settings › Keyboard**.
+:look[The menu bar:look[ on macOS and Windows]{all} shows the keys of this page, and your own from **Settings › Keyboard**.]{mac win all}
 
 A button with a key says it in its tooltip, dimmed after its name: the
 key that does the same in the pane the button is in. The tree's reload
-button says :look[**Reload ⌘R** on macOS and **Reload Ctrl+R** on Windows]{all}:look[**Reload ⌘R**]{mac}:look[**Reload Ctrl+R**]{win}:
+button says :look[**Reload ⌘R** on macOS and **Reload Ctrl+R** on Windows]{all}:look[**Reload ⌘R**]{mac}:look[**Reload Ctrl+R**]{win linux}:
 that key reloads the tree while the tree has the keyboard, and the rows
 while a table has it. A tab's close button names :key[Mod+W] on the tab in
 front only, the one that key closes.
@@ -48,14 +47,14 @@
 [Omarchy keys](/tabletist/omarchy-keys/#settings--keyboard) lists them.
 :::
 
-::::look{mac win all}
+::::look{mac win linux all}
 Every key in this page is a default. **Settings › Keyboard** lists the
 commands with their keys and the scope each key works in: the same keys
 can do different things in different scopes (:key[Mod+N] is New connection in
 the picker and Add row on a table), and a key of the whole window counts
 in every scope. Click a shortcut and press the new keys: they are saved at
 once, and every list, hint and tooltip names them from then on. A key
-needs :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win} with it, or is a function key (:key[F1] to :key[F19]).
+needs :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win linux} with it, or is a function key (:key[F1] to :key[F19]).
 
 A key the system keeps, or one Tabletist keeps for itself (the keys that
 move, :key[Mod+1] to :key[9]), is refused, and so is one another command has in the
@@ -67,7 +66,7 @@
 command has been given since stays that command's); **Reset all…** puts
 every key back. The search field finds a command by
 its name or its group, or by its keys when you type them (`ctrl+r`) or
-press them in it with :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win} held, and **Changed** lists the keys you changed. **Export cheat sheet**
+press them in it with :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win linux} held, and **Changed** lists the keys you changed. **Export cheat sheet**
 saves the keys in force as a Markdown file.
 
 A few commands are not built yet, among them Ask AI, Explain and Commit:
@@ -80,7 +79,7 @@
 [tables of their own](/tabletist/settings-file/#the-keys).
 ::::
 
-::::look{mac win all}
+::::look{mac win linux all}
 
 ## Connections
 
@@ -210,7 +209,7 @@
 | Mod+D | [Duplicate the selected rows](/tabletist/editing-data/#duplicate-a-row), as new rows at the top of the grid |
 | Backspace, Delete | [Delete the row](/tabletist/editing-data/#delete-a-row): mark it for deletion, or restore a marked row. A new row that is not saved yet is dropped |
 | Shift+arrows | [Select cells](/tabletist/browsing-data/#selecting) from the selected one. :key[Shift] with a click, or a drag, selects through to the clicked cell. :key[Backspace] then [deletes their rows](/tabletist/editing-data/#delete-a-row) |
-| Click a row's number | Select the row. Shift-click selects through to another, :look[Mod-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win} adds or takes out one |
+| Click a row's number | Select the row. Shift-click selects through to another, :look[Mod-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win linux} adds or takes out one |
 | Shift+Space | Select the rows of the selected cells |
 | Mod+A | Select every row loaded |
 | Mod+C, Mod+Shift+C | Copy the selection as tab-separated values, or its rows whole. One cell is copied as it is |
````

````diff
--- a/docs/src/content/docs/settings-window.md
+++ b/docs/src/content/docs/settings-window.md
@@ -10,17 +10,17 @@
 
 | Option | Choices | Default |
 | --- | --- | --- |
-| **Language** | System, English, Português (Brasil) or Русский. Menus, labels and messages change at once; data, SQL, keys and `:` commands stay as they are. System follows the first language of your system (macOS's Language & Region, `$LANG` and its kin on Linux, Windows's display language), where Tabletist has a translation of it; for any other language Tabletist is in English, the menu shows English, and the line under the label says the language is not translated yet. :look[**Help translate** opens [Translating](/tabletist/translating/); on Omarchy the row's hint names the catalogs' folder, `assets/i18n`, instead.]{all}:look[**Help translate** opens [Translating](/tabletist/translating/).]{mac win}:look[The row's hint names the catalogs' folder, `assets/i18n`.]{omarchy} **Reset to defaults** leaves the language as it is | System |
+| **Language** | System, English, Português (Brasil) or Русский. Menus, labels and messages change at once; data, SQL, keys and `:` commands stay as they are. System follows the first language of your system (macOS's Language & Region, `$LANG` and its kin on Linux, Windows's display language), where Tabletist has a translation of it; for any other language Tabletist is in English, the menu shows English, and the line under the label says the language is not translated yet. :look[**Help translate** opens [Translating](/tabletist/translating/); on Omarchy the row's hint names the catalogs' folder, `assets/i18n`, instead.]{all}:look[**Help translate** opens [Translating](/tabletist/translating/).]{mac win linux}:look[The row's hint names the catalogs' folder, `assets/i18n`.]{omarchy} **Reset to defaults** leaves the language as it is | System |
 | **On launch** | Restore last session, Show Connections, or a saved connection, each listed with its server and database. Restore opens again the connection windows open when Tabletist last quit, in their order, each on the database it was on, connecting and asking for what it needs; with nothing kept, it shows Connections. If the chosen connection was deleted outside Tabletist, Tabletist shows Connections, says so once, and sets this back to Show Connections; deleting it in Tabletist sets it back at once. `--demo` starts as it always does | Restore last session |
 | **Restore tabs and filters** | On or off. On, a connection that opens, at launch or from Connections, opens again the table and view tabs its window had when it last closed on that database (or SQLite file), each with its sort and filters; at launch each window has its own back, on the database it was on, two windows of one connection too. The one in front loads, and each other when you first show it. SQL editors are not opened again. Off, a connection opens with its tables in the sidebar and no tab | On |
 | **Rows per page** | 100, 500, 1,000, 5,000 or 10,000. A table takes a new size when it next loads, not while you page through it | 1,000 |
 | **Timestamps** | To the second, or full precision | To the second |
-| :look[**Time zone for timestamptz**]{mac win all}:look[**timestamptz zone**]{omarchy} | System, UTC or any zone. A PostgreSQL `timestamptz` is shown in this zone, a copy gives the value as the server sent it, and a value you type without an offset is sent with this zone's. :look[In the Omarchy look `h`/`l` choose System, UTC or the last zone the file named; any other zone is set in the file]{omarchy all} | System |
-| **Numbers** | `1,240.50` or `1240.50`. Grouping is for display only: a copy gives the raw value | :look[`1,240.50` on macOS and Windows, `1240.50` in the Omarchy look]{all}:look[`1,240.50`]{mac win}:look[`1240.50`]{omarchy} |
+| :look[**Time zone for timestamptz**]{mac win linux all}:look[**timestamptz zone**]{omarchy} | System, UTC or any zone. A PostgreSQL `timestamptz` is shown in this zone, a copy gives the value as the server sent it, and a value you type without an offset is sent with this zone's. :look[In the Omarchy look `h`/`l` choose System, UTC or the last zone the file named; any other zone is set in the file]{omarchy all} | System |
+| **Numbers** | `1,240.50` or `1240.50`. Grouping is for display only: a copy gives the raw value | :look[`1,240.50` on macOS and Windows, `1240.50` in the Omarchy look]{all}:look[`1,240.50`]{mac win linux}:look[`1240.50`]{omarchy} |
 | **Value tags** | Colors for enum, CHECK and boolean columns | On |
-| :look[**Show a calendar when editing dates**]{mac win all}:look[**calendar for dates**]{omarchy} | On or off. On, the month and the time fields stand under the editor of a date, a time or a timestamp (a date has no time fields, a time no month), with the line that says what is stored; off, the line alone. :look[In the Omarchy look `:set calendar` and `:set nocalendar` set it too]{omarchy all} | On |
-| :look[**New production connections open read-only**]{mac win all}:look[**production opens read-only**]{omarchy} | On or off: where the **Open read-only** box of a new production connection starts. A connection you saved keeps its own box | On |
-| :look[**Ask before closing with unsaved edits**]{mac win all}:look[**confirm close with edits**]{omarchy} | On or off. Off, closing a table, its connection or the window, or loading another page of it, discards its pending changes without asking | On |
+| :look[**Show a calendar when editing dates**]{mac win linux all}:look[**calendar for dates**]{omarchy} | On or off. On, the month and the time fields stand under the editor of a date, a time or a timestamp (a date has no time fields, a time no month), with the line that says what is stored; off, the line alone. :look[In the Omarchy look `:set calendar` and `:set nocalendar` set it too]{omarchy all} | On |
+| :look[**New production connections open read-only**]{mac win linux all}:look[**production opens read-only**]{omarchy} | On or off: where the **Open read-only** box of a new production connection starts. A connection you saved keeps its own box | On |
+| :look[**Ask before closing with unsaved edits**]{mac win linux all}:look[**confirm close with edits**]{omarchy} | On or off. Off, closing a table, its connection or the window, or loading another page of it, discards its pending changes without asking | On |
 | **Disconnect when idle** | Never, or after 5, 15 or 30 minutes, 1 hour or 4 hours unused. The server session is closed; the tabs stay, and the connection connects again when something next needs it: a refresh, a page, a table opened, a run or a save | After 30 min |
 
 A second pane, **Appearance**, sets the look, the theme, the text, and how
@@ -37,18 +37,18 @@
 
 | Option | Choices | Default |
 | --- | --- | --- |
-| **Interface** | Classic or Omarchy. Classic is the system's own look: macOS's on a Mac, Windows' on Windows, and on Linux macOS's with its keys written with Ctrl. The window changes at once, and Settings stays open on Appearance. :look[In the classic look the control is beside the theme's tiles; in the Omarchy look it is the first row.]{all}:look[The control is beside the theme's tiles.]{mac win}:look[The control is the first row.]{omarchy} Reset to defaults leaves it as it is | Omarchy on Linux, Classic on macOS and Windows |
-| :look[**Theme** (macOS and Windows)]{all}:look[**Theme**]{mac win} | System, Light or Dark. System follows the system's light or dark as it changes, Auto on macOS too | System |
+| **Interface** | Classic or Omarchy. Classic is the system's own look: macOS's on a Mac, Windows' on Windows, and on Linux macOS's with its keys written with Ctrl. The window changes at once, and Settings stays open on Appearance. :look[In the classic look the control is beside the theme's tiles; in the Omarchy look it is the first row.]{all}:look[The control is beside the theme's tiles.]{mac win linux}:look[The control is the first row.]{omarchy} Reset to defaults leaves it as it is | Omarchy on Linux, Classic on macOS and Windows |
+| :look[**Theme** (macOS and Windows)]{all}:look[**Theme**]{mac win linux} | System, Light or Dark. System follows the system's light or dark as it changes, Auto on macOS too | System |
 | :look[**Theme** (Omarchy)]{all}:look[**Theme**]{omarchy} | Follow Omarchy, or pin the theme it shows now, which then stays when Omarchy switches. The row says the theme drawn, and under it the palette it gave | Follow Omarchy |
-| :look[**Interface scale** (macOS and Windows)]{all}:look[**Interface scale**]{mac win} | 90%, 100%, 110%, 125%, 150%, 175%, 200% or 250%: everything in the window, its text, controls, rows and spacing, on top of the display's own scale. The menu gives the body text each comes to, 12 to 33 px. :key[Mod+=] and :key[Mod+-] step through them anywhere in the window, and :key[Mod+0] puts back 100% | 100% |
-| :look[**Data font** (macOS and Windows)]{all}:look[**Data font**]{mac win} | The face of grid cells, the SQL editor and JSON on macOS, IBM Plex Mono or JetBrains Mono, or an installed monospace font, listed after them (Windows draws its data in Inter, and offers none), and its size, 11 to 16 points by halves. The interface scale applies on top: 12.5 points at 150% is drawn at 18.75 px | IBM Plex Mono, 12.5 pt |
+| :look[**Interface scale** (macOS and Windows)]{all}:look[**Interface scale**]{mac win linux} | 90%, 100%, 110%, 125%, 150%, 175%, 200% or 250%: everything in the window, its text, controls, rows and spacing, on top of the display's own scale. The menu gives the body text each comes to, 12 to 33 px. :key[Mod+=] and :key[Mod+-] step through them anywhere in the window, and :key[Mod+0] puts back 100% | 100% |
+| :look[**Data font** (macOS and Windows)]{all}:look[**Data font**]{mac win linux} | The face of grid cells, the SQL editor and JSON on macOS, IBM Plex Mono or JetBrains Mono, or an installed monospace font, listed after them (Windows draws its data in Inter, and offers none), and its size, 11 to 16 points by halves. The interface scale applies on top: 12.5 points at 150% is drawn at 18.75 px | IBM Plex Mono, 12.5 pt |
 | :look[**Font** (Omarchy)]{all}:look[**Font**]{omarchy} | The system's monospace, as fontconfig resolves it, or a font you name in the file by its fontconfig name. The row says the font drawn; one fontconfig does not have is drawn as the system's monospace, and the row says so | System monospace |
 | :look[**Size** (Omarchy)]{all}:look[**Size**]{omarchy} | 9 to 32 points: everything in the window, which is drawn larger or smaller as a terminal's text is. :key[Ctrl+=] and :key[Ctrl+-] step it anywhere in the window, and :key[Ctrl+0] puts back 13 | 13 |
-| :look[**Row density** (Omarchy: row height)]{all}:look[**Row density**]{mac win}:look[**row height**]{omarchy} | Compact, Regular or Roomy. :look[On macOS and Windows a step of 8 points either side of Regular, and taller where a large data size needs it; in the Omarchy look one, one and a half or two lines.]{all}:look[A step of 8 points either side of Regular, and taller where a large data size needs it.]{mac win}:look[One, one and a half or two lines.]{omarchy} The grid keeps the row at its top | Regular |
-| :look[**Alternate row shading** (Omarchy: alternate rows)]{all}:look[**Alternate row shading**]{mac win}:look[**alternate rows**]{omarchy} | On or off, in the table grid and the SQL editor's results | :look[Off on macOS and Windows, on in the Omarchy look]{all}:look[Off]{mac win}:look[On]{omarchy} |
-| :look[**Show column types** (Omarchy: column types)]{all}:look[**Show column types**]{mac win}:look[**column types**]{omarchy} | On or off: the second line of the grid's header | On |
-| **Table list** | :look[Grouped by prefix (Omarchy: tree) or Flat]{all}:look[Grouped by prefix or Flat]{mac win}:look[tree or flat]{omarchy}. The default for a connection whose list you have not switched; the sidebar's switch :look[(Omarchy: `t`)]{all}:look[(`t`)]{omarchy} sets the connection's own | :look[Grouped by prefix]{mac win all}:look[tree]{omarchy} |
-| :look[**Window header** (Omarchy: connection bar)]{all}:look[**Window header**]{mac win}:look[**connection bar**]{omarchy} | :look[Tint + stripe (Omarchy: tint + label), or Stripe only (Omarchy: label only)]{all}:look[Tint + stripe, or Stripe only]{mac win}:look[tint + label, or label only]{omarchy}. Production keeps its tint either way | :look[Tint + stripe]{mac win all}:look[tint + label]{omarchy} |
+| :look[**Row density** (Omarchy: row height)]{all}:look[**Row density**]{mac win linux}:look[**row height**]{omarchy} | Compact, Regular or Roomy. :look[On macOS and Windows a step of 8 points either side of Regular, and taller where a large data size needs it; in the Omarchy look one, one and a half or two lines.]{all}:look[A step of 8 points either side of Regular, and taller where a large data size needs it.]{mac win linux}:look[One, one and a half or two lines.]{omarchy} The grid keeps the row at its top | Regular |
+| :look[**Alternate row shading** (Omarchy: alternate rows)]{all}:look[**Alternate row shading**]{mac win linux}:look[**alternate rows**]{omarchy} | On or off, in the table grid and the SQL editor's results | :look[Off on macOS and Windows, on in the Omarchy look]{all}:look[Off]{mac win linux}:look[On]{omarchy} |
+| :look[**Show column types** (Omarchy: column types)]{all}:look[**Show column types**]{mac win linux}:look[**column types**]{omarchy} | On or off: the second line of the grid's header | On |
+| **Table list** | :look[Grouped by prefix (Omarchy: tree) or Flat]{all}:look[Grouped by prefix or Flat]{mac win linux}:look[tree or flat]{omarchy}. The default for a connection whose list you have not switched; the sidebar's switch :look[(Omarchy: `t`)]{all}:look[(`t`)]{omarchy} sets the connection's own | :look[Grouped by prefix]{mac win linux all}:look[tree]{omarchy} |
+| :look[**Window header** (Omarchy: connection bar)]{all}:look[**Window header**]{mac win linux}:look[**connection bar**]{omarchy} | :look[Tint + stripe (Omarchy: tint + label), or Stripe only (Omarchy: label only)]{all}:look[Tint + stripe, or Stripe only]{mac win linux}:look[tint + label, or label only]{omarchy}. Production keeps its tint either way | :look[Tint + stripe]{mac win linux all}:look[tint + label]{omarchy} |
 
 A third pane, **Editor**, sets how the SQL editor runs and types. Every
 open SQL editor follows each change at once, and so does the preview
@@ -66,22 +66,22 @@
 | **New tabs run in** | Read-only transaction, or Follow connection. Read-only: a new SQL editor opens in Read-only on every connection, and its switch can still set it to Read-write. Follow connection: it opens in Read-write on a writable connection that is not production, as the [SQL editor guide](/tabletist/sql-editor/#read-only-and-read-write) says. A connection that opens read-only keeps every editor read-only either way. A change is for the tabs opened after it | Read-only transaction |
 | **Row limit** | 100, 500, 1,000, 5,000 or 10,000 rows for each statement, or No limit. The rows past the limit are not fetched; nothing is added to your SQL. **Show all** under a cut result fetches the rest | 1,000 |
 | **Timeout** | 5, 15 or 30 seconds, 1 or 5 minutes, or Off. A run still going then is cancelled and rolled back; Cancel works either way. **Run without timeout** runs a stopped run again with none | 30 s |
-| :look[**⌘↩ runs** (Omarchy: ctrl+enter runs)]{all}:look[**⌘↩ runs**]{mac}:look[**Ctrl+Enter runs**]{win}:look[**ctrl+enter runs**]{omarchy} | Statement at cursor, or Whole tab: every statement in order, stopping at the first error. A selection (with vim keys, a visual selection) always runs what it selects, whichever is set | Statement at cursor |
-| :look[**Confirm UPDATE or DELETE without WHERE** (Omarchy: confirm write without where)]{all}:look[**Confirm UPDATE or DELETE without WHERE**]{mac win}:look[**confirm write without where**]{omarchy} | On or off. On, a run in Read-write asks before it sends an `UPDATE` or a `DELETE` with no `WHERE` or `LIMIT` of its own (a `WHERE` inside a subquery does not count; on MySQL, an inner join of the table with its `ON` counts as one; an `UPDATE` or a `DELETE` inside a `WITH` is asked about too): "Update every row in book_covers?", with about how many rows the table holds by the database's statistics, where the sidebar has loaded that count (SQLite keeps none). Cancel :look[(Omarchy: `n`, Enter or Esc)]{all}:look[(`n`, :key[Enter] or :key[Esc])]{omarchy} sends nothing; Run anyway :look[(Omarchy: `y`)]{all}:look[(`y`)]{omarchy} runs it. A `TRUNCATE` asks either way. A tab in Read-only never asks: its runs cannot write | On |
-| **Keybindings** | Standard or Vim. Vim gives the SQL editor vim's normal, insert and visual modes, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them, with the mode at the start of :look[the status line (macOS and Windows: of the footer)]{all}:look[the footer]{mac win}:look[the status line]{omarchy}. A change applies to the open editors at once, and one in insert mode goes to normal mode | :look[Standard on macOS and Windows, Vim in the Omarchy look]{all}:look[Standard]{mac win}:look[Vim]{omarchy} |
+| :look[**⌘↩ runs** (Omarchy: ctrl+enter runs)]{all}:look[**⌘↩ runs**]{mac}:look[**Ctrl+Enter runs**]{win linux}:look[**ctrl+enter runs**]{omarchy} | Statement at cursor, or Whole tab: every statement in order, stopping at the first error. A selection (with vim keys, a visual selection) always runs what it selects, whichever is set | Statement at cursor |
+| :look[**Confirm UPDATE or DELETE without WHERE** (Omarchy: confirm write without where)]{all}:look[**Confirm UPDATE or DELETE without WHERE**]{mac win linux}:look[**confirm write without where**]{omarchy} | On or off. On, a run in Read-write asks before it sends an `UPDATE` or a `DELETE` with no `WHERE` or `LIMIT` of its own (a `WHERE` inside a subquery does not count; on MySQL, an inner join of the table with its `ON` counts as one; an `UPDATE` or a `DELETE` inside a `WITH` is asked about too): "Update every row in book_covers?", with about how many rows the table holds by the database's statistics, where the sidebar has loaded that count (SQLite keeps none). Cancel :look[(Omarchy: `n`, Enter or Esc)]{all}:look[(`n`, :key[Enter] or :key[Esc])]{omarchy} sends nothing; Run anyway :look[(Omarchy: `y`)]{all}:look[(`y`)]{omarchy} runs it. A `TRUNCATE` asks either way. A tab in Read-only never asks: its runs cannot write | On |
+| **Keybindings** | Standard or Vim. Vim gives the SQL editor vim's normal, insert and visual modes, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them, with the mode at the start of :look[the status line (macOS and Windows: of the footer)]{all}:look[the footer]{mac win linux}:look[the status line]{omarchy}. A change applies to the open editors at once, and one in insert mode goes to normal mode | :look[Standard on macOS and Windows, Vim in the Omarchy look]{all}:look[Standard]{mac win linux}:look[Vim]{omarchy} |
 | **Indent** | 2 spaces, 4 spaces or Tab: what :key[Tab] puts in at the cursor, or at the start of every line a selection touches, and :key[Shift+Tab] takes off them (with [vim keys](/tabletist/sql-editor/#vim), `>` and `<` too); and how far Format sets a `CASE`'s `WHEN` and `ELSE` in (four for Tab: the layout is set in spaces), as the preview's `CASE` shows. :key[Enter] keeps the indentation the line has, whatever is set | 2 spaces |
 | **Autocomplete** | As you type, On Ctrl+Space (the list opens only when you ask), or Off. Keywords are offered in the case **Keywords** sets, upper case with Keep | As you type |
-| :look[**Close brackets and quotes** (Omarchy: close brackets)]{all}:look[**Close brackets and quotes**]{mac win}:look[**close brackets**]{omarchy} | On or off. On, `(`, `[`, `{` and a quote (and a backtick, which quotes names on MySQL and SQLite) get their closing one after the cursor where nothing follows that it would split off. A quote is not paired inside a word, right after the same quote, or inside a string, a quoted name or a comment. A closing one typed before its twin steps over it, and :key[Backspace] takes both out while the pair is empty. Typed over a selection, the two go round it, which stays selected and undoes in one step. A paste, an input method's text, or two characters arriving at once go in as they come | On |
-| **Line numbers** | :look[On or off on macOS and Windows; relative, absolute or off in the Omarchy look]{all}:look[On or off]{mac win}:look[Relative, absolute or off]{omarchy}. :look[On writes `absolute`; a `relative` set in the file shows as on and stays]{mac win all} | :look[On (absolute) on macOS and Windows, relative in the Omarchy look]{all}:look[On (absolute)]{mac win}:look[Relative]{omarchy} |
-| :look[**Current line highlight** (macOS and Windows)]{all}:look[**Current line highlight**]{mac win} | On or off: the line the cursor is on is filled while the editor has the keyboard (in the preview, with the keyboard or without it). Off, no line is filled, in the preview either. :look[The Omarchy look has no row: it follows the key, set in the file]{all} | On |
+| :look[**Close brackets and quotes** (Omarchy: close brackets)]{all}:look[**Close brackets and quotes**]{mac win linux}:look[**close brackets**]{omarchy} | On or off. On, `(`, `[`, `{` and a quote (and a backtick, which quotes names on MySQL and SQLite) get their closing one after the cursor where nothing follows that it would split off. A quote is not paired inside a word, right after the same quote, or inside a string, a quoted name or a comment. A closing one typed before its twin steps over it, and :key[Backspace] takes both out while the pair is empty. Typed over a selection, the two go round it, which stays selected and undoes in one step. A paste, an input method's text, or two characters arriving at once go in as they come | On |
+| **Line numbers** | :look[On or off on macOS and Windows; relative, absolute or off in the Omarchy look]{all}:look[On or off]{mac win linux}:look[Relative, absolute or off]{omarchy}. :look[On writes `absolute`; a `relative` set in the file shows as on and stays]{mac win linux all} | :look[On (absolute) on macOS and Windows, relative in the Omarchy look]{all}:look[On (absolute)]{mac win linux}:look[Relative]{omarchy} |
+| :look[**Current line highlight** (macOS and Windows)]{all}:look[**Current line highlight**]{mac win linux} | On or off: the line the cursor is on is filled while the editor has the keyboard (in the preview, with the keyboard or without it). Off, no line is filled, in the preview either. :look[The Omarchy look has no row: it follows the key, set in the file]{all} | On |
 | **Wrap** | On or off. On, a line longer than the editor wraps at its width and the editor scrolls down alone. The line keeps one number, on its first row, and a click in the gutter beside any of its rows puts the cursor at its start. Off, long lines scroll sideways | Off |
-| :look[**Keywords** (in Format · Cmd/Ctrl+Shift+F; Omarchy: format · `=` in normal mode)]{all}:look[**Keywords** (in Format · :key[Mod+Shift+F])]{mac win}:look[**Keywords** (in format · `=` in normal mode)]{omarchy} | UPPERCASE, lowercase or Keep: the case Format writes reserved words in. Keep leaves them as you typed them. Names, strings and comments never change | :look[UPPERCASE on macOS and Windows, lowercase in the Omarchy look]{all}:look[UPPERCASE]{mac win}:look[lowercase]{omarchy} |
+| :look[**Keywords** (in Format · Cmd/Ctrl+Shift+F; Omarchy: format · `=` in normal mode)]{all}:look[**Keywords** (in Format · :key[Mod+Shift+F])]{mac win linux}:look[**Keywords** (in format · `=` in normal mode)]{omarchy} | UPPERCASE, lowercase or Keep: the case Format writes reserved words in. Keep leaves them as you typed them. Names, strings and comments never change | :look[UPPERCASE on macOS and Windows, lowercase in the Omarchy look]{all}:look[UPPERCASE]{mac win linux}:look[lowercase]{omarchy} |
 | **Commas** | Trailing (at the end of an item's line) or Leading (at the start of the next item's, on the edge of the river), in the lists Format breaks: a `SELECT`'s and a `WITH`'s. A comma with a comment after it, on its line or the next, stays at the end of its line | Trailing |
-| :look[**Keep query history** (Omarchy: keep)]{all}:look[**Keep query history**]{mac win}:look[**keep**]{omarchy} | The last 100, 1,000 or 10,000 statements of each connection, on this computer, or Don't keep: every statement run from the SQL editor, a grid's save, a filter or sort you set, and agents' runs, as the [History tab](/tabletist/sql-editor/#history) shows them. Results are never kept. Don't keep records nothing more, and asks whether to delete what is kept:look[ (Omarchy: `D` deletes, `n` keeps)]{all}:look[ (`D` deletes, `n` keeps)]{omarchy}. **Show History** beside it :look[(Omarchy: Enter)]{all}:look[(:key[Enter])]{omarchy} shows the window's History tab | Last 1,000 |
+| :look[**Keep query history** (Omarchy: keep)]{all}:look[**Keep query history**]{mac win linux}:look[**keep**]{omarchy} | The last 100, 1,000 or 10,000 statements of each connection, on this computer, or Don't keep: every statement run from the SQL editor, a grid's save, a filter or sort you set, and agents' runs, as the [History tab](/tabletist/sql-editor/#history) shows them. Results are never kept. Don't keep records nothing more, and asks whether to delete what is kept:look[ (Omarchy: `D` deletes, `n` keeps)]{all}:look[ (`D` deletes, `n` keeps)]{omarchy}. **Show History** beside it :look[(Omarchy: Enter)]{all}:look[(:key[Enter])]{omarchy} shows the window's History tab | Last 1,000 |
 
-::::look{mac win all}
+::::look{mac win linux all}
 :::caution
-On macOS and Windows the Editor pane's **Clear history…** deletes the
+:look[On macOS and Windows the]{mac win all}:look[The]{linux} Editor pane's **Clear history…** deletes the
 history of every connection, once you say so; a History tab's own clears
 its connection's alone.
 :::
@@ -184,7 +184,7 @@
 
 | Option | Choices | Default |
 | --- | --- | --- |
-| **Check for updates** | Every day, Every week or Only when I ask. A check runs at launch when the last one that worked is older than that, then again at that interval while Tabletist is open, and waits for a running query to end. **Check now** under it :look[(Omarchy: `c`)]{all}:look[(`c`)]{omarchy} checks whatever it says, and so :look[do **Tabletist › Check for Updates…** on macOS, **Help › Check for Updates…** on Windows and `:update` in the Omarchy look]{all}:look[does **Tabletist › Check for Updates…**]{mac}:look[does **Help › Check for Updates…**]{win}:look[does `:update`]{omarchy} | Every day |
+| **Check for updates** | Every day, Every week or Only when I ask. A check runs at launch when the last one that worked is older than that, then again at that interval while Tabletist is open, and waits for a running query to end. **Check now** under it :look[(Omarchy: `c`)]{all}:look[(`c`)]{omarchy} checks whatever it says:look[, and so do **Tabletist › Check for Updates…** on macOS, **Help › Check for Updates…** on Windows and `:update` in the Omarchy look]{all}:look[, and so does **Tabletist › Check for Updates…**]{mac}:look[, and so does **Help › Check for Updates…**]{win}:look[, and so does `:update`]{omarchy} | Every day |
 
 The check is one request to
 `https://api.github.com/repos/igor-alexandrov/tabletist/releases/latest`,
@@ -197,7 +197,7 @@
 that version is not offered by a scheduled check, and a newer one is. A
 check you ask for offers it anyway.
 
-:look[On macOS and Windows the window shows where the settings file is, and can reveal it in your file manager, export it, or reset the options of the pane it shows (on the Editor pane, every key of the `[editor.…]` tables). On the Agents pane, a reset leaves the server's switch as it is.]{mac win all}
+:look[On macOS and Windows the window shows where the settings file is, and can reveal it in your file manager, export it, or reset the options of the pane it shows (on the Editor pane, every key of the `[editor.…]` tables). On the Agents pane, a reset leaves the server's switch as it is.]{mac win all}:look[The window shows where the settings file is, and can reveal it in your file manager, export it, or reset the options of the pane it shows (on the Editor pane, every key of the `[editor.…]` tables). On the Agents pane, a reset leaves the server's switch as it is.]{linux}
 :look[In the Omarchy look the file is shown beside the options.]{omarchy all}
 
 <a class="shot" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look, with settings.toml beside the options" width="2880" height="1800" loading="lazy"></a>
````

````diff
--- a/docs/src/content/docs/settings-file.md
+++ b/docs/src/content/docs/settings-file.md
@@ -82,7 +82,7 @@
 | `data.page_size` | 10 to 10000. A table takes a new size when it next loads (opened, refreshed, sorted, filtered or reconnected), not while you page through it | `1000` |
 | `data.timestamps` | `"second"` or `"full"` | `"second"` |
 | `data.tz` | `"system"`, `"utc"` or a zone such as `"America/New_York"`. A name the zone database does not know is a line that cannot be read. A PostgreSQL `timestamptz` value is shown and edited in this zone, a copy gives it as the server sent it, and one you type without an offset is sent with this zone's | `"system"` |
-| `data.group_digits` | `true` or `false` | :look[Not set: grouped on macOS and Windows, not in the Omarchy look]{all}:look[Not set: grouped]{mac win}:look[Not set: not grouped]{omarchy} |
+| `data.group_digits` | `true` or `false` | :look[Not set: grouped on macOS and Windows, not in the Omarchy look]{all}:look[Not set: grouped]{mac win linux}:look[Not set: not grouped]{omarchy} |
 | `data.value_tags` | `true` or `false` | `true` |
 | `data.date_picker` | `true` or `false`. The calendar (the month and the time fields) under the editor of a date, a time or a timestamp; the line that says what is stored shows either way. :look[`:set calendar` and `:set nocalendar` set it in the Omarchy look]{omarchy all} | `true` |
 | `safety.production_read_only` | `true` or `false`. Where the **Open read-only** box of a new production connection starts; the connection is saved with its box set, so a change here changes no saved connection | `true` |
@@ -94,23 +94,23 @@
 | `editor.run.timeout` | `"1s"` … `"3600s"` or `"1m"` … `"60m"`, or `"off"`. A longer one is a line that cannot be read | `"30s"` |
 | `editor.run.run` | `"statement"` or `"all"`: what :key[Mod+Enter]{omarchy="Ctrl+Enter"} runs | `"statement"` |
 | `editor.run.confirm_unsafe_writes` | `true` or `false` | `true` |
-| `editor.typing.keys` | `"standard"` or `"vim"` | :look[Not set: standard on macOS and Windows, vim in the Omarchy look]{all}:look[Not set: standard]{mac win}:look[Not set: vim]{omarchy} |
+| `editor.typing.keys` | `"standard"` or `"vim"` | :look[Not set: standard on macOS and Windows, vim in the Omarchy look]{all}:look[Not set: standard]{mac win linux}:look[Not set: vim]{omarchy} |
 | `editor.typing.indent` | `2`, `4` or `"tab"` | `2` |
 | `editor.typing.autocomplete` | `"typing"`, `"manual"` or `"off"` | `"typing"` |
 | `editor.typing.close_pairs` | `true` or `false` | `true` |
-| `editor.typing.line_numbers` | `"absolute"`, `"relative"` or `"off"` | :look[Not set: absolute on macOS and Windows, relative in the Omarchy look]{all}:look[Not set: absolute]{mac win}:look[Not set: relative]{omarchy} |
+| `editor.typing.line_numbers` | `"absolute"`, `"relative"` or `"off"` | :look[Not set: absolute on macOS and Windows, relative in the Omarchy look]{all}:look[Not set: absolute]{mac win linux}:look[Not set: relative]{omarchy} |
 | `editor.typing.highlight_line` | `true` or `false` | `true` |
 | `editor.typing.wrap` | `true` or `false` | `false` |
-| `editor.format.keywords` | `"upper"`, `"lower"` or `"keep"` | :look[Not set: upper on macOS and Windows, lower in the Omarchy look]{all}:look[Not set: upper]{mac win}:look[Not set: lower]{omarchy} |
+| `editor.format.keywords` | `"upper"`, `"lower"` or `"keep"` | :look[Not set: upper on macOS and Windows, lower in the Omarchy look]{all}:look[Not set: upper]{mac win linux}:look[Not set: lower]{omarchy} |
 | `editor.format.commas` | `"trailing"` or `"leading"` | `"trailing"` |
 | `editor.history.keep` | 0 to 100000 statements kept for each connection, from every source; `0` keeps none. A smaller number deletes the oldest past it | `1000` |
 | `appearance.look` | `"classic"` or `"omarchy"`. Written once you set it; an edit of the file switches the window at once | Not set: the system's own look, the Omarchy look on Linux |
 | `appearance.ui_scale` | `0.9`, `1.0`, `1.1`, `1.25`, `1.5`, `1.75`, `2.0` or `2.5`, where **Interface** is Classic, on every system. The `interface_size` of older versions (`"small"`, `"default"`, `"large"`) is read as `0.9`, `1.0` and `1.1`, and the first start writes it as `ui_scale` in its place; `"default"` leaves no line at all, since `1.0` is not written. Where the file has both, `ui_scale` is read and `interface_size` stays until the scale is next changed. Any other value is reported and read as if the line were not there: an `interface_size` beside it stands for it, and neither line moves until the scale is changed; with none, a start draws 100% and a live edit keeps the last good scale | `1.0` |
-| `appearance.font` | :look[On macOS the data's face, `"IBM Plex Mono"`, `"JetBrains Mono"` or the family name of an installed font (`"Menlo"`); `"monospace"` is IBM Plex Mono too, and a name no installed font has is drawn as IBM Plex Mono, which the window says. Linux's classic look offers `"IBM Plex Mono"` and `"JetBrains Mono"`, and draws another name the file gives as fontconfig finds it. Windows draws its data in Inter, whatever it says.]{mac win all} :look[In the Omarchy look a fontconfig name (`"Fira Code"`); `"monospace"` is the system's.]{omarchy all} Written once you set it | :look[Not set: IBM Plex Mono, or the system's monospace]{all}:look[Not set: IBM Plex Mono]{mac}:look[Not set: IBM Plex Mono, which Windows draws in Inter]{win}:look[Not set: the system's monospace]{omarchy} |
-| `appearance.font_size` | Points, whole or by halves (`13`, `12.5`). :look[On macOS and Windows the data's, 11 to 16; in the Omarchy look all of it, 9 to 32.]{all}:look[The data's, 11 to 16.]{mac win}:look[All of it, 9 to 32.]{omarchy} A size past a look's range is drawn at its nearest end. Written once you set it | :look[Not set: 12.5 on macOS and Windows, 13 in the Omarchy look]{all}:look[Not set: 12.5]{mac win}:look[Not set: 13]{omarchy} |
-| `appearance.theme` | :look[On macOS and Windows `"system"`, `"light"` or `"dark"`.]{mac win all} :look[In the Omarchy look `"omarchy"`, or a theme to pin: an Omarchy theme's name (`"Tokyo Night"`), a palette file in the `themes` folder (`"Nord.json"`; its name alone where no Omarchy theme has it), or a path that starts with `/` or `~/` to a palette file or an Omarchy theme's folder.]{omarchy all} A value meant for the other looks is drawn as not set and stays in the file | :look[Not set: the system's light or dark, or the Omarchy theme]{all}:look[Not set: the system's light or dark]{mac win}:look[Not set: the Omarchy theme]{omarchy} |
+| `appearance.font` | :look[On macOS the data's face, `"IBM Plex Mono"`, `"JetBrains Mono"` or the family name of an installed font (`"Menlo"`); `"monospace"` is IBM Plex Mono too, and a name no installed font has is drawn as IBM Plex Mono, which the window says. Linux's classic look offers `"IBM Plex Mono"` and `"JetBrains Mono"`, and draws another name the file gives as fontconfig finds it. Windows draws its data in Inter, whatever it says.]{mac win linux all} :look[In the Omarchy look a fontconfig name (`"Fira Code"`); `"monospace"` is the system's.]{omarchy all} Written once you set it | :look[Not set: IBM Plex Mono, or the system's monospace]{all}:look[Not set: IBM Plex Mono]{mac linux}:look[Not set: IBM Plex Mono, which Windows draws in Inter]{win}:look[Not set: the system's monospace]{omarchy} |
+| `appearance.font_size` | Points, whole or by halves (`13`, `12.5`). :look[On macOS and Windows the data's, 11 to 16; in the Omarchy look all of it, 9 to 32.]{all}:look[The data's, 11 to 16.]{mac win linux}:look[All of it, 9 to 32.]{omarchy} A size past a look's range is drawn at its nearest end. Written once you set it | :look[Not set: 12.5 on macOS and Windows, 13 in the Omarchy look]{all}:look[Not set: 12.5]{mac win linux}:look[Not set: 13]{omarchy} |
+| `appearance.theme` | :look[On macOS and Windows `"system"`, `"light"` or `"dark"`.]{mac win all}:look[`"system"`, `"light"` or `"dark"`.]{linux} :look[In the Omarchy look `"omarchy"`, or a theme to pin: an Omarchy theme's name (`"Tokyo Night"`), a palette file in the `themes` folder (`"Nord.json"`; its name alone where no Omarchy theme has it), or a path that starts with `/` or `~/` to a palette file or an Omarchy theme's folder.]{omarchy all} A value meant for the other looks is drawn as not set and stays in the file | :look[Not set: the system's light or dark, or the Omarchy theme]{all}:look[Not set: the system's light or dark]{mac win linux}:look[Not set: the Omarchy theme]{omarchy} |
 | `appearance.grid.row_height` | `"compact"`, `"regular"` or `"roomy"` | `"regular"` |
-| `appearance.grid.zebra` | `true` or `false`. Written once you set it; without it, the look's default | :look[Not set: off on macOS and Windows, on in the Omarchy look]{all}:look[Not set: off]{mac win}:look[Not set: on]{omarchy} |
+| `appearance.grid.zebra` | `true` or `false`. Written once you set it; without it, the look's default | :look[Not set: off on macOS and Windows, on in the Omarchy look]{all}:look[Not set: off]{mac win linux}:look[Not set: on]{omarchy} |
 | `appearance.grid.column_types` | `true` or `false` | `true` |
 | `appearance.grid.table_list` | `"tree"` or `"flat"`: how a connection lists its tables until you switch its own | `"tree"` |
 | `appearance.env.bar` | `"tint"` or `"label"`. Production is tinted either way | `"tint"` |
@@ -126,7 +126,7 @@
 its fontconfig name. The SQL editor's **Limit** and **Timeout** menus set
 `editor.run.limit` and `editor.run.timeout`, which every open SQL editor
 follows. The size keys, wherever the keyboard is, set
-:look[`ui_scale` on macOS (Cmd+= Cmd+- Cmd+0) and Windows (Ctrl+= Ctrl+- Ctrl+0), and `font_size` in the Omarchy look (`ctrl+=` `ctrl+-` `ctrl+0`)]{all}:look[`ui_scale` (:key[Mod+=] :key[Mod+-] :key[Mod+0])]{mac win}:look[`font_size` (:key[Ctrl+=] :key[Ctrl+-] :key[Ctrl+0])]{omarchy}.
+:look[`ui_scale` on macOS (Cmd+= Cmd+- Cmd+0) and Windows (Ctrl+= Ctrl+- Ctrl+0), and `font_size` in the Omarchy look (`ctrl+=` `ctrl+-` `ctrl+0`)]{all}:look[`ui_scale` (:key[Mod+=] :key[Mod+-] :key[Mod+0])]{mac win linux}:look[`font_size` (:key[Ctrl+=] :key[Ctrl+-] :key[Ctrl+0])]{omarchy}.
 
 A line that cannot be read is ignored and reported in the Settings window,
 and its key keeps its last good value: the one it had before the edit, or
@@ -165,7 +165,7 @@
 joined by `+`, then the key: a letter or a digit, one of `,` `.` `'` `[`
 `]` `/` `=` `-` `;` `` ` `` `\`, or one of `enter`, `esc`, `tab`, `space`,
 `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`,
-`pgup`, `pgdn` and `f1` to `f19`. :look[On Windows `cmd` is Ctrl.]{win all}
+`pgup`, `pgdn` and `f1` to `f19`. :look[On Windows `cmd` is Ctrl.]{win all}:look[`cmd` is Ctrl.]{linux}
 :look[The Omarchy look also takes typed keys (`gd`, `D`) and lines of its prompt (`:w`).]{omarchy all}
 :look[The window writes the Mac's keys as symbols (⌥⌘D); the file never does.]{mac all}
 
@@ -193,14 +193,14 @@
 with a comment that says whose keys they were.
 
 A line is ignored, the command keeps its default keys, and the line is
-reported :look[(red in the Omarchy look's file pane, by its number in the window's footer on macOS and Windows)]{all}:look[(by its number in the window's footer)]{mac win}:look[(red in the file pane)]{omarchy} when:
+reported :look[(red in the Omarchy look's file pane, by its number in the window's footer on macOS and Windows)]{all}:look[(by its number in the window's footer)]{mac win linux}:look[(red in the file pane)]{omarchy} when:
 
 - its table, its keys or its command is one Tabletist does not know;
 - the command has no keys in that scope, or its keys cannot be changed:
-  the keys that move, a range of digits :look[(Cmd+1 to 9)]{all}:look[(:key[Mod+1 to 9])]{mac win}:look[(:key[Ctrl+Shift+1 to 9])]{omarchy}, a key that works only
+  the keys that move, a range of digits :look[(Cmd+1 to 9)]{all}:look[(:key[Mod+1 to 9])]{mac win linux}:look[(:key[Ctrl+Shift+1 to 9])]{omarchy}, a key that works only
   while something shows (the completion list, the large editor);
 - the keys are of a kind the command is not read by in the look;
-- :look[the system keeps them: on macOS Cmd+Q, Cmd+W, Cmd+H, Cmd+Option+H, Cmd+M, Cmd+Tab, Cmd+Space, Ctrl+Cmd+F, Cmd+, and Cmd+C, Cmd+V, Cmd+X, Cmd+Z, Cmd+Shift+Z, Cmd+A; on Windows Alt+F4 and Ctrl+C, Ctrl+V, Ctrl+X, Ctrl+Z, Ctrl+Shift+Z, Ctrl+A. On macOS and Windows a key alone needs Cmd, Ctrl or Alt with it, or is a function key;]{all}:look[the system keeps them: :key[Cmd+Q], :key[Cmd+W], :key[Cmd+H], :key[Cmd+Option+H], :key[Cmd+M], :key[Cmd+Tab], :key[Cmd+Space], :key[Ctrl+Cmd+F], :key[Cmd+,] and :key[Cmd+C], :key[Cmd+V], :key[Cmd+X], :key[Cmd+Z], :key[Cmd+Shift+Z], :key[Cmd+A]. A key alone needs :key[Cmd], :key[Ctrl] or :key[Option] with it, or is a function key;]{mac}:look[the system keeps them: :key[Alt+F4] and :key[Ctrl+C], :key[Ctrl+V], :key[Ctrl+X], :key[Ctrl+Z], :key[Ctrl+Shift+Z], :key[Ctrl+A]. A key alone needs :key[Ctrl] or :key[Alt] with it, or is a function key;]{win}
+- :look[the system keeps them: on macOS Cmd+Q, Cmd+W, Cmd+H, Cmd+Option+H, Cmd+M, Cmd+Tab, Cmd+Space, Ctrl+Cmd+F, Cmd+, and Cmd+C, Cmd+V, Cmd+X, Cmd+Z, Cmd+Shift+Z, Cmd+A; on Windows Alt+F4 and Ctrl+C, Ctrl+V, Ctrl+X, Ctrl+Z, Ctrl+Shift+Z, Ctrl+A. On macOS and Windows a key alone needs Cmd, Ctrl or Alt with it, or is a function key;]{all}:look[the system keeps them: :key[Cmd+Q], :key[Cmd+W], :key[Cmd+H], :key[Cmd+Option+H], :key[Cmd+M], :key[Cmd+Tab], :key[Cmd+Space], :key[Ctrl+Cmd+F], :key[Cmd+,] and :key[Cmd+C], :key[Cmd+V], :key[Cmd+X], :key[Cmd+Z], :key[Cmd+Shift+Z], :key[Cmd+A]. A key alone needs :key[Cmd], :key[Ctrl] or :key[Option] with it, or is a function key;]{mac}:look[the system keeps them: :key[Alt+F4] and :key[Ctrl+C], :key[Ctrl+V], :key[Ctrl+X], :key[Ctrl+Z], :key[Ctrl+Shift+Z], :key[Ctrl+A]. A key alone needs :key[Ctrl] or :key[Alt] with it, or is a function key;]{win linux}
 - :look[in the Omarchy look they hold Super, are Esc, are one of vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`, `ctrl+r`) in an editor, or are letters that start with a digit;]{all}:look[they hold :key[Super], are :key[Esc], are one of vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`, `ctrl+r`) in an editor, or are letters that start with a digit;]{omarchy}
 - another command has them where both work: in the same scope, or in the
   whole window. Of two lines, the later gives way. Two lines that trade
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS, `check: 24 pages`. The `.md` copies of the three pages read as before this task, spaces collapsed: no passage that names `all` changed its words.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/keyboard-shortcuts.md docs/src/content/docs/settings-window.md docs/src/content/docs/settings-file.md
git commit -m "Mark Keyboard shortcuts and the Settings pages for Linux's classic look"
```

### Task 4: The Use pages

**Files:**
- Modify: `docs/src/content/docs/browsing-data.md`, `editing-data.md`, `sql-editor.md`, `agents.md`

- [ ] **Step 1: Mark the pages**

````diff
--- a/docs/src/content/docs/browsing-data.md
+++ b/docs/src/content/docs/browsing-data.md
@@ -16,11 +16,11 @@
 tables stand in from its name, and a line runs along them; the pointer
 over one shows its full name. Groups have
 one level: `book_cover_sizes` sits under `book_` as `cover_sizes`. You can
-also list them flat, with full names. :look[On macOS and Windows, the objects you opened recently are listed above them.]{all}:look[The objects you opened recently are listed above them.]{mac win}
+also list them flat, with full names. :look[On macOS and Windows, the objects you opened recently are listed above them.]{all}:look[The objects you opened recently are listed above them.]{mac win linux}
 
 Quick open (:key[Mod+P]{omarchy="Ctrl+P"}) finds any
 table or view by name without the sidebar, in this connection or in every
-open one. :look[On macOS and Windows the sidebar's "Find any object…" field opens it, and `>` typed first lists the commands instead (and, with a word after it, the settings); in the Omarchy look `/` in the sidebar filters its list.]{all}:look[The sidebar's "Find any object…" field opens it, and `>` typed first lists the commands instead (and, with a word after it, the settings).]{mac win}:look[In the sidebar, `/` filters its list.]{omarchy}
+open one. :look[On macOS and Windows the sidebar's "Find any object…" field opens it, and `>` typed first lists the commands instead (and, with a word after it, the settings); in the Omarchy look `/` in the sidebar filters its list.]{all}:look[The sidebar's "Find any object…" field opens it, and `>` typed first lists the commands instead (and, with a word after it, the settings).]{mac win linux}:look[In the sidebar, `/` filters its list.]{omarchy}
 
 System schemas such as `pg_catalog` and `information_schema` are hidden.
 [A setting](/tabletist/settings-file/)
@@ -37,7 +37,7 @@
 - **Pages.** The grid loads 1,000 rows at a time unless you change
   [Rows per page](/tabletist/settings-window/#rows-per-page)
   in Settings. :key[Mod+Alt+Left and Right]{omarchy="Ctrl+Alt+Left and Right"} move between pages.
-- **Moving.** The arrows move a cell at a time. :look[Cmd/Ctrl with an arrow goes to the first or last row, or the first or last column, in the macOS and Windows looks.]{all}:look[:key[Mod] with an arrow goes to the first or last row, or the first or last column.]{mac win}
+- **Moving.** The arrows move a cell at a time. :look[Cmd/Ctrl with an arrow goes to the first or last row, or the first or last column, in the macOS and Windows looks.]{all}:look[:key[Mod] with an arrow goes to the first or last row, or the first or last column.]{mac win linux}
 - **Sorting.** Click a column's header to sort by it: ascending, then
   descending, then not at all. The server does the sorting.
 - **Counts.** The footer shows the range you are looking at and the
@@ -101,7 +101,7 @@
 to `jsonb` first.
 The whole document's first and last lines offer only **Copy value**.
 From the keyboard, press :key[Right]{omarchy="`l`"} on a JSON field to go into its tree, move to a line, and copy its value with :key[Mod+C]{omarchy="`yy`"} or its path with :key[Cmd+Alt+C]{win="Ctrl+Shift+C" omarchy="`yp`"}.
-:look[In the macOS and Windows looks, Shift+F10 opens its menu.]{all}:look[:key[Shift+F10] opens its menu.]{mac win}
+:look[In the macOS and Windows looks, Shift+F10 opens its menu.]{all}:look[:key[Shift+F10] opens its menu.]{mac win linux}
 
 A foreign key has a link next to it that opens the row it points to.
 
@@ -126,7 +126,7 @@
 [Editing data](/tabletist/editing-data/#the-label-column) says
 what the label does.
 
-:::look{mac win all}
+:::look{mac win linux all}
 - **Change…** (:key[Mod+L]) opens the chooser of columns.
 - Click a column's line and press :key[Mod+Alt+L] to use that column, or
   right-click the line for **Use as label**. With the keyboard, :key[Tab] or :key[F6]
@@ -139,7 +139,7 @@
 
 ## DDL
 
-:look[Ctrl+Cmd+1, 2 and 3 show a table's rows, its structure and its DDL on macOS, and Alt+1, 2 and 3 on Windows.]{all}:look[:key[Ctrl+Cmd+1], :key[Ctrl+Cmd+2] and :key[Ctrl+Cmd+3] show a table's rows, its structure and its DDL.]{mac}:look[:key[Alt+1], :key[Alt+2] and :key[Alt+3] show a table's rows, its structure and its DDL.]{win}:look[`r`, `s` and `S` show a table's rows, its structure and its DDL, from any of them.]{omarchy}
+:look[Ctrl+Cmd+1, 2 and 3 show a table's rows, its structure and its DDL on macOS, and Alt+1, 2 and 3 on Windows.]{all}:look[:key[Ctrl+Cmd+1], :key[Ctrl+Cmd+2] and :key[Ctrl+Cmd+3] show a table's rows, its structure and its DDL.]{mac}:look[:key[Alt+1], :key[Alt+2] and :key[Alt+3] show a table's rows, its structure and its DDL.]{win linux}:look[`r`, `s` and `S` show a table's rows, its structure and its DDL, from any of them.]{omarchy}
 
 **DDL**, the third view of a table, a view or a materialized view, shows
 its definition as text you can select and copy but not change, in the SQL
@@ -170,7 +170,7 @@
 apart.
 
 The definition is read once, the first time the view shows, and kept with
-the tab: Reload:look[ (Cmd/Ctrl+R, or **Reload** over the text)]{all}:look[ (:key[Mod+R], or **Reload** over the text)]{mac win}:look[ (`R`)]{omarchy} reads it again,
+the tab: Reload:look[ (Cmd/Ctrl+R, or **Reload** over the text)]{all}:look[ (:key[Mod+R], or **Reload** over the text)]{mac win linux}:look[ (`R`)]{omarchy} reads it again,
 with the rows and the structure, as Reload does in the other views.
 Reading it only reads the catalog, and adds nothing to History. Where the
 connection's user may not read it, the view shows the database's error
@@ -179,8 +179,8 @@
 Over the text, **Table**, **Indexes**, **Triggers** and **Comments** go to
 that part, with how many statements each holds; a part with nothing is not
 listed, and the one at the top of the text is marked. A part near the end
-cannot come to the top: its link stays marked until you scroll. **Copy**:look[ (Cmd/Ctrl+Shift+C)]{all}:look[ (:key[Mod+Shift+C])]{mac win}:look[ (`y`)]{omarchy} copies the selected text, or all of it
-with nothing selected. **Open in SQL editor**:look[ (Alt+Enter, Option+Return on macOS)]{all}:look[ (:key[Option+Return])]{mac}:look[ (:key[Alt+Enter])]{win}:look[ (`e`)]{omarchy} puts
+cannot come to the top: its link stays marked until you scroll. **Copy**:look[ (Cmd/Ctrl+Shift+C)]{all}:look[ (:key[Mod+Shift+C])]{mac win linux}:look[ (`y`)]{omarchy} copies the selected text, or all of it
+with nothing selected. **Open in SQL editor**:look[ (Alt+Enter, Option+Return on macOS)]{all}:look[ (:key[Option+Return])]{mac}:look[ (:key[Alt+Enter])]{win linux}:look[ (`e`)]{omarchy} puts
 the text in a new SQL editor that runs nothing until you run it. It opens
 read-only or not as Settings › Editor says for a new tab, and always
 read-only on production or on a connection that cannot write. On
@@ -190,12 +190,12 @@
 
 Each row has its number at the left of the grid.:look[ On macOS and Windows:]{all}
 
-:::look{mac win all}
+:::look{mac win linux all}
 - Click a cell to select it. Drag over cells, Shift-click another cell,
   or hold :key[Shift] and press the arrows to select the cells between them.
   The footer says how many rows and columns they are.
 - Click a row's number to select the row. Shift-click another number to
-  select the rows between them, and :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win} one to add it or take
+  select the rows between them, and :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win linux} one to add it or take
   it out. :key[Shift+Space] selects the rows of the selected cells, and
   :key[Mod+A] every row loaded.
 :::
@@ -213,7 +213,7 @@
 
 ## Copying
 
-:look[On macOS and Windows, Cmd/Ctrl+C copies the selection with tabs between the values and a line for each row (the selected cell alone, without a selection), and Cmd/Ctrl+Shift+C its rows whole.]{all}:look[:key[Mod+C] copies the selection with tabs between the values and a line for each row (the selected cell alone, without a selection), and :key[Mod+Shift+C] its rows whole.]{mac win}
+:look[On macOS and Windows, Cmd/Ctrl+C copies the selection with tabs between the values and a line for each row (the selected cell alone, without a selection), and Cmd/Ctrl+Shift+C its rows whole.]{all}:look[:key[Mod+C] copies the selection with tabs between the values and a line for each row (the selected cell alone, without a selection), and :key[Mod+Shift+C] its rows whole.]{mac win linux}
 :look[In the Omarchy look `y` copies the selection, so `v` then `y` copies the cell, and `yy` copies the cursor's row.]{all}:look[`y` copies the selection, with tabs between the values and a line for each row, so `v` then `y` copies the cell, and `yy` copies the cursor's row.]{omarchy}
 One cell alone is copied as it is: its tabs and line breaks
 kept, a NULL as `NULL`, and a 16-byte value as the UUID the grid shows.
@@ -239,7 +239,7 @@
 ## Exporting
 
 **Export…** writes a table, or a SQL editor's result, to a file or to
-the clipboard: in the table's header:look[, in **File › Export…**,]{mac win all} or with :look[Cmd/Ctrl+Shift+E]{all}:look[:key[Mod+Shift+E]]{mac win}:look[`E`]{omarchy} on the table in front or the one selected in the
+the clipboard: in the table's header:look[, in **File › Export…**,]{mac win all} or with :look[Cmd/Ctrl+Shift+E]{all}:look[:key[Mod+Shift+E]]{mac win linux}:look[`E`]{omarchy} on the table in front or the one selected in the
 sidebar.:look[ In the Omarchy look press `E` on the rows or on a table in the sidebar, or type `:export`, or `:export json` to start in that format.]{all}:look[ Type `:export`, or `:export json` to start in that format.]{omarchy}
 
 There are other ways in:
@@ -247,20 +247,20 @@
 - **The sidebar:** right-click a table or view for **Open**,
   **Structure**, **DDL**, **Copy name** and **Export…**. **Import…** is
   there for later.
-- **Quick open:** :look[`> Export reviews…` exports the table in front, and `> Export a table…` lists the connection's tables and views for you to pick one, which opens with the export over it.]{mac win all}
-  :look[With]{mac win all}:look[with]{omarchy} a table or view picked in quick open, :key[Mod+Shift+E]{omarchy="Ctrl+E"}
+- **Quick open:** :look[`> Export reviews…` exports the table in front, and `> Export a table…` lists the connection's tables and views for you to pick one, which opens with the export over it.]{mac win linux all}
+  :look[With]{mac win linux all}:look[with]{omarchy} a table or view picked in quick open, :key[Mod+Shift+E]{omarchy="Ctrl+E"}
   opens it with the export over it.:look[ **File › Export a Table…** is the same as the second row. It has no key of its own: give it one in **Settings › Keyboard**.]{mac win all}
 - **The grid:** right-click a table's or a result's rows for **Export selection…**. It
   starts on the selected rows (on a single cell, its row). A block of
   cells starts on its own columns too, ticked under **Choose**, so the
   export holds just what you selected. With a range selected,
-  :look[Cmd/Ctrl+Shift+E, `E`]{all}:look[:key[Mod+Shift+E]]{mac win}:look[`E`]{omarchy} and the header's **Export…** start the same way;
+  :look[Cmd/Ctrl+Shift+E, `E`]{all}:look[:key[Mod+Shift+E]]{mac win linux}:look[`E`]{omarchy} and the header's **Export…** start the same way;
   with none they start on all the rows matching the filter.
 - **Copy as:** when a table's selection is more than the clipboard takes,
   the toast offers **Export…**, which opens the export of that selection
   in the same format, to a file (Copy rows as TSV's, with every column).
   :look[In the Omarchy look the status line says `E export`, and the selection stays for `E`.]{omarchy all} A SQL result's copy offers the same.
-- **The row panel:** **Copy row ▾** ends with **Export row…**:look[ (Cmd/Ctrl+Shift+E on the panel, `E` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+E] on the panel)]{mac win}:look[ (`E`)]{omarchy}, which exports
+- **The row panel:** **Copy row ▾** ends with **Export row…**:look[ (Cmd/Ctrl+Shift+E on the panel, `E` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+E] on the panel)]{mac win linux}:look[ (`E`)]{omarchy}, which exports
   the panel's row alone, whatever else is selected.
 
 The sheet asks for:
@@ -273,7 +273,7 @@
   others are read again from the database. **Count exactly** counts the
   rows matching a filter, which have no estimate.
 - **Columns:** all of them, or **Choose** to leave some out and reorder
-  them. :key[Space] includes or leaves out a column, :look[Alt+Up and Alt+Down move it (`K` and `J` in the Omarchy look), and in the macOS look a drag on its handle moves it too.]{all}:look[:key[Alt+Up] and :key[Alt+Down] move it, and a drag on its handle moves it too.]{mac win}:look[`K` and `J` move it.]{omarchy}
+  them. :key[Space] includes or leaves out a column, :look[Alt+Up and Alt+Down move it (`K` and `J` in the Omarchy look), and in the macOS look a drag on its handle moves it too.]{all}:look[:key[Alt+Up] and :key[Alt+Down] move it, and a drag on its handle moves it too.]{mac win linux}:look[`K` and `J` move it.]{omarchy}
 - **Destination:** a file, or the clipboard (up to 10,000 rows and 20 MB).
 
 **Review SQL** shows the `SELECT` the export will run, before anything
@@ -283,14 +283,14 @@
 exported, and the sheet says so. Values are written as the database
 holds them, and a value the grid cuts off at 256 KiB is written whole.
 
-:look[In the macOS look the system's save panel names the file (on Linux, the desktop's).]{all}:look[The system's save panel names the file (on Linux, the desktop's).]{mac win}
+:look[In the macOS look the system's save panel names the file (on Linux, the desktop's).]{all}:look[The system's save panel names the file (on Linux, the desktop's).]{mac win}:look[The desktop's save panel names the file.]{linux}
 :look[In the Omarchy look the sheet's **save to** line does: your downloads folder first, and a name you type without a folder goes there too. As you type, the line lists up to eight names of its folder that start with what you typed, folders first: :key[Ctrl+N] and :key[Ctrl+P] (or :key[Down] and :key[Up]) move in the list, :key[Enter] takes a name (a folder then lists its own), and :key[Esc] closes the list. Names starting with a dot are listed once you type the dot. :key[Ctrl+O] opens the desktop's save dialog instead; the name you choose there fills the line, and nothing is written until you press :key[Enter]. Changing the format changes the name's ending, and typing a known ending changes the format. `:w ~/Downloads/reviews.csv` writes the table straight away, in the format of its ending, with the filter and the sort, and `:w!` replaces a file of that name. `:w` alone still saves your changes to the database.]{omarchy all}
 
 The file is written to a hidden temporary file beside it, then renamed
 into place, so a cancel or a failure never leaves half a file under its
 name. It is readable by your account only. While it runs the toast shows
 how far it is (hide it with ×; the pill at the bottom right brings it
-back), with **Cancel**:look[; the Omarchy status line shows it too, and `:export cancel` stops it]{omarchy all}. When it is done the toast offers :look[**Show in Finder** (**Show in folder** on Windows and Linux, `go` in the Omarchy look)]{all}:look[**Show in Finder**]{mac}:look[**Show in folder**]{win}:look[**Show in folder** (`go`)]{omarchy}. A failure stays until you dismiss it,
+back), with **Cancel**:look[; the Omarchy status line shows it too, and `:export cancel` stops it]{omarchy all}. When it is done the toast offers :look[**Show in Finder** (**Show in folder** on Windows and Linux, `go` in the Omarchy look)]{all}:look[**Show in Finder**]{mac}:look[**Show in folder**]{win linux}:look[**Show in folder** (`go`)]{omarchy}. A failure stays until you dismiss it,
 with what to do next: **Try again**, **Choose folder…** or **Review SQL**.
 :look[In the Omarchy look `:export` does what the line offers: it tries again, shows the SQL after a timeout, or opens the float for another name, and :key[Esc] puts the line away.]{omarchy all}
 
@@ -303,13 +303,13 @@
 ask for a longer limit, or export fewer rows at a time.
 
 Several exports can run at once, each on its own connection.
-:look[In the macOS and Windows looks their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. Cmd/Ctrl+Shift+E and **File › Export…** always open the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{all}:look[Their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. :key[Mod+Shift+E] and **File › Export…** always open the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{mac win}
+:look[In the macOS and Windows looks their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. Cmd/Ctrl+Shift+E and **File › Export…** always open the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{all}:look[Their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. :key[Mod+Shift+E] and **File › Export…** always open the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{mac win}:look[Their toasts stack at the bottom, the newest last, each with its own **Cancel** and ×, and each hidden one is a pill of its own at the bottom right. :key[Mod+Shift+E] always opens the sheet for one more, and quick open finds **Cancel exporting reviews.csv** (**Cancel copying** for the clipboard) for each one running, once you type a word or `>`.]{linux}
 :look[The Omarchy status line names them all while two or more run (`2 exports · reviews.csv 58% · events.jsonl 4,000 rows · :export cancel`), and `:export cancel` then asks which: a digit, or :key[Ctrl+N] and :key[Ctrl+P] then :key[Enter], cancels the one picked, and :key[Esc] closes it. An end takes the line while it shows, the last to end first, and `go`, :key[Esc] and `:export` act on that one.]{omarchy all}
 
 An export to the clipboard that turns out larger than the clipboard
 takes offers **Export…** to a file instead:look[ (`:export` in the Omarchy look)]{all}:look[ (`:export`)]{omarchy}.
 
-:look[In the macOS and Windows looks Cmd/Ctrl+Shift+' moves the keyboard to the newest export's toast (or to Copy as's offer): Tab and Shift+Tab go round every toast's buttons, top to bottom, Return or Space presses one, and Esc gives the keyboard back to where it was.]{all}:look[:key[Mod+Shift+'] moves the keyboard to the newest export's toast (or to Copy as's offer): :key[Tab] and :key[Shift+Tab] go round every toast's buttons, top to bottom, :key[Enter] or :key[Space] presses one, and :key[Esc] gives the keyboard back to where it was.]{mac win}
+:look[In the macOS and Windows looks Cmd/Ctrl+Shift+' moves the keyboard to the newest export's toast (or to Copy as's offer): Tab and Shift+Tab go round every toast's buttons, top to bottom, Return or Space presses one, and Esc gives the keyboard back to where it was.]{all}:look[:key[Mod+Shift+'] moves the keyboard to the newest export's toast (or to Copy as's offer): :key[Tab] and :key[Shift+Tab] go round every toast's buttons, top to bottom, :key[Enter] or :key[Space] presses one, and :key[Esc] gives the keyboard back to where it was.]{mac win linux}
 
 When an export to a file finishes while Tabletist is not the window in
 front, it tells you: a desktop notification on Linux ("Exported 31,400
@@ -318,13 +318,13 @@
 
 The history keeps the statement an export ran, as an **Export** entry,
 never its rows. Exporting the loaded rows runs nothing, and records
-nothing. **File › Import…** is there for later and does nothing yet.
+nothing. :look[**File › Import…** is there for later and does nothing yet.]{mac win all}
 
 ### Exporting a SQL result
 
 A [SQL editor's](/tabletist/sql-editor/) result exports as a table
 does: **Export…** at the right of the results bar (on Results and on
-Messages), :look[Cmd/Ctrl+Shift+E, `E` on the result's rows or `:export` in the Omarchy look]{all}:look[:key[Mod+Shift+E]]{mac win}:look[`E` on the result's rows or `:export`]{omarchy}, **Export selection…** on the rows' right-click menu:look[, and `> Export result of Query 1…` in quick open, and **File › Export…** with the editor in front]{mac win all}. **Copy as** beside it opens
+Messages), :look[Cmd/Ctrl+Shift+E, `E` on the result's rows or `:export` in the Omarchy look]{all}:look[:key[Mod+Shift+E]]{mac win linux}:look[`E` on the result's rows or `:export`]{omarchy}, **Export selection…** on the rows' right-click menu:look[, and `> Export result of Query 1…` in quick open, and **File › Export…** with the editor in front]{mac win all}:look[, and `> Export result of Query 1…` in quick open]{linux}. **Copy as** beside it opens
 the [Copy as](#copying) menu on the cells you picked. The sheet is
 **Export result**, and its file is named `query-1.csv` (for Query 1).
 
````

````diff
--- a/docs/src/content/docs/editing-data.md
+++ b/docs/src/content/docs/editing-data.md
@@ -16,7 +16,7 @@
 
 ## Change a value
 
-:look[Select a cell and press Enter or F2, double-click it, or simply start typing. Tab moves to the next cell and keeps your change. In the Omarchy look `i` edits the cell, and its other keys are [its own](/tabletist/omarchy-keys/#editing).]{all}:look[Select a cell and press :key[Enter] or :key[F2], double-click it, or simply start typing. :key[Tab] moves to the next cell and keeps your change.]{mac win}:look[`i` edits the cell, and :key[Tab] moves to the next cell and keeps your change. The other keys are [the Omarchy look's own](/tabletist/omarchy-keys/#editing).]{omarchy}
+:look[Select a cell and press Enter or F2, double-click it, or simply start typing. Tab moves to the next cell and keeps your change. In the Omarchy look `i` edits the cell, and its other keys are [its own](/tabletist/omarchy-keys/#editing).]{all}:look[Select a cell and press :key[Enter] or :key[F2], double-click it, or simply start typing. :key[Tab] moves to the next cell and keeps your change.]{mac win linux}:look[`i` edits the cell, and :key[Tab] moves to the next cell and keeps your change. The other keys are [the Omarchy look's own](/tabletist/omarchy-keys/#editing).]{omarchy}
 
 Switching to another app leaves the editor open with what you typed, and
 you go on typing when you are back.
@@ -35,7 +35,7 @@
 
 :::
 
-:::look{mac win}
+:::look{mac win linux}
 | To | Press |
 | --- | --- |
 | Set the value to NULL | Mod+Backspace |
@@ -123,7 +123,7 @@
 would: what the line says is still what is stored.
 
 :look[The Omarchy look draws the month, and a timestamp's time, under its line, which says the day before the edit too (`was 15 jan`); they take no click, and their keys come later.]{omarchy all}
-:look[Turn the calendar off with **Show a calendar when editing dates** in Settings › General, or `:set nocalendar` in the Omarchy look: the line stays.]{all}:look[Turn the calendar off with **Show a calendar when editing dates** in Settings › General: the line stays.]{mac win}:look[Turn the calendar off with **calendar for dates** in Settings › General, or `:set nocalendar`: the line stays.]{omarchy}
+:look[Turn the calendar off with **Show a calendar when editing dates** in Settings › General, or `:set nocalendar` in the Omarchy look: the line stays.]{all}:look[Turn the calendar off with **Show a calendar when editing dates** in Settings › General: the line stays.]{mac win linux}:look[Turn the calendar off with **calendar for dates** in Settings › General, or `:set nocalendar`: the line stays.]{omarchy}
 
 #### Zones
 
@@ -228,7 +228,7 @@
 | Move in the list | Up, Down, Page Up, Page Down |
 | Set the cell to the highlighted row | Enter, or Tab to move on |
 | Take a row with the pointer | Click it |
-| Choose the column that labels the list | :look[Cmd/Ctrl+L, or click the label at the list's foot]{all}:look[:key[Mod+L], or click the label at the list's foot]{mac win}:look[:key[Ctrl+L]]{omarchy} |
+| Choose the column that labels the list | :look[Cmd/Ctrl+L, or click the label at the list's foot]{all}:look[:key[Mod+L], or click the label at the list's foot]{mac win linux}:look[:key[Ctrl+L]]{omarchy} |
 | Leave the cell as it was | Esc |
 
 The list is searched by the table's [label column](#the-label-column) and
@@ -252,16 +252,16 @@
 
 The label column is what a row of the other table is read by: each line of
 the list shows it beside the row's id, and it is what your text is searched
-in. :look[The foot of the list names it, **Label name · Automatic**. The Omarchy look names it in the status line.]{all}:look[The foot of the list names it, **Label name · Automatic**.]{mac win}:look[The status line names it.]{omarchy}
+in. :look[The foot of the list names it, **Label name · Automatic**. The Omarchy look names it in the status line.]{all}:look[The foot of the list names it, **Label name · Automatic**.]{mac win linux}:look[The status line names it.]{omarchy}
 
 Automatic is the table's first text column that is not a key. To pick
-another, press :look[Cmd/Ctrl+L or click the label at the foot]{all}:look[:key[Mod+L] or click the label at the foot]{mac win}:look[:key[Ctrl+L]]{omarchy}. A chooser opens
+another, press :look[Cmd/Ctrl+L or click the label at the foot]{all}:look[:key[Mod+L] or click the label at the foot]{mac win linux}:look[:key[Ctrl+L]]{omarchy}. A chooser opens
 beside the list. The cell stays in edit, with your text as you left it.
 
 | To | Press |
 | --- | --- |
 | Move in the chooser | Up, Down:look[ (`j` and `k` too in the Omarchy look)]{all}:look[ (`j` and `k` too)]{omarchy} |
-| :look[Jump to a column]{mac win all} | Type the letter its name begins with:look[ (not in the Omarchy look, where letters are keys)]{all} |
+| :look[Jump to a column]{mac win linux all} | Type the letter its name begins with:look[ (not in the Omarchy look, where letters are keys)]{all} |
 | Choose the highlighted line | Enter, or click it |
 | Close the chooser and keep the label | Esc |
 
@@ -283,7 +283,7 @@
 read-only connection, where no cell opens, that is where it is made.
 
 When a column you chose is renamed or dropped, the label goes back to
-Automatic and :look[the list says so once (the status line does, in the Omarchy look)]{all}:look[the list says so once]{mac win}:look[the status line says so once]{omarchy}. A table that has only its key column has nothing to choose, and
+Automatic and :look[the list says so once (the status line does, in the Omarchy look)]{all}:look[the list says so once]{mac win linux}:look[the status line says so once]{omarchy}. A table that has only its key column has nothing to choose, and
 says so.
 
 An id you type yourself is looked up when you leave the cell. If no row
@@ -304,8 +304,8 @@
 - **Save** (:key[Mod+S]{omarchy="Ctrl+S"}) writes all of them in one transaction. Either
   every change is written or none is.
 - **Discard all** drops them, and shows its key:look[ (`:e!` in the Omarchy look)]{all}:look[ (`:e!`)]{omarchy}.
-  :look[In the macOS and Windows looks, Esc on the grid with no cell being edited asks before it drops them.]{all}:look[:key[Esc] on the grid with no cell being edited asks before it drops them.]{mac win}
-- **Review SQL**:look[ (Cmd/Ctrl+Shift+D; `:diff` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+D])]{mac win}:look[ (`:diff`)]{omarchy} shows the
+  :look[In the macOS and Windows looks, Esc on the grid with no cell being edited asks before it drops them.]{all}:look[:key[Esc] on the grid with no cell being edited asks before it drops them.]{mac win linux}
+- **Review SQL**:look[ (Cmd/Ctrl+Shift+D; `:diff` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+D])]{mac win linux}:look[ (`:diff`)]{omarchy} shows the
   statements a save will run.
   **Copy SQL** in that panel copies them.
 
@@ -336,7 +336,7 @@
 
 ## Add a row
 
-Press **Add row** in the table's header:look[, or Cmd/Ctrl+N while the rows are in front]{all}:look[, or :key[Mod+N] while the rows are in front]{mac win}. The new row appears at the top of the grid, with the cursor in
+Press **Add row** in the table's header:look[, or Cmd/Ctrl+N while the rows are in front]{all}:look[, or :key[Mod+N] while the rows are in front]{mac win linux}. The new row appears at the top of the grid, with the cursor in
 its first value that has to be given. :look[In the Omarchy look, `o` opens the row below the cursor's row and `O` above it.]{omarchy all}
 
 A new row is green until it is saved, and each of its cells says what the
@@ -363,7 +363,7 @@
 the `INSERT`. After the save the row shows what the database stored: its
 id, its defaults. It stays where it was until the next reload or sort.
 
-- :look[Backspace or Delete drops a new row that is not saved yet (`dd` in the Omarchy look).]{all}:look[:key[Backspace] or :key[Delete] drops a new row that is not saved yet.]{mac win}:look[`dd` drops a new row that is not saved yet.]{omarchy}
+- :look[Backspace or Delete drops a new row that is not saved yet (`dd` in the Omarchy look).]{all}:look[:key[Backspace] or :key[Delete] drops a new row that is not saved yet.]{mac win linux}:look[`dd` drops a new row that is not saved yet.]{omarchy}
   **Discard all** drops every new row with the other changes.
 - If the database refuses the row, nothing is written. The row stays, in
   red, with the database's words on it.
@@ -392,7 +392,7 @@
 
 ## Duplicate a row
 
-:::look{mac win all}
+:::look{mac win linux all}
 Select a row and press :key[Mod+D], or **Duplicate** in the row panel's
 footer, under the row's fields. A copy of the row appears at the top of
 the grid as a new row, to be changed and saved like any other.
@@ -413,7 +413,7 @@
 the row on the clipboard, unless it is a new row that is not saved yet.
 :::
 
-:::look{mac win all}
+:::look{mac win linux all}
 With several rows selected, :key[Mod+D] copies each of them: the copies
 stand at the top in the grid's order, and the first is the one to edit.
 :::
@@ -449,22 +449,22 @@
 
 ## Delete a row
 
-:look[Select a row and press Backspace (Delete works too), or press **Delete** in the row panel. In the Omarchy look the key is `dd`.]{all}:look[Select a row and press :key[Backspace] (:key[Delete] works too), or press **Delete** in the row panel.]{mac win}:look[Select a row and press `dd`, or press **Delete** in the row panel.]{omarchy}
+:look[Select a row and press Backspace (Delete works too), or press **Delete** in the row panel. In the Omarchy look the key is `dd`.]{all}:look[Select a row and press :key[Backspace] (:key[Delete] works too), or press **Delete** in the row panel.]{mac win linux}:look[Select a row and press `dd`, or press **Delete** in the row panel.]{omarchy}
 The row is marked:
 it stays where it is, struck through on a red tint, until you save.
 Nothing has reached the database yet.
 
 Press the key again on a marked row to restore it, or press **Restore**
-in the row panel, or undo:look[ (Cmd/Ctrl+Z, `u` in the Omarchy look)]{all}:look[ (:key[Mod+Z])]{mac win}:look[ (`u`)]{omarchy}. Edits you had made to the row are
+in the row panel, or undo:look[ (Cmd/Ctrl+Z, `u` in the Omarchy look)]{all}:look[ (:key[Mod+Z])]{mac win linux}:look[ (`u`)]{omarchy}. Edits you had made to the row are
 kept while it is marked and come back with it. They are not saved while
 it is.
 
 A new row that is not saved yet is dropped by the same key, and leaves
 nothing to save.
 
-:::look{mac win all}
+:::look{mac win linux all}
 To delete several rows at once, select them first: click a row's number
-and Shift-click or :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win} others, or select cells across the rows
+and Shift-click or :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win linux} others, or select cells across the rows
 (hold :key[Shift] and press the :key[Up] or :key[Down] arrow). The footer says how many are
 selected. :key[Backspace] then marks every row the selection covers. Pressed again
 it restores them all, and where only some of them were marked it marks the
````

````diff
--- a/docs/src/content/docs/sql-editor.md
+++ b/docs/src/content/docs/sql-editor.md
@@ -30,7 +30,7 @@
 
 ## Read-only and read-write
 
-The toolbar's switch:look[ (Cmd/Ctrl+Shift+M; `:ro` and `:rw` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+M])]{mac win}:look[ (`:ro` and `:rw`)]{omarchy} sets what a run may do.
+The toolbar's switch:look[ (Cmd/Ctrl+Shift+M; `:ro` and `:rw` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+M])]{mac win linux}:look[ (`:ro` and `:rw`)]{omarchy} sets what a run may do.
 
 - **Read-only.** The run happens in a read-only transaction that is
   rolled back. Nothing is changed.
@@ -51,7 +51,7 @@
 table with its `ON` counts as one), and a `TRUNCATE`. The
 question names the table and, where the sidebar has the database's count
 of its rows, about how many it holds: "Update every row in
-book_covers?". :look[**Cancel** sends nothing; **Run anyway** runs it. In the Omarchy look the question takes the status line's place: `y` runs, `n`, Enter or Esc does not.]{all}:look[**Cancel** sends nothing; **Run anyway** runs it.]{mac win}:look[The question takes the status line's place: `y` runs, `n`, :key[Enter] or :key[Esc] does not.]{omarchy}
+book_covers?". :look[**Cancel** sends nothing; **Run anyway** runs it. In the Omarchy look the question takes the status line's place: `y` runs, `n`, Enter or Esc does not.]{all}:look[**Cancel** sends nothing; **Run anyway** runs it.]{mac win linux}:look[The question takes the status line's place: `y` runs, `n`, :key[Enter] or :key[Esc] does not.]{omarchy}
 **Settings › Editor** can stop the question for
 `UPDATE` and `DELETE`; a `TRUNCATE` always asks.
 
@@ -103,9 +103,9 @@
 
 ## Format
 
-**Format**:look[ (Cmd/Ctrl+Shift+F; in the Omarchy look `=` with the keyboard out of the text, and with [vim keys](#vim) `==` and `gg=G`)]{all}:look[ (:key[Mod+Shift+F])]{mac win}:look[ (`=` with the keyboard out of the text, and with [vim keys](#vim) `==` and `gg=G`)]{omarchy} lays
+**Format**:look[ (Cmd/Ctrl+Shift+F; in the Omarchy look `=` with the keyboard out of the text, and with [vim keys](#vim) `==` and `gg=G`)]{all}:look[ (:key[Mod+Shift+F])]{mac win linux}:look[ (`=` with the keyboard out of the text, and with [vim keys](#vim) `==` and `gg=G`)]{omarchy} lays
 queries out in river style, with reserved words in the case
-**Settings › Editor** sets:look[ (upper case on macOS and Windows and lower case in the Omarchy look until you choose, or as you typed them)]{all}:look[ (upper case until you choose, or as you typed them)]{mac win}:look[ (lower case until you choose, or as you typed them)]{omarchy}, the
+**Settings › Editor** sets:look[ (upper case on macOS and Windows and lower case in the Omarchy look until you choose, or as you typed them)]{all}:look[ (upper case until you choose, or as you typed them)]{mac win linux}:look[ (lower case until you choose, or as you typed them)]{omarchy}, the
 commas of a `SELECT`'s or a `WITH`'s list trailing or leading, and a
 `CASE`'s parts in by the indent set. It formats the statements in the selection, or the whole
 script when nothing is selected. Only whitespace and the case of
@@ -127,7 +127,7 @@
 
 With **Settings › Editor › Keybindings** set to Vim (the Omarchy look's
 own), the editor has vim's modes. A new tab is in insert mode, where you
-type as in any editor and the :look[status line (on macOS and Windows, the footer)]{all}:look[footer]{mac win}:look[status line]{omarchy} says `-- INSERT --`. :key[Esc] (or :key[Ctrl+\[]) goes to normal mode, where
+type as in any editor and the :look[status line (on macOS and Windows, the footer)]{all}:look[footer]{mac win linux}:look[status line]{omarchy} says `-- INSERT --`. :key[Esc] (or :key[Ctrl+\[]) goes to normal mode, where
 the cursor is a block and keys are commands; :key[Esc] there gives the keyboard
 up, to the results and the sidebar, where the keys of the results and of
 the error marks (`]e`, `[e`) work. Coming back, the editor is in the mode
@@ -166,7 +166,7 @@
 
 Keywords, schemas, tables, views and the columns of the tables in your
 statement are offered while you type. :key[Ctrl+Space] asks for the list
-anywhere:look[, and so does Cmd/Ctrl+I on macOS and Windows]{all}:look[, and so does :key[Mod+I]]{mac win}. **Settings ›
+anywhere:look[, and so does Cmd/Ctrl+I on macOS and Windows]{all}:look[, and so does :key[Mod+I]]{mac win linux}. **Settings ›
 Editor** can have the list open only when you ask, or never, and sets
 the case keywords are offered in.
 
@@ -180,7 +180,7 @@
 ## History
 
 Each connection window has a **History** tab: every statement run on the
-connection, the newest first and grouped by day. :look[Show it with Cmd/Ctrl+Y, **View › History** on macOS, the clock at the right of the sidebar's SQL Editor button, `> History` in quick open, or `:history` in the Omarchy look.]{all}:look[Show it with :key[Mod+Y], **View › History**, the clock at the right of the sidebar's SQL Editor button, or `> History` in quick open.]{mac}:look[Show it with :key[Mod+Y], the clock at the right of the sidebar's SQL Editor button, or `> History` in quick open.]{win}:look[Show it with `:history`.]{omarchy}
+connection, the newest first and grouped by day. :look[Show it with Cmd/Ctrl+Y, **View › History** on macOS, the clock at the right of the sidebar's SQL Editor button, `> History` in quick open, or `:history` in the Omarchy look.]{all}:look[Show it with :key[Mod+Y], **View › History**, the clock at the right of the sidebar's SQL Editor button, or `> History` in quick open.]{mac}:look[Show it with :key[Mod+Y], the clock at the right of the sidebar's SQL Editor button, or `> History` in quick open.]{win linux}:look[Show it with `:history`.]{omarchy}
 It never opens by itself, and closes like any tab.
 
 It keeps every source, each marked as such:
````

````diff
--- a/docs/src/content/docs/agents.md
+++ b/docs/src/content/docs/agents.md
@@ -123,7 +123,7 @@
 and theirs. **Read** lets agents read a connection. Set
 it in any of these places:
 
-- In Connections: :look[a row's "…" menu, or `a` on a row in the Omarchy look.]{all}:look[a row's "…" menu.]{mac win}:look[a row's "…" menu, or `a` on a row.]{omarchy}
+- In Connections: :look[a row's "…" menu, or `a` on a row in the Omarchy look.]{all}:look[a row's "…" menu.]{mac win linux}:look[a row's "…" menu, or `a` on a row.]{omarchy}
 - In the connection's form: its **Agents** section, which also has the
   rows per answer and the statement timeout.
 - In the connection's Agents tab, while it says agents can't use it:
@@ -229,7 +229,7 @@
 ## See what agents do
 
 Each connection window has an Agents tab for its connection. It opens
-from the **Agents** entry at the bottom of the sidebar, from :look[Cmd+Option+A on macOS, Ctrl+Alt+A on Windows, or `ga` and `:agents` in the Omarchy look, from quick open on macOS and Windows]{all}:look[:key[Mod+Alt+A], from quick open]{mac win}:look[`ga` and `:agents`]{omarchy}, from Connections, and from
+from the **Agents** entry at the bottom of the sidebar, from :look[Cmd+Option+A on macOS, Ctrl+Alt+A on Windows, or `ga` and `:agents` in the Omarchy look, from quick open on macOS and Windows]{all}:look[:key[Mod+Alt+A], from quick open]{mac win linux}:look[`ga` and `:agents`]{omarchy}, from Connections, and from
 **Show Agents tab** in **Settings › Agents**. Nothing an agent does opens
 it for you.
 
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS. The four `.md` copies read as before this task, spaces collapsed.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/browsing-data.md docs/src/content/docs/editing-data.md docs/src/content/docs/sql-editor.md docs/src/content/docs/agents.md
git commit -m "Mark the Use pages for Linux's classic look"
```

### Task 5: Enter in Keyboard shortcuts' tables

Five rows write Return, which the Windows and Linux classic looks then draw as Return. Enter is what every other page writes, and the macOS look draws it as Return.

**Files:**
- Modify: `docs/src/content/docs/keyboard-shortcuts.md`

- [ ] **Step 1: Write Enter**

````diff
--- a/docs/src/content/docs/keyboard-shortcuts.md
+++ b/docs/src/content/docs/keyboard-shortcuts.md
@@ -141,8 +141,8 @@
 | Keys | Do |
 | --- | --- |
 | Up, Down | Move among the matches |
-| Return | Open the one picked |
-| Alt+Return | Open it in a new SQL editor |
+| Enter | Open the one picked |
+| Alt+Enter | Open it in a new SQL editor |
 | Esc | Clear the search |
 
 ## Tables
@@ -234,8 +234,8 @@
 | Keys | Do |
 | --- | --- |
 | Mod+T | New SQL editor |
-| Mod+Return | Run the statement at the cursor, the whole script or the selection, as Settings › Editor says |
-| Mod+Shift+Return | Run all |
+| Mod+Enter | Run the statement at the cursor, the whole script or the selection, as Settings › Editor says |
+| Mod+Shift+Enter | Run all |
 | Mod+. | Cancel the run |
 | Mod+Shift+F | Format |
 | Tab, Shift+Tab | Indent, outdent: at the cursor, or every line of the selection |
@@ -256,7 +256,7 @@
 | Keys | Do |
 | --- | --- |
 | Up, Down | Move among the statements |
-| Mod+Return | Run the selected read again, in a new SQL editor |
+| Mod+Enter | Run the selected read again, in a new SQL editor |
 | Mod+C | Copy the selected statement |
 | Mod+F | Search the statements |
 | Mod+Alt+A | On an agent's statement: show its call in the Agents Log |
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS. `dist/keyboard-shortcuts.md` says Enter in those five rows, and nothing else changed.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/keyboard-shortcuts.md
git commit -m "Write Enter in Keyboard shortcuts' tables, so each look draws its own"
```

### Task 6: Check by eye, then the pull request

Not a test: in headless Chromium (`playwright-core`, `executablePath: '/usr/bin/chromium'`, outside the repository), with `npx astro preview --port 4329`, and `localStorage['tabletist-look']` set before each page:

1. The `linux` look on the seven pages: no **File**, **View**, **Help** or **Tabletist** menu, no Finder, no ⌘, Cmd, Option or Return; the words left about macOS or Windows say what every look reads (notifications, the Interface option, paths).
2. The menu: four options, the stored look chosen in both copies (the header's, the phone menu's); a choice changes `data-look` and `tabletist-look`; a 390 wide window shows it in the menu's footer; no console error.
3. The other three looks read as in run 3a; no space before a full stop or a comma where a passage is hidden.

Stop the preview after. Screenshots stay out of the repository. Commit this plan, push the branch `claude/docs-look-switch-linux`, and open the pull request against `main`, saying it holds runs 2's and 3a's commits until #426 and #427 merge.
