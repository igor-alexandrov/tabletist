# Website pictures per look Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every picture on the website shows the look chosen in the header's look switch (macOS, Windows, Linux (Classic), Omarchy), from pictures a committed generator renders.

**Architecture:** An ignored test in the screenshot module (`src/shots/mock/website.rs`) renders each website scene in each look; `docs/scripts/pictures.sh` runs it and writes lossless WebP to `assets/screenshots/`. The site's Markdown transform `docs/src/markdown/shots.mjs` turns a page's link to `macos-<scene>.webp` into one link per look that has `<look>-<scene>.webp`, marked with `data-looks`, which the look switch's CSS already shows or hides. The home page's hero, written by hand, gets the same copies.

**Tech Stack:** Rust (egui harness, wgpu, `--features shots`), ImageMagick, Astro 7 + Starlight with Sätteri hast plugins, `node --test`.

**Spec:** `docs/superpowers/specs/2026-12-03-website-pictures-per-look-design.md`

---

## Ground rules

- Work in this worktree, on branch `claude/docs-pictures-per-look`.
- Cargo is `~/.cargo/bin/cargo` (the mise shim fails here), with `CARGO_TARGET_DIR=$PWD/target` at the repository root. Never build in `/tmp`.
- Run `git` and `cargo` from the repository root, `npm` and `node` from `docs/`.
- No em dashes in repo text. YAML descriptions never contain ": ".
- The pictures show the Bookshop demo data only. Commit them locally, but nothing is pushed until Igor has looked at them (Task 6).
- Commit signing needs 1Password. If a commit fails with "agent refused operation", stage, say so, and wait.
- Nothing compares pixels in a test: the pictures are checked by eye.

## Files

- Create `src/shots/mock/website.rs`: the generator, a child module of `mock` in `src/shots.rs` (so it reaches the mockups' `workspace`, `pickers`, `Screen`, `NOW`, `tokyo_night`).
- Modify `src/shots.rs`: declare `mod website;` at the end of `mod mock`.
- Create `docs/scripts/pictures.sh`: runs the generator and converts the PNGs.
- Modify `assets/screenshots/`: 11 pictures rendered again, 59 new.
- Modify `docs/src/markdown/shots.mjs`: the look copies beside the dark copies.
- Create `docs/src/markdown/shots.test.mjs`: its tests.
- Modify `docs/src/content/docs/index.mdx`, `your-look.md`, `settings-window.md`: the hero, the wide Omarchy shot's new name, and the second Settings picture.
- Modify `AGENTS.md` and the spec: how the pictures are made.

### Task 1: The generator

**Files:**
- Create: `src/shots/mock/website.rs`
- Modify: `src/shots.rs` (the end of `pub(crate) mod mock`)

- [ ] **Step 1: Write the generator**

Write `src/shots/mock/website.rs`:

````rust
//! The website's pictures (`assets/screenshots/`): every scene in every
//! look, as `target/shots/website/<look>-<scene>[-dark].png`.
//! `docs/scripts/pictures.sh` runs this and converts the PNGs to WebP. It
//! asserts nothing: what a picture shows is checked by eye, never by a test.

use super::*;
use crate::keymap::Layout;

type Scene = fn(&mut Harness);

/// The grid scenes, at 1280x800 in every look.
const GRID: [(&str, Scene); 11] = [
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
    // The filter bar's own action, which each look's key runs.
    ("filter", |h| {
        let tab = workspace(h);
        h.app.apply(Action::ToggleFilterBar(tab));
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
];

/// The looks, as the website names them.
const LOOKS: [(&str, Look); 4] = [
    ("macos", Look::macos()),
    ("windows", Look::standard()),
    ("linux", Look::macos().with_keys(Layout::Windows)),
    ("omarchy", Look::omarchy()),
];

/// Renders `scene` in `look` into `target/shots/website/<file>.png`. The
/// Omarchy look is drawn in Tokyo Night, the classic looks light or dark.
fn picture(file: &str, look: Look, light: bool, size: egui::Vec2, scene: impl Fn(&mut Harness)) {
    let mut harness = Harness::for_shots(size, 2.0, light, look);
    if look == Look::omarchy() {
        harness.app.palette = tokyo_night();
        harness.app.apply_style(&harness.ctx);
    }
    crate::util::pin_now(Some(NOW));
    scene(&mut harness);
    harness.finish_animations();
    harness.shot(&out(&format!("website/{file}.png")));
}

#[test]
#[ignore = "renders the website's pictures; run docs/scripts/pictures.sh"]
fn website() {
    std::fs::create_dir_all(out("website")).unwrap();
    for (name, look) in LOOKS {
        let omarchy = look == Look::omarchy();
        // The Omarchy look follows its theme: one picture. The classic
        // looks follow the system: light and dark.
        let shades: &[(bool, &str)] = if omarchy {
            &[(false, "")]
        } else {
            &[(true, ""), (false, "-dark")]
        };
        for &(light, dark) in shades {
            for (scene, stage) in GRID {
                let file = format!("{name}-{scene}{dark}");
                picture(&file, look, light, egui::vec2(1280.0, 800.0), stage);
            }
            let (size, settings) = if omarchy {
                (egui::vec2(1440.0, 900.0), Screen::OmarchySettings)
            } else {
                (egui::vec2(1280.0, 800.0), Screen::MacSettings)
            };
            let file = format!("{name}-settings{dark}");
            picture(&file, look, light, size, |h| settings.stage(h));
            let (size, dialog) = if omarchy {
                (egui::vec2(1100.0, 1016.0), Screen::OmarchyDialog)
            } else {
                (egui::vec2(1440.0, 900.0), Screen::MacDialog)
            };
            let file = format!("{name}-connection-edit{dark}");
            picture(&file, look, light, size, |h| dialog.stage(h));
        }
    }
    // The wide workspace the home page and Your look show the Omarchy look by.
    let size = egui::vec2(1440.0, 900.0);
    picture("omarchy-workspace", Look::omarchy(), false, size, |h| {
        Screen::OmarchyWorkspace.stage(h)
    });
}
````

- [ ] **Step 2: Declare it in `mod mock`**

In `src/shots.rs`, the file ends with the `mock()` test and the closing brace of `pub(crate) mod mock`. Replace that end:

```rust
            harness.shot(&out(&format!("mock-{}.png", screen.name())));
        }
    }
}
```

with:

```rust
            harness.shot(&out(&format!("mock-{}.png", screen.name())));
        }
    }

    mod website;
}
```

- [ ] **Step 3: Run it**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --locked --features shots --lib shots::mock::website::website -- --ignored --exact`
Expected: `test result: ok. 1 passed`, and `ls target/shots/website | wc -l` prints `92` (3 classic looks x 13 scenes x light and dark, 13 Omarchy scenes, and `omarchy-workspace`).

- [ ] **Step 4: Check that the macOS renders are the site's pictures**

The macOS scenes are the ones the site shows today, so most renders match the committed pictures exactly:

```bash
for n in table table-dark structure edit-pending edit-review edit-conflict edit-production sql sql-complete sql-committed connections settings; do printf '%s ' $(magick compare -metric AE -fuzz 2% target/shots/website/macos-$n.png assets/screenshots/macos-$n.webp null: 2>&1 | cut -d' ' -f1); echo $n; done
```

Expected: `0` for each. (`filter` and `connection-edit` differ: the filter bar now opens through its action, and the connection dialog has gained "Password from a command" since the pictures were made.)

- [ ] **Step 5: Format and lint**

Run: `~/.cargo/bin/cargo fmt --check` (no output), then `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo clippy --locked --features shots --lib --tests -- -D warnings`
Expected: `Finished`, no warnings.

- [ ] **Step 6: Commit**

```bash
git add src/shots/mock/website.rs src/shots.rs
git commit -m "Render the website's pictures in every look"
```

### Task 2: The script, and the pictures

**Files:**
- Create: `docs/scripts/pictures.sh`
- Modify: `assets/screenshots/*.webp`

- [ ] **Step 1: Write the script**

Write `docs/scripts/pictures.sh`:

```bash
#!/usr/bin/env bash
# Renders the website's pictures (src/shots/mock/website.rs: every scene in
# every look) and writes them to assets/screenshots/ as lossless WebP. It
# needs a GPU (wgpu) and ImageMagick. Look at every picture before you push
# them: they show the Bookshop demo data, and they go to GitHub only once
# Igor has seen them. CARGO names the cargo to run (default: cargo).
set -euo pipefail
cd "$(dirname "$0")/../.."
rm -rf target/shots/website
"${CARGO:-cargo}" test --locked --features shots --lib shots::mock::website::website -- --ignored --exact
for png in target/shots/website/*.png; do
	name=$(basename "$png" .png)
	magick "$png" -strip -define webp:lossless=true -define webp:method=6 "assets/screenshots/$name.webp"
done
git status --short -- assets/screenshots
```

Then: `chmod +x docs/scripts/pictures.sh`

- [ ] **Step 2: Run it**

Run: `CARGO=$HOME/.cargo/bin/cargo CARGO_TARGET_DIR=$PWD/target docs/scripts/pictures.sh`
Expected: the test passes, then `git status` lists 11 modified pictures (`macos-connection-edit`, `macos-connection-edit-dark`, `macos-filter`, `macos-filter-dark`, and the 7 `omarchy-` pictures the site has today) and 59 new ones (26 `windows-`, 26 `linux-`, 7 `omarchy-`: `edit-pending`, `edit-production`, `filter`, `sql-committed`, `sql-complete`, `structure`, `workspace`). The other macOS pictures are unchanged: the conversion gives the same bytes for the same render. `ls assets/screenshots | wc -l` prints `96`.

- [ ] **Step 3: Look at them**

Make one sheet per look and Read each:

```bash
for L in macos windows linux omarchy; do magick montage target/shots/website/$L-table.png target/shots/website/$L-filter.png target/shots/website/$L-edit-review.png target/shots/website/$L-sql-complete.png target/shots/website/$L-settings.png target/shots/website/$L-connection-edit.png -tile 3x2 -geometry 640x400+6+6 -background '#888' "$SCRATCH/sheet-$L.png"; done
```

(`$SCRATCH` is your scratchpad directory.) Each sheet shows the Bookshop data in its look: Windows in Inter with Ctrl keys, Linux (Classic) the macOS look with Ctrl keys, Omarchy in Tokyo Night with its key hints along the bottom.

- [ ] **Step 4: Commit**

```bash
git add docs/scripts/pictures.sh assets/screenshots
git commit -m "Add the website's pictures for Windows, Linux and Omarchy"
```

### Task 3: Pictures follow the switch

**Files:**
- Modify: `docs/src/markdown/shots.mjs`
- Test: `docs/src/markdown/shots.test.mjs`

- [ ] **Step 1: Write the failing tests**

Write `docs/src/markdown/shots.test.mjs`:

```js
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { markdownToHtml } from 'satteri';
import { directivesPlugin } from './directives.mjs';
import { shotLinks, shotsPlugin, webpSize } from './shots.mjs';

/** The header of a lossless WebP of this size, which is all webpSize reads. */
function webp(width, height) {
	const bytes = Buffer.alloc(30);
	bytes.write('RIFF', 0, 'ascii');
	bytes.writeUInt32LE(22, 4);
	bytes.write('WEBP', 8, 'ascii');
	bytes.write('VP8L', 12, 'ascii');
	bytes.writeUInt32LE(9, 16);
	bytes[20] = 0x2f;
	bytes.writeUInt32LE((width - 1) | ((height - 1) << 14), 21);
	return bytes;
}

/** A folder of screenshots with these names, each 1280x800 unless sized. */
function folder(names, sizes = {}) {
	const dir = mkdtempSync(join(tmpdir(), 'shots-'));
	for (const name of names) {
		const [width, height] = sizes[name] ?? [1280, 800];
		writeFileSync(join(dir, `${name}.webp`), webp(width, height));
	}
	return dir;
}

const html = async (markdown, dir) => {
	const result = await markdownToHtml(markdown, {
		features: { directive: true, gfm: true },
		mdastPlugins: [directivesPlugin({})],
		hastPlugins: [shotsPlugin({ dir })],
	});
	return (result.html ?? result).trim();
};

const LINK = (name) =>
	`<a class="shot" href="/tabletist/assets/images/${name}.webp"><img src="/tabletist/assets/images/${name}.webp" alt="A table" width="2560" height="1600" loading="lazy"></a>`;

test('webpSize reads the size of a lossless WebP and nothing else', () => {
	assert.deepEqual(webpSize(webp(2560, 1600)), { width: 2560, height: 1600 });
	assert.equal(webpSize(Buffer.from('not a picture at all, just words')), undefined);
});

test('a macOS picture gets each look that has its own copy, with its dark copy', () => {
	const dir = folder(['macos-table', 'macos-table-dark', 'windows-table', 'windows-table-dark', 'omarchy-table']);
	assert.deepEqual(shotLinks('macos-table', false, dir), [
		{ name: 'macos-table', looks: 'mac all linux', hidden: 'dark:sl-hidden' },
		{ name: 'macos-table-dark', looks: 'mac all linux', hidden: 'light:sl-hidden' },
		{ name: 'windows-table', looks: 'win', hidden: 'dark:sl-hidden' },
		{ name: 'windows-table-dark', looks: 'win', hidden: 'light:sl-hidden' },
		{ name: 'omarchy-table', looks: 'omarchy', hidden: undefined },
	]);
});

test('a picture in a look part, or of another look, gets only its dark copy', () => {
	const dir = folder(['macos-table', 'macos-table-dark', 'windows-table', 'omarchy-sql']);
	assert.deepEqual(shotLinks('macos-table', true, dir), [
		{ name: 'macos-table', looks: undefined, hidden: 'dark:sl-hidden' },
		{ name: 'macos-table-dark', looks: undefined, hidden: 'light:sl-hidden' },
	]);
	assert.deepEqual(shotLinks('omarchy-sql', false, dir), [{ name: 'omarchy-sql', looks: undefined, hidden: undefined }]);
});

test('a page writes one link per copy, each with its looks, class and size', async () => {
	const dir = folder(['macos-settings', 'omarchy-settings'], { 'macos-settings': [2560, 1600], 'omarchy-settings': [2880, 1800] });
	const page = await html(LINK('macos-settings'), dir);
	assert.equal(
		page,
		'<p><a class="shot" data-looks="mac all win linux" href="/tabletist/assets/images/macos-settings.webp"><img src="/tabletist/assets/images/macos-settings.webp" alt="A table" width="2560" height="1600" loading="lazy"></a>' +
			'<a class="shot" data-looks="omarchy" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="A table" width="2880" height="1800" loading="lazy"></a></p>',
	);
});

test('a link inside a look part is left as written', async () => {
	const dir = folder(['macos-table', 'windows-table']);
	const page = await html(`::::look{mac all}\n${LINK('macos-table')}\n::::`, dir);
	assert.equal((page.match(/class="shot/g) ?? []).length, 1);
	assert.doesNotMatch(page, /windows-table/);
});
```

- [ ] **Step 2: Run them to see them fail**

Run (in `docs/`): `node --test src/markdown/shots.test.mjs`
Expected: FAIL, with `SyntaxError: The requested module './shots.mjs' does not provide an export named` (the old transform has no `shotLinks` or `webpSize`).

- [ ] **Step 3: Write the transform**

Replace `docs/src/markdown/shots.mjs` with:

```js
// Shows each screenshot in the look the reader chose and in the site's
// light or dark. A page names one picture,
// <a class="shot" href="/tabletist/assets/images/macos-filter.webp"><img ...></a>.
//
// The look: where assets/screenshots/ holds windows-filter.webp,
// linux-filter.webp or omarchy-filter.webp, a link to each follows the macOS
// one, with data-looks naming its look, so that the look switch shows one
// (tabletist.css). The macOS link names "mac all" and every look that has no
// picture of its own, so that look, and a reader without JavaScript, sees
// the macOS picture. A link inside a look's own part (a passage of
// directives.mjs) is already that look's picture and gets no copies.
//
// Light or dark: where a picture has a copy named <name>-dark.webp, a second
// link with the dark copy follows it. The light one gets "dark:sl-hidden"
// and the dark one "light:sl-hidden", Starlight's classes for one theme only.
//
// Each copy's width and height are read from its own file. A Markdown page
// hands the link over as three pieces of raw HTML in a paragraph; an MDX
// page (the home page) as JSX elements.

import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SCREENSHOTS = join(dirname(fileURLToPath(import.meta.url)), '../../../assets/screenshots');
const LINK = /^<a class="shot" href="\/tabletist\/assets\/images\/([\w-]+)\.webp">$/;

/** The looks other than macOS: the picture's prefix, and the look's name in data-looks. */
const OTHER_LOOKS = [
	['windows', 'win'],
	['linux', 'linux'],
	['omarchy', 'omarchy'],
];

/** A WebP file's width and height, from its header, or undefined. */
export function webpSize(bytes) {
	if (bytes.length < 30 || bytes.toString('ascii', 0, 4) !== 'RIFF' || bytes.toString('ascii', 8, 12) !== 'WEBP') return;
	const chunk = bytes.toString('ascii', 12, 16);
	if (chunk === 'VP8L') {
		const bits = bytes.readUInt32LE(21);
		return { width: (bits & 0x3fff) + 1, height: ((bits >> 14) & 0x3fff) + 1 };
	}
	if (chunk === 'VP8X') {
		return { width: bytes.readUIntLE(24, 3) + 1, height: bytes.readUIntLE(27, 3) + 1 };
	}
	if (chunk === 'VP8 ') {
		return { width: bytes.readUInt16LE(26) & 0x3fff, height: bytes.readUInt16LE(28) & 0x3fff };
	}
}

/**
 * The links a page's link to `name` becomes: each a picture and the
 * data-looks it is shown for (undefined: every look) and the class it adds
 * ("dark:sl-hidden", "light:sl-hidden" or none). `inLook` is true for a
 * link inside a look's own part.
 */
export function shotLinks(name, inLook, dir = SCREENSHOTS) {
	const has = (file) => existsSync(join(dir, `${file}.webp`));
	const looks = [];
	const scene = name.startsWith('macos-') && !inLook ? name.slice('macos-'.length) : undefined;
	if (scene === undefined) {
		looks.push({ name, looks: undefined });
	} else {
		const own = OTHER_LOOKS.filter(([prefix]) => has(`${prefix}-${scene}`));
		const borrowed = OTHER_LOOKS.filter((look) => !own.includes(look)).map(([, look]) => look);
		looks.push({ name, looks: ['mac', 'all', ...borrowed].join(' ') });
		for (const [prefix, look] of own) looks.push({ name: `${prefix}-${scene}`, looks: look });
	}
	return looks.flatMap(({ name: file, looks: shown }) => {
		const dark = `${file}-dark`;
		if (file.endsWith('-dark') || !has(dark)) return [{ name: file, looks: shown, hidden: undefined }];
		return [
			{ name: file, looks: shown, hidden: 'dark:sl-hidden' },
			{ name: dark, looks: shown, hidden: 'light:sl-hidden' },
		];
	});
}

/** The picture's width and height as attributes say them, or undefined. */
function sizeOf(name, dir) {
	const file = join(dir, `${name}.webp`);
	return existsSync(file) ? webpSize(readFileSync(file)) : undefined;
}

/** True for a node inside a look's own part (directives.mjs marks it data-looks). */
function inLookPart(node, ctx) {
	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) {
		if (parent.type === 'element' && parent.properties?.dataLooks) return true;
	}
	return false;
}

/** The link's opening tag and picture with `name`'s file, class, looks and size. */
function rewrite(open, image, from, link, dir) {
	const file = (value) => value.replaceAll(`/${from}.webp"`, `/${link.name}.webp"`);
	const className = link.hidden ? `shot ${link.hidden}` : 'shot';
	const looks = link.looks ? ` data-looks="${link.looks}"` : '';
	const size = sizeOf(link.name, dir);
	let picture = file(image);
	if (size) {
		picture = picture.replace(/ width="\d+"/, ` width="${size.width}"`).replace(/ height="\d+"/, ` height="${size.height}"`);
	}
	return [file(open).replace('class="shot"', `class="${className}"${looks}`), picture];
}

/** The paragraph a Markdown page puts a link in: three raw pieces, maybe with line ends. */
function markdownShot(paragraph, ctx, dir) {
	const pieces = paragraph.children.filter((child) => !(child.type === 'text' && child.value.trim() === ''));
	if (pieces.length !== 3 || pieces.some((piece) => piece.type !== 'raw')) return;
	const match = LINK.exec(pieces[0].value);
	if (!match || pieces[2].value !== '</a>') return;
	const links = shotLinks(match[1], inLookPart(paragraph, ctx), dir);
	if (links.length === 1) return;
	const raw = (value) => ({ type: 'raw', value });
	const children = links.flatMap((link) => {
		const [open, image] = rewrite(pieces[0].value, pieces[1].value, match[1], link, dir);
		return [raw(open), raw(image), raw('</a>')];
	});
	return { type: 'element', tagName: 'p', properties: {}, children };
}

const attribute = (node, name) => node.attributes.find((item) => item.name === name)?.value;

/** A JSX copy of the link with `link`'s picture, class, looks and size. */
function jsxShot(node, from, link, dir) {
	const size = sizeOf(link.name, dir);
	const rename = (value) => value.replace(`/${from}.webp`, `/${link.name}.webp`);
	const copy = (element, top) => {
		const attributes = element.attributes.map((item) => {
			if (top && item.name === 'class') return { ...item, value: link.hidden ? `shot ${link.hidden}` : 'shot' };
			if (item.name === 'href' || item.name === 'src') return { ...item, value: rename(item.value) };
			if (size && (item.name === 'width' || item.name === 'height')) return { ...item, value: String(size[item.name]) };
			return { ...item };
		});
		if (top && link.looks) attributes.push({ type: 'mdxJsxAttribute', name: 'data-looks', value: link.looks });
		const { position, ...rest } = element;
		const children = element.children.map((child) => (child.attributes ? copy(child, false) : { ...child }));
		return { ...rest, attributes, children };
	};
	return copy(node, true);
}

export function shotsPlugin({ dir = SCREENSHOTS } = {}) {
	return {
		name: 'tabletist-shots',
		element: {
			filter: ['p'],
			visit(paragraph, ctx) {
				return markdownShot(paragraph, ctx, dir);
			},
		},
		mdxJsxFlowElement: {
			filter: ['a'],
			visit(node, ctx) {
				if (attribute(node, 'class') !== 'shot') return;
				const match = /\/([\w-]+)\.webp$/.exec(attribute(node, 'href') ?? '');
				if (!match) return;
				const links = shotLinks(match[1], attribute(node, 'data-looks') !== undefined, dir);
				if (links.length === 1) return;
				ctx.replaceNode(node, links.map((link) => jsxShot(node, match[1], link, dir)));
			},
		},
	};
}
```

- [ ] **Step 4: Run the tests**

Run (in `docs/`): `node --test src/markdown/shots.test.mjs`
Expected: `pass 5`, `fail 0`.

- [ ] **Step 5: Commit**

```bash
git add docs/src/markdown/shots.mjs docs/src/markdown/shots.test.mjs
git commit -m "Show each website picture in the look the reader chose"
```

### Task 4: The pages

**Files:**
- Modify: `docs/src/content/docs/index.mdx` (the hero, and the Omarchy picture)
- Modify: `docs/src/content/docs/your-look.md` (the Omarchy part's picture)
- Modify: `docs/src/content/docs/settings-window.md` (the last picture)

- [ ] **Step 1: The hero follows the switch**

The hero is HTML in the front matter, which no transform reads, so it names each copy itself. In `docs/src/content/docs/index.mdx`, replace the two lines under `html: |`:

```html
      <img class="hero-shot dark:sl-hidden" src="/tabletist/assets/images/macos-table.webp" width="2560" height="1600" alt="Tabletist in its macOS look: a table's data grid, the sidebar of tables on the left and the row panel on the right" />
      <img class="hero-shot light:sl-hidden" src="/tabletist/assets/images/macos-table-dark.webp" width="2560" height="1600" alt="Tabletist in its macOS look: a table's data grid, the sidebar of tables on the left and the row panel on the right" />
```

with these seven (each `loading="lazy"`, so a hidden copy is not downloaded):

```html
      <img class="hero-shot dark:sl-hidden" data-looks="mac all" src="/tabletist/assets/images/macos-table.webp" width="2560" height="1600" alt="Tabletist in its macOS look: a table's data grid, the sidebar of tables on the left and the row panel on the right" loading="lazy" />
      <img class="hero-shot light:sl-hidden" data-looks="mac all" src="/tabletist/assets/images/macos-table-dark.webp" width="2560" height="1600" alt="Tabletist in its macOS look: a table's data grid, the sidebar of tables on the left and the row panel on the right" loading="lazy" />
      <img class="hero-shot dark:sl-hidden" data-looks="win" src="/tabletist/assets/images/windows-table.webp" width="2560" height="1600" alt="Tabletist in its Windows look: a table's data grid, the sidebar of tables on the left and the row panel on the right" loading="lazy" />
      <img class="hero-shot light:sl-hidden" data-looks="win" src="/tabletist/assets/images/windows-table-dark.webp" width="2560" height="1600" alt="Tabletist in its Windows look: a table's data grid, the sidebar of tables on the left and the row panel on the right" loading="lazy" />
      <img class="hero-shot dark:sl-hidden" data-looks="linux" src="/tabletist/assets/images/linux-table.webp" width="2560" height="1600" alt="Tabletist on Linux in its classic look: a table's data grid, the sidebar of tables on the left and the row panel on the right" loading="lazy" />
      <img class="hero-shot light:sl-hidden" data-looks="linux" src="/tabletist/assets/images/linux-table-dark.webp" width="2560" height="1600" alt="Tabletist on Linux in its classic look: a table's data grid, the sidebar of tables on the left and the row panel on the right" loading="lazy" />
      <img class="hero-shot" data-looks="omarchy" src="/tabletist/assets/images/omarchy-table.webp" width="2560" height="1600" alt="Tabletist in its Omarchy look: a table's data grid, the sidebar of tables on the left and the row panel on the right" loading="lazy" />
```

- [ ] **Step 2: The wide Omarchy shot has its own name**

`omarchy-table.webp` is now the Omarchy copy of the table scene. The wide workspace the home page and Your look show is `omarchy-workspace.webp`. In `docs/src/content/docs/index.mdx` and in `docs/src/content/docs/your-look.md`, replace, once in each file:

```html
<a class="shot" href="/tabletist/assets/images/omarchy-table.webp"><img src="/tabletist/assets/images/omarchy-table.webp"
```

with:

```html
<a class="shot" href="/tabletist/assets/images/omarchy-workspace.webp"><img src="/tabletist/assets/images/omarchy-workspace.webp"
```

(the rest of each line, its alt text and size, stays).

- [ ] **Step 3: The second Settings picture, without JavaScript only**

The picture at the top of Settings window now shows the Omarchy Settings screen to Omarchy readers. The one at the page's end showed it to every look; it stays for the reading with every look written out. In `docs/src/content/docs/settings-window.md`, put the last line of the file, the link to `omarchy-settings.webp`, in a passage for `all`:

```markdown
::::look{all}
<a class="shot" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look, with settings.toml beside the options" width="2880" height="1800" loading="lazy"></a>
::::
```

- [ ] **Step 4: Build and check**

Run (in `docs/`): `npm run check`
Expected: every test passes and `check: 25 pages`. Then:

```bash
grep -o 'data-looks="[^"]*" href="/tabletist/assets/images/[a-z-]*' dist/browsing-data/index.html | head -7
```

Expected: `macos-table` and `macos-table-dark` with `mac all`, then `windows-table`, `windows-table-dark` (`win`), `linux-table`, `linux-table-dark` (`linux`), `omarchy-table` (`omarchy`).

- [ ] **Step 5: Commit**

```bash
git add docs/src/content/docs/index.mdx docs/src/content/docs/your-look.md docs/src/content/docs/settings-window.md
git commit -m "Show the home page's first picture in the reader's look"
```

### Task 5: Say how the pictures are made

**Files:**
- Modify: `AGENTS.md` (the Website section's paragraph on screenshots)
- Modify: `docs/superpowers/specs/2026-12-03-website-pictures-per-look-design.md`

- [ ] **Step 1: AGENTS.md**

In `AGENTS.md`, replace:

```markdown
  The site's are lossless WebP, rendered from the scenes of `src/shots.rs`
  (the Bookshop data, never a real project's). Where `name-dark.webp` sits
  beside `name.webp`, the site shows it in dark mode by itself
  (`docs/src/markdown/shots.mjs`): a page names the light one only. A
  link whose class is more than `shot` is left alone, as on `your-look.md`,
  which shows the other appearance than the reader's on purpose.
```

with:

```markdown
  The site's are lossless WebP of the Bookshop data, never a real
  project's: `docs/scripts/pictures.sh` renders every scene in every look
  (`src/shots/mock/website.rs`) as `<look>-<scene>[-dark].webp`, with
  `<look>` one of `macos`, `windows`, `linux` and `omarchy`. Look at each
  one before a push: pictures go to GitHub only once Igor has seen them.
  A page names the macOS picture, and `docs/src/markdown/shots.mjs` shows
  the look chosen in the switch its own copy, and the dark copy
  (`name-dark.webp`) in dark mode. A link inside a look's own part, or to
  another look's picture, gets its dark copy only. A link whose class is
  more than `shot` is left alone, as on `your-look.md`, which shows the
  other appearance than the reader's on purpose.
```

- [ ] **Step 2: The spec names the generator's file**

In the spec's section 2, replace

```markdown
- `src/shots.rs` gets `#[test] #[ignore] fn website()` in `mod mock`. It
```

with

```markdown
- `src/shots/mock/website.rs`, a child of `mod mock` in `src/shots.rs`,
  holds `#[test] #[ignore] fn website()`. It
```

- [ ] **Step 3: Commit**

```bash
git add AGENTS.md docs/superpowers/specs/2026-12-03-website-pictures-per-look-design.md
git commit -m "Say how the website's pictures are made"
```

### Task 6: Check in a browser, then Igor looks

- [ ] **Step 1: Serve the site**

Run (in `docs/`), in the background: `npx astro preview --port 4391`

- [ ] **Step 2: Each look shows its own picture**

With headless Chromium (`chromium --headless=new --remote-debugging-port=...`, driven over the DevTools protocol), open `http://localhost:4391/tabletist/browsing-data/`, `/tabletist/settings-window/` and `/tabletist/`, and evaluate:

```js
(() => {
  const out = {};
  const shown = () => [...document.querySelectorAll('a.shot img, img.hero-shot')].filter((i) => i.getClientRects().length).map((i) => i.src.split('/').pop());
  out.loaded = performance.getEntriesByType('resource').filter((e) => /images\//.test(e.name)).map((e) => e.name.split('/').pop());
  for (const look of ['mac', 'win', 'linux', 'omarchy']) { document.documentElement.dataset.look = look; out[look] = shown(); }
  delete document.documentElement.dataset.look;
  out.none = shown();
  return JSON.stringify(out);
})()
```

Expected on Browsing data: `mac` shows `macos-table`, `macos-filter`, `macos-structure`; `win` the `windows-` ones; `linux` the `linux-` ones; `omarchy` the `omarchy-` ones; `none` (no JavaScript) the macOS ones. `loaded` holds only the pictures of the look the page opened in. On the home page each look's hero and the four grid pictures are its own, and `omarchy-workspace` shows in every look. On Settings window `none` shows `macos-settings` and `omarchy-settings`, every other look one picture.

- [ ] **Step 3: Stop the server**

Run (in `docs/`): `npx astro preview stop`

- [ ] **Step 4: Igor looks at the pictures**

Send Igor the four sheets of Task 2 Step 3 and say where the pictures are. Nothing is pushed and no pull request is opened until he says yes. On his yes, push the branch and open the pull request.
