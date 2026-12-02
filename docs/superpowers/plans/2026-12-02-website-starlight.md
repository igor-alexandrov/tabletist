# The website on Starlight: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the website in `docs/` with Starlight (Astro) instead of
Jekyll and jekyll-vitepress-theme, keeping every page's text, URL and
heading anchors, the screenshots, `llms.txt`, `llms-full.txt`, the pages'
`.md` copies, `sitemap.xml`, the share and analytics tags, the MacPip badge
and the checks the Docs workflow runs.

**Architecture:** `docs/` becomes an Astro project. The pages move flat into
`docs/src/content/docs/`, so `/tabletist/<name>/` stays each page's URL; a
one-off script turns their Liquid tags into plain links and the `<a
class="shot">` markup the old include wrote. The sidebar's order lives in
`docs/src/sidebar.mjs`, shared by the config and by the endpoints that
write `llms.txt`, `llms-full.txt` and each page's `.md`. A route
middleware adds the head tags Starlight does not write.
`scripts/repo-assets.mjs` copies the icon and the screenshots from
`assets/` before each build, as `_plugins/repo_assets.rb` did.
`starlight-links-validator` fails the build on a broken link to a page or
heading, and `scripts/check.mjs` checks what it does not see (pictures and
their alt text, analytics, the extra files), as `bin/check` did with
html-proofer.

**Tech stack:** Astro 7.3.6, Starlight 0.43.2, starlight-links-validator
0.27.1, npm. The packages need Node 22.23.4 or later; CI uses Node 24.
Cargo is `~/.cargo/bin/cargo`; set `CARGO_TARGET_DIR` to the worktree's
`target/`.

**Base:** `035cc214` (`main`), with this plan committed on top. The diffs
below apply to it with `git apply`.

**Where commands run:** every Run line starts at the repository's root.
Lines for the site say `(cd docs && ...)`, so the shell's directory never
changes.

**How it was made:** the whole change was built and checked first (a clean
`npm ci`, `npm run check`, `cargo fmt --check`, the Rust test that reads a
page, every heading anchor of the live site, a phone-width and a dark look
by eye), then two reviewers broke the draft and read this plan, and their
findings are in it. The file contents below are that tree's. Replaying
this plan's blocks and the conversion script on a fresh copy of the base
gives the same tree byte for byte, `package-lock.json` included (it comes
from `npm install --before=2026-12-02T06:00:00Z`).

---

## What changes for a visitor (each needs a yes)

These are the departures from the current site. Run 2 (at the end) can
bring back the ones wanted.

1. **The look.** Starlight's own layout and type, in the icon's blues, as
   in the prototype: the home page's screenshot wide under the headline,
   and the features as cards with line icons instead of emoji. Code blocks
   keep the GitHub colors but get Starlight's frames and copy button.
2. **The home page's headline.** The big gradient "Tabletist" above "Your
   databases, native and fast" is gone; the name is in the header, and the
   headline is the hero's title. The page's `<title>` stays "Tabletist".
3. **The header.** The Guide, Reference and Download links and the GitHub
   star count go. The sidebar lists every page (Download is in Guide) and
   the header keeps a GitHub icon.
4. **"Copy page".** The button next to each page's title goes. Each page's
   Markdown stays at its `.md` URL (`/tabletist/browsing-data.md`).
5. **Structured data.** The theme's JSON-LD (`TechArticle`, the publisher)
   goes. The Open Graph and X tags stay, with the same picture and alt
   text, and the robots hint for a large preview.
6. **The footer.** Only the home page has one, as now: the MIT line, the
   MacPip badge and the copyright, without "Docs built with Jekyll
   VitePress". The other pages keep "Edit page", now pointing at
   `docs/src/content/docs/<name>.md`.
7. **Small ones.** `llms-full.txt` opens "Tabletist: Full Documentation"
   (AGENTS.md has no em dashes). `og:locale` reads `en-US` (was `en_US`).
   In the `.md` copies an apostrophe in a screenshot's alt text is `'`
   (was `&#39;`) and the blank line after each screenshot goes. The 404
   page names no canonical URL. Pages load whole instead of by Turbo frame
   visits. `sitemap.xml` becomes an index naming `sitemap-0.xml`, which
   lists the same 16 pages.

---

## File map

- Create `docs/package.json`, `docs/package-lock.json`: the site's
  packages, pinned.
- Create `docs/tsconfig.json`, `docs/src/content.config.ts`: Starlight's
  defaults.
- Create `docs/astro.config.mjs`: the site under `/tabletist`, the logo
  from `assets/icon`, the edit link, the analytics and X tags, the footer
  override, the sidebar, the route middleware, the locale, the code colors,
  the link validator.
- Create `docs/src/sidebar.mjs`: the sidebar's groups and order.
- Create `docs/src/routeData.ts`: the head tags Starlight does not write,
  and the home page's title.
- Create `docs/src/styles/tabletist.css`: the blues, the screenshot frame,
  the home page's hero, grid and footer.
- Create `docs/src/components/Footer.astro`: Starlight's footer plus the
  analytics image for visits without JavaScript.
- Create `docs/src/lib/markdown.ts`, `docs/src/pages/[...slug].md.ts`,
  `docs/src/pages/llms.txt.ts`, `docs/src/pages/llms-full.txt.ts`: the
  Markdown copies and the two files for language models.
- Create `docs/src/pages/sitemap.xml.ts`, `docs/public/robots.txt`.
- Create `docs/scripts/repo-assets.mjs`: copies the icon and screenshots
  in.
- Create `docs/scripts/check.mjs`: checks the built site.
- Move `docs/_guide/*.md`, `docs/_reference/*.md` to
  `docs/src/content/docs/` (converted), and `docs/index.md` to
  `docs/src/content/docs/index.mdx` (rewritten).
- Delete `docs/_config.yml`, `docs/Gemfile`, `docs/Gemfile.lock`,
  `docs/_data/`, `docs/_includes/`, `docs/_plugins/`, `docs/bin/`.
- Modify `.gitignore`, `.github/workflows/docs.yml`,
  `.github/workflows/claude-review.yml` (leave the new lock file out of
  the review's diff, as `Cargo.lock` is),
  `crates/tabletist-core/src/connections/file.rs` (the path of the page
  its test reads), `AGENTS.md` (the Website section).

Commits: this plan is committed first, on its own. Then "Build the
website with Starlight" (Tasks 1 to 5: the site cannot build half on one
and half on the other), then "Describe the Starlight site in AGENTS.md"
(Task 6). Each passes the checks on its own.

---

### Task 1: The Astro project

**Files:**
- Create: `docs/package.json`, `docs/package-lock.json`, `docs/tsconfig.json`, `docs/src/content.config.ts`, `docs/scripts/repo-assets.mjs`
- Modify: `.gitignore`

- [ ] **Step 1: Write `docs/package.json`**

```json
{
  "name": "tabletist-website",
  "private": true,
  "type": "module",
  "scripts": {
    "assets": "node scripts/repo-assets.mjs",
    "dev": "npm run assets && astro dev",
    "build": "npm run assets && astro build",
    "check": "npm run build && node scripts/check.mjs",
    "preview": "astro preview"
  },
  "dependencies": {
    "@astrojs/starlight": "0.43.2",
    "astro": "7.3.6",
    "sharp": "0.35.3",
    "starlight-links-validator": "0.27.1"
  }
}
```

- [ ] **Step 2: Install, which writes `docs/package-lock.json`**

Run: `(cd docs && npm install --before=2026-12-02T06:00:00Z)`
Expected: `added ... packages`. The date keeps the dependencies' own
dependencies at the versions the draft was checked with. npm 11 may warn
that it did not run esbuild's install script (`npm warn
install-scripts`); the build does not need it.

- [ ] **Step 3: Write Starlight's two default files**

Write `docs/tsconfig.json`:

```json
{
  "extends": "astro/tsconfigs/strict",
  "include": [".astro/types.d.ts", "**/*"],
  "exclude": ["dist"]
}
```

Write `docs/src/content.config.ts`:

```ts
import { defineCollection } from 'astro:content';
import { docsLoader } from '@astrojs/starlight/loaders';
import { docsSchema } from '@astrojs/starlight/schema';

export const collections = {
	docs: defineCollection({ loader: docsLoader(), schema: docsSchema() }),
};
```

- [ ] **Step 4: Write `docs/scripts/repo-assets.mjs`**

```js
// The site shows the app's icon and its screenshots. They live in the
// repository's assets/ folder, outside the site's source, so that there is one
// copy of each. This copies the icon and every picture in assets/screenshots
// into public/assets/images/ (ignored by git), which the site publishes under
// /assets/images/. The build and the dev server run it first.

import { copyFileSync, mkdirSync, readdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const site = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(site, '..');
const out = join(site, 'public/assets/images');

const screenshots = readdirSync(join(repo, 'assets/screenshots'))
	.filter((name) => /\.(png|webp)$/.test(name))
	.sort();
if (screenshots.length === 0) {
	throw new Error('repo-assets: no screenshots in assets/screenshots');
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
copyFileSync(join(repo, 'assets/icon/tabletist.svg'), join(out, 'tabletist.svg'));
for (const name of screenshots) {
	copyFileSync(join(repo, 'assets/screenshots', name), join(out, name));
}
console.log(`repo-assets: the icon and ${screenshots.length} screenshots`);
```

- [ ] **Step 5: Ignore the build's output instead of Jekyll's**

```diff
diff --git a/.gitignore b/.gitignore
index 4f8340ec..c80e3519 100644
--- a/.gitignore
+++ b/.gitignore
@@ -2,7 +2,7 @@
 *.png
 !assets/**/*.png
 !packaging/**/*.png
-/docs/_site
-/docs/.jekyll-cache
-/docs/.bundle
-/docs/vendor
+/docs/node_modules
+/docs/dist
+/docs/.astro
+/docs/public/assets/images
```

- [ ] **Step 6: Run the copy**

Run: `(cd docs && npm run assets)`
Expected: `repo-assets: the icon and 25 screenshots`, and
`git status --short docs/public` prints nothing (the folder is ignored).

### Task 2: The pages, the sidebar and the look

**Files:**
- Move and convert: `docs/_guide/*.md`, `docs/_reference/*.md` to `docs/src/content/docs/`
- Move and rewrite: `docs/index.md` to `docs/src/content/docs/index.mdx`
- Create: `docs/src/sidebar.mjs`, `docs/astro.config.mjs`, `docs/src/routeData.ts`, `docs/src/components/Footer.astro`, `docs/src/styles/tabletist.css`

- [ ] **Step 1: Write the conversion script to the scratchpad, not the repository**

It runs once and is not committed. Save it as
`<scratchpad>/convert-jekyll.py`:

```python
"""Moves the Jekyll pages to Starlight. Run once, from docs/: python3 -I <scratchpad>/convert-jekyll.py

Writes each page of _guide/ and _reference/ to src/content/docs/<name>.md with
git mv, then rewrites it in place: {% link _guide/x.md %} becomes /tabletist/x/,
{% include shot.html ... %} the same <a class="shot"><img></a> the include
wrote, and nav_order is dropped (the sidebar's order is in src/sidebar.mjs).
"""

import re
import subprocess
from pathlib import Path

BASE = "/tabletist"
LINK = re.compile(r"\{%\s*link\s+_(?:guide|reference)/([a-z0-9-]+)\.md\s*%\}")
SHOT = re.compile(r"\{%\s*include\s+shot\.html\s+(.*?)%\}", re.S)
ATTR = re.compile(r'(\w+)="([^"]*)"')


def shot(match):
    attrs = dict(ATTR.findall(match.group(1)))
    src = f"{BASE}/assets/images/{attrs['file']}.webp"
    # Only what would end the attribute or start an entity is escaped.
    alt = attrs["alt"].replace("&", "&amp;").replace('"', "&quot;")
    width = attrs.get("width", "2560")
    height = attrs.get("height", "1600")
    return (
        f'<a class="shot" href="{src}"><img src="{src}" alt="{alt}" '
        f'width="{width}" height="{height}" loading="lazy"></a>'
    )


for page in sorted(Path("_guide").glob("*.md")) + sorted(Path("_reference").glob("*.md")):
    target = Path("src/content/docs") / page.name
    subprocess.run(["git", "mv", str(page), str(target)], check=True)
    text = target.read_text()
    text = re.sub(r"^nav_order:.*\n", "", text, count=1, flags=re.M)
    text = LINK.sub(lambda m: f"{BASE}/{m.group(1)}/", text)
    text = SHOT.sub(shot, text)
    if "{%" in text or "{{" in text:
        raise SystemExit(f"{target}: Liquid left after the conversion")
    target.write_text(text)
    print(target)
```

- [ ] **Step 2: Run it**

Run: `(cd docs && mkdir -p src/content/docs && python3 -I <scratchpad>/convert-jekyll.py && rmdir _guide _reference)`
Expected: 15 lines, one per page (`src/content/docs/agents.md` to
`src/content/docs/translating.md`). `git status --short docs` lists the 15
pages as `RM _guide/... -> src/content/docs/...` (moved, then changed),
next to Task 1's new files. Then:

Run: `grep -c 'class="shot"' docs/src/content/docs/*.md | awk -F: '{s+=$2} END {print s}'`
Expected: `28`, the guide and reference pages' 28 `{% include shot.html %}`
(the home page's are written in Step 3).

- [ ] **Step 3: Move the home page and write it for Starlight**

Run: `git mv docs/index.md docs/src/content/docs/index.mdx`, then replace
its whole text with:

```mdx
---
title: Tabletist
description: A fast, native database client for PostgreSQL, MySQL, MariaDB, SQLite and BigQuery, and for your CSV, Parquet and JSON files.
template: splash
editUrl: false
hero:
  title: Your databases, native and fast
  tagline: A database client for PostgreSQL, MySQL, MariaDB, SQLite and BigQuery, and for your CSV, Parquet and JSON files. Written in Rust, for Linux, macOS and Windows.
  image:
    html: |
      <img class="hero-shot dark:sl-hidden" src="/tabletist/assets/images/macos-table.webp" width="2560" height="1600" alt="Tabletist in its macOS look: a table's data grid, the sidebar of tables on the left and the row panel on the right" />
      <img class="hero-shot light:sl-hidden" src="/tabletist/assets/images/macos-table-dark.webp" width="2560" height="1600" alt="Tabletist in its macOS look: a table's data grid, the sidebar of tables on the left and the row panel on the right" />
  actions:
    - text: Download
      link: /tabletist/download/
      icon: right-arrow
    - text: What is Tabletist?
      link: /tabletist/what-is-tabletist/
      variant: secondary
    - text: GitHub
      link: https://github.com/igor-alexandrov/tabletist
      icon: github
      variant: minimal
---

import { Card, CardGrid } from '@astrojs/starlight/components';

<CardGrid>
	<Card title="Fast, even far away" icon="rocket">
		Written in Rust, with no browser inside. On PostgreSQL, MySQL and MariaDB, opening a table, loading a page and running a read-only SELECT usually wait on the server once, so a remote database feels close. [Why it is fast](/tabletist/speed-and-security/)
	</Card>
	<Card title="Databases and files" icon="database">
		PostgreSQL, MySQL (MariaDB too), SQLite and BigQuery, and folders of CSV, Parquet, JSON and Excel files, with the same grid, row panel and SQL editor for each. One query joins a file to a database's live tables. [Open files as tables](/tabletist/connections/#files)
	</Card>
	<Card title="Secure connections" icon="padlock">
		TLS that checks the certificate when you choose verify-full, SSH tunnels (through ProxyJump and ProxyCommand too) that check the SSH server's key, and passwords kept in the system keyring, never in a file. [How connections work](/tabletist/connections/)
	</Card>
	<Card title="Careful with production" icon="warning">
		PostgreSQL, MySQL and SQLite keep read-only themselves, not a guess from the SQL. A production connection opens read-only unless you say otherwise, and a save to production asks first, with its SQL on screen.
	</Card>
	<Card title="Edit in the grid" icon="pencil">
		Change values, add, duplicate and delete rows, pick dates from a calendar, and search the table a one-column foreign key points at. A save is one transaction, and stops to ask when someone else changed the row. [How editing works](/tabletist/editing-data/)
	</Card>
	<Card title="Made for browsing" icon="magnifier">
		Sort, filter and page on the server. Find any table with quick open, read a row's every field, follow its foreign keys, and read a table's structure and DDL. Copy a selection as CSV, JSON, Markdown or SQL, or export a table or a result to a file. [Browse a table](/tabletist/browsing-data/)
	</Card>
	<Card title="SQL editor" icon="forward-slash">
		Run the statement at the cursor or the whole script, read-only or read-write, with completion, a formatter, optional Vim keys and a history of recent runs. [Open the guide](/tabletist/sql-editor/)
	</Card>
	<Card title="Agents" icon="puzzle">
		Let Claude Code, Cursor and other agents read the databases you choose, over MCP. Reads only, within your limits, with a log of their calls. [Connect an agent](/tabletist/agents/)
	</Card>
	<Card title="Open and signed" icon="approve-check-circle">
		Free under the MIT license. Each release's checksums are signed, the macOS app is signed and notarized, an update installs only once it verifies, and the dependencies are audited every day. [How releases are checked](/tabletist/speed-and-security/#releases-and-updates)
	</Card>
</CardGrid>

## Two looks, one app

The picture above is the macOS look, and Windows gets a close relative of
it. On Linux, Tabletist takes the Omarchy look: square, keyboard first,
with vim keys and the desktop's monospace font throughout. On Omarchy it
follows the desktop's theme and recolors when you switch themes. Each
system can have the other look too: **Settings › Appearance › Interface**
switches between the classic look and the Omarchy one at once, and
**Settings › General › Language** between English, Português (Brasil)
and Русский.
Read about [the Omarchy look](/tabletist/omarchy/) and
[Tabletist on macOS](/tabletist/macos/).

<a class="shot" href="/tabletist/assets/images/omarchy-table.webp"><img src="/tabletist/assets/images/omarchy-table.webp" alt="Tabletist in its Omarchy look: the same table in a dark, square, keyboard-first layout with key hints along the bottom" width="2880" height="1800" loading="lazy" /></a>

## A closer look

<div class="shot-grid">
	<figure>
		<a class="shot" href="/tabletist/assets/images/macos-edit-review.webp"><img src="/tabletist/assets/images/macos-edit-review.webp" alt="Review SQL open above the bar of pending changes" width="2560" height="1600" loading="lazy" /></a>
		<figcaption>Read the SQL of your changes before it runs.</figcaption>
	</figure>
	<figure>
		<a class="shot" href="/tabletist/assets/images/macos-edit-conflict.webp"><img src="/tabletist/assets/images/macos-edit-conflict.webp" alt="The question about a row that changed on the server" width="2560" height="1600" loading="lazy" /></a>
		<figcaption>See what changed on the server before you decide.</figcaption>
	</figure>
	<figure>
		<a class="shot" href="/tabletist/assets/images/macos-sql-complete.webp"><img src="/tabletist/assets/images/macos-sql-complete.webp" alt="The completion list in the SQL editor" width="2560" height="1600" loading="lazy" /></a>
		<figcaption>Write SQL with completion for tables and columns.</figcaption>
	</figure>
	<figure>
		<a class="shot" href="/tabletist/assets/images/macos-connections.webp"><img src="/tabletist/assets/images/macos-connections.webp" alt="The connection picker with connections tagged by environment" width="2560" height="1600" loading="lazy" /></a>
		<figcaption>Keep every connection, tagged with its environment.</figcaption>
	</figure>
</div>

## Quick far away, careful up close

Most of the wait on a remote database is the network. Tabletist sends
what each step needs together, so on PostgreSQL, MySQL and MariaDB
opening a table, loading a page, counting rows and running a read-only
`SELECT` usually take one round trip (a MySQL table with a `FLOAT`
column takes more). Through a network that adds 200 ms to
each round trip, a table opens in about 0.2 seconds.

It is careful with what you trust it with: passwords stay in the system
keyring, PostgreSQL, MySQL and SQLite keep read-only themselves, and an update installs
only once its signature checks out.
[Read about speed and security](/tabletist/speed-and-security/).

## Try it without a database

Start Tabletist with `--demo` and it opens a sample database, so you can
look around before you connect to your own.
[Get started](/tabletist/getting-started/).

<footer class="home-footer">
	<p>Released under the MIT License.</p>
	{/* The MacPip badge, MacPip's own code: the listing links to this page, and MacPip looks for the badge here. */}
	<p>
		<a href="https://macpip.com/apps/tabletist?ref=badge"><img src="https://macpip.com/badge/tabletist.svg" height="58" alt="Listed on MacPip" /></a>
	</p>
	<p>Copyright © 2026 Igor Alexandrov.</p>
</footer>
```

- [ ] **Step 4: Write `docs/src/sidebar.mjs`**

```js
// The sidebar's groups and the order of their pages, by file name in
// src/content/docs. astro.config.mjs builds the sidebar from it, and llms.txt
// and llms-full.txt list the pages in the same order.
export const sidebar = [
	{
		label: 'Guide',
		items: [
			'what-is-tabletist',
			'speed-and-security',
			'download',
			'getting-started',
			'browsing-data',
			'editing-data',
			'sql-editor',
			'agents',
			'omarchy',
			'macos',
		],
	},
	{
		label: 'Reference',
		items: [
			'connections',
			'keyboard-shortcuts',
			'settings-and-files',
			'build-from-source',
			'translating',
		],
	},
];
```

- [ ] **Step 5: Write `docs/astro.config.mjs`**

```js
// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import starlightLinksValidator from 'starlight-links-validator';
import { sidebar } from './src/sidebar.mjs';

// The site is served under /tabletist. Pages live flat in src/content/docs, so
// each page's URL is its file name, as on the Jekyll site before it.
export default defineConfig({
	site: 'https://igor.works',
	base: '/tabletist',
	trailingSlash: 'always',
	integrations: [
		starlight({
			title: 'Tabletist',
			description:
				'A fast, native database client for PostgreSQL, MySQL, MariaDB, SQLite and BigQuery, and for your CSV, Parquet and JSON files.',
			logo: { src: '../assets/icon/tabletist.svg', alt: 'Tabletist' },
			favicon: '/assets/images/tabletist.svg',
			social: [
				{ icon: 'github', label: 'GitHub', href: 'https://github.com/igor-alexandrov/tabletist' },
			],
			editLink: {
				baseUrl: 'https://github.com/igor-alexandrov/tabletist/edit/main/docs/',
			},
			customCss: ['./src/styles/tabletist.css'],
			components: {
				// Adds the Simple Analytics image for visits without JavaScript.
				Footer: './src/components/Footer.astro',
			},
			head: [
				// Simple Analytics: cookie-free visit counts, in igor.works'
				// dashboard.
				{
					tag: 'script',
					attrs: { async: true, defer: true, src: 'https://scripts.simpleanalyticscdn.com/latest.js' },
				},
				// Names the author's X account: Build in Public reads it to
				// verify that igor.works is Igor's.
				{ tag: 'meta', attrs: { name: 'twitter:creator', content: '@igor_alexandrov' } },
			],
			sidebar,
			// The share picture, the robots hint and the home page's title.
			routeMiddleware: './src/routeData.ts',
			locales: { root: { label: 'English', lang: 'en-US' } },
			// Code in the GitHub colors, as before. A first line such as
			// "#: src/ui/settings/mod.rs" in a .po example is code, not a
			// file name for the frame's title.
			expressiveCode: {
				themes: ['github-dark', 'github-light'],
				frames: { extractFileNameFromCode: false },
			},
			// Fails the build on a link to a page or a heading that does not exist.
			plugins: [starlightLinksValidator()],
		}),
	],
});
```

- [ ] **Step 6: Write `docs/src/routeData.ts`**

```ts
// The head tags Starlight does not write, as the Jekyll site had them: the
// share picture with each page's title as its alt text, the title and
// description for X, the robots hint for a large preview, and on the home
// page the name alone as its title. The 404 page names no canonical URL.

import { defineRouteMiddleware } from '@astrojs/starlight/route-data';

const IMAGE = 'https://igor.works/tabletist/assets/images/macos.png';

export const onRequest = defineRouteMiddleware((context) => {
	const { head, entry } = context.locals.starlightRoute;
	const title = entry.data.title;
	const description = entry.data.description;
	// Here the home page's id is "" (in getCollection it is "index").
	if (entry.id === '') {
		for (const tag of head) {
			if (tag.tag === 'title') tag.content = title;
			if (tag.attrs?.property === 'og:type') tag.attrs.content = 'website';
		}
	}
	if (entry.id === '404') {
		const canonical = head.findIndex((tag) => tag.tag === 'link' && tag.attrs?.rel === 'canonical');
		if (canonical >= 0) head.splice(canonical, 1);
	}
	head.push(
		{
			tag: 'meta',
			attrs: { name: 'robots', content: 'index,follow,max-image-preview:large,max-snippet:-1,max-video-preview:-1' },
		},
		{ tag: 'meta', attrs: { property: 'og:image', content: IMAGE } },
		{ tag: 'meta', attrs: { property: 'og:image:secure_url', content: IMAGE } },
		{ tag: 'meta', attrs: { property: 'og:image:alt', content: title } },
		{ tag: 'meta', attrs: { name: 'twitter:title', content: title } },
		{ tag: 'meta', attrs: { name: 'twitter:image', content: IMAGE } },
		{ tag: 'meta', attrs: { name: 'twitter:image:alt', content: title } },
	);
	if (description) head.push({ tag: 'meta', attrs: { name: 'twitter:description', content: description } });
});
```

- [ ] **Step 7: Write `docs/src/components/Footer.astro`**

```astro
---
// Starlight's own footer, then the Simple Analytics image that counts a visit
// without JavaScript. Every page has the footer, so every page counts once.
import Default from '@astrojs/starlight/components/Footer.astro';
---

<Default><slot /></Default>
<noscript><img src="https://queue.simpleanalyticscdn.com/noscript.gif" alt="" referrerpolicy="no-referrer-when-downgrade" /></noscript>
```

- [ ] **Step 8: Write `docs/src/styles/tabletist.css`**

```css
/* The icon's blues, as on the current site. */
:root {
	--sl-color-accent-low: #172554;
	--sl-color-accent: #2563eb;
	--sl-color-accent-high: #bfdbfe;
}
:root[data-theme='light'] {
	--sl-color-accent-low: #dbeafe;
	--sl-color-accent: #1d4ed8;
	--sl-color-accent-high: #1e3a8a;
}

/* Screenshots: a frame around each, and no link styling. */
.sl-markdown-content a.shot {
	display: block;
	margin-block: 1.25rem;
	text-decoration: none;
}
.sl-markdown-content a.shot img {
	display: block;
	max-width: 100%;
	height: auto;
	border: 1px solid var(--sl-color-gray-5);
	border-radius: 10px;
	box-shadow: 0 8px 28px rgba(0, 0, 0, 0.12);
}

/* The home page: a wide screenshot under the hero text. */
.hero {
	grid-template-columns: 1fr !important;
	text-align: center;
	justify-items: center;
}
.hero > .hero-html {
	order: 2;
	width: 100%;
	max-width: 64rem;
}
.hero-shot {
	width: 100%;
	height: auto;
	border-radius: 12px;
	box-shadow: 0 12px 48px rgba(0, 0, 0, 0.25);
}
.hero .sl-flex {
	align-items: center;
}
.hero .actions {
	justify-content: center;
}
.shot-grid {
	display: grid;
	grid-template-columns: repeat(2, minmax(0, 1fr));
	gap: 1.5rem;
}
.shot-grid figure {
	margin: 0;
}
.shot-grid a.shot {
	margin: 0 0 0.5rem !important;
}
.shot-grid figcaption {
	color: var(--sl-color-gray-2);
	font-size: var(--sl-text-sm);
}
@media (max-width: 50rem) {
	.shot-grid {
		grid-template-columns: minmax(0, 1fr);
	}
}

/* The home page's footer: the license, the MacPip badge and the copyright. */
.home-footer {
	margin-top: 4rem;
	padding-top: 1.5rem;
	border-top: 1px solid var(--sl-color-hairline);
	text-align: center;
	color: var(--sl-color-gray-3);
	font-size: var(--sl-text-sm);
}
.home-footer img {
	display: inline-block;
}
```

- [ ] **Step 9: Build**

Run: `(cd docs && npm run build)`
Expected: ends with `17 page(s) built` and `[build] Complete!`, after
`All internal links are valid.` Two warnings are Starlight's own and
harmless: the collection "i18n" does not exist, and `Entry docs → 404 was
not found` (Starlight draws its own 404 page).

Run: `grep -o '<title>[^<]*</title>' docs/dist/index.html docs/dist/agents/index.html`
Expected: `<title>Tabletist</title>` and `<title>Agents | Tabletist</title>`.

Run: `grep -c '#: src/ui/settings/mod.rs' docs/dist/translating/index.html`
Expected: `1` (the `.po` example keeps its first line as code).

### Task 3: The Markdown copies, llms.txt and the sitemap

**Files:**
- Create: `docs/src/lib/markdown.ts`, `docs/src/pages/[...slug].md.ts`, `docs/src/pages/llms.txt.ts`, `docs/src/pages/llms-full.txt.ts`, `docs/src/pages/sitemap.xml.ts`, `docs/public/robots.txt`

- [ ] **Step 1: See that they are missing**

Run: `ls docs/dist/llms.txt docs/dist/llms-full.txt docs/dist/browsing-data.md docs/dist/sitemap.xml docs/dist/robots.txt`
Expected: `No such file or directory` for each.

- [ ] **Step 2: Write `docs/src/lib/markdown.ts`**

```ts
// The pages as Markdown, for the .md copies, llms.txt and llms-full.txt.

import { getCollection, type CollectionEntry } from 'astro:content';
import { sidebar } from '../sidebar.mjs';

export type Page = CollectionEntry<'docs'>;

export const SITE = 'https://igor.works/tabletist';

export const LLMS_DESCRIPTION =
	'Documentation for a native database client for PostgreSQL, MySQL, MariaDB, SQLite and BigQuery, and for CSV, Parquet, JSON and Excel files, that runs on Linux, macOS and Windows.';

/** The home page, then each sidebar group's pages in the sidebar's order. */
export async function pagesInOrder(): Promise<{ home: Page; groups: { label: string; pages: Page[] }[] }> {
	const pages = new Map((await getCollection('docs')).map((page) => [page.id, page]));
	const get = (id: string) => {
		const page = pages.get(id);
		if (!page) throw new Error(`markdown: no page ${id} in src/content/docs`);
		return page;
	};
	return {
		home: get('index'),
		groups: sidebar.map(({ label, items }) => ({ label, pages: items.map(get) })),
	};
}

/** The page's URL on the site. */
export function url(page: Page): string {
	return page.id === 'index' ? `${SITE}/` : `${SITE}/${page.id}/`;
}

/**
 * The page's own text. The home page's MDX parts (its imports, the feature
 * cards and the footer) are left out, as the Jekyll site's copy had none.
 */
export function body(page: Page): string {
	return (page.body ?? '')
		.replace(/\r\n/g, '\n')
		.replace(/^import .*\n/gm, '')
		.replace(/^<CardGrid>\n[\s\S]*?^<\/CardGrid>\n/m, '')
		.replace(/^<footer class="home-footer">\n[\s\S]*?^<\/footer>\n?/m, '')
		.trim();
}

/** The page as one Markdown document, under its title. */
export function markdown(page: Page): string {
	return `# ${page.data.title}\n\n${body(page)}\n`;
}
```

- [ ] **Step 3: Write `docs/src/pages/[...slug].md.ts`**

```ts
// Each page's Markdown at its name plus .md (/browsing-data.md, and /index.md
// for the home page), as the Jekyll site served them. Tools that read the
// docs fetch these, so the URLs stay.

import type { APIRoute, GetStaticPaths } from 'astro';
import { getCollection } from 'astro:content';
import { markdown, type Page } from '../lib/markdown';

export const getStaticPaths = (async () => {
	const pages = await getCollection('docs');
	return pages.map((page) => ({ params: { slug: page.id }, props: { page } }));
}) satisfies GetStaticPaths;

export const GET: APIRoute<{ page: Page }> = ({ props }) =>
	new Response(markdown(props.page), {
		headers: { 'Content-Type': 'text/markdown; charset=utf-8' },
	});
```

- [ ] **Step 4: Write `docs/src/pages/llms.txt.ts`**

```ts
// llms.txt: what the site covers and a link to each page, for language models.

import type { APIRoute } from 'astro';
import { LLMS_DESCRIPTION, SITE, pagesInOrder, url, type Page } from '../lib/markdown';

const item = (page: Page) => {
	if (!page.data.description) throw new Error(`llms.txt: ${page.id} has no description in its front matter`);
	return `- [${page.data.title}](${url(page)}): ${page.data.description}`;
};

export const GET: APIRoute = async () => {
	const { home, groups } = await pagesInOrder();
	const text = [
		'# Tabletist',
		`> ${LLMS_DESCRIPTION}`,
		'Covers installation, speed and security, connections, browsing and editing data, the SQL editor, agents, keyboard shortcuts, and settings. Source is on [GitHub](https://github.com/igor-alexandrov/tabletist).',
		'## Full Documentation',
		`- [Complete documentation](${SITE}/llms-full.txt): All canonical pages in one Markdown document.`,
		'## Overview',
		item(home),
		...groups.map(({ label, pages }) => [`## ${label}`, pages.map(item).join('\n')].join('\n\n')),
	].join('\n\n');
	return new Response(`${text}\n`, { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
};
```

- [ ] **Step 5: Write `docs/src/pages/llms-full.txt.ts`**

```ts
// llms-full.txt: every page in one Markdown document, in the sidebar's order.

import type { APIRoute } from 'astro';
import { LLMS_DESCRIPTION, body, pagesInOrder, url, type Page } from '../lib/markdown';

const section = (page: Page) => `# ${page.data.title}\n\nCanonical URL: ${url(page)}\n\n${body(page)}`;

export const GET: APIRoute = async () => {
	const { home, groups } = await pagesInOrder();
	const pages = [home, ...groups.flatMap(({ pages }) => pages)];
	const text = [`# Tabletist: Full Documentation\n\n> ${LLMS_DESCRIPTION}`, ...pages.map(section)].join(
		'\n\n---\n\n',
	);
	return new Response(`${text}\n`, { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
};
```

- [ ] **Step 6: Write `docs/src/pages/sitemap.xml.ts`**

```ts
// sitemap.xml, where robots.txt and search consoles found the Jekyll site's
// sitemap: a sitemap index naming the one Astro writes (sitemap-0.xml).

import type { APIRoute } from 'astro';

export const GET: APIRoute = () =>
	new Response(
		[
			'<?xml version="1.0" encoding="UTF-8"?>',
			'<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">',
			'<sitemap><loc>https://igor.works/tabletist/sitemap-0.xml</loc></sitemap>',
			'</sitemapindex>',
			'',
		].join('\n'),
		{ headers: { 'Content-Type': 'application/xml; charset=utf-8' } },
	);
```

- [ ] **Step 7: Write `docs/public/robots.txt`** (the Jekyll site's, unchanged)

```text
User-agent: *
Allow: /
Disallow: /*.md$

Sitemap: https://igor.works/tabletist/sitemap.xml
```

- [ ] **Step 8: Build and compare with the live site**

Run: `(cd docs && npm run build) && diff <(curl -s https://igor.works/tabletist/llms.txt) docs/dist/llms.txt && diff <(curl -s https://igor.works/tabletist/robots.txt) docs/dist/robots.txt && echo same`
Expected: `same`.

Run: `diff <(curl -s https://igor.works/tabletist/browsing-data.md) docs/dist/browsing-data.md`
Expected: only the two kinds of change listed under departure 7: `&#39;`
written as `'` in one alt text (`31,32c31`) and the blank line after each
screenshot (`75d73`, `118d115` and so on).

### Task 4: The check

**Files:**
- Create: `docs/scripts/check.mjs`

- [ ] **Step 1: Write `docs/scripts/check.mjs`**

```js
// Checks the built site in dist/ (npm run check builds it first). The build
// itself fails on a link to a missing page or heading (starlight-links-
// validator); this checks what that does not see.

import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const failures = [];
const fail = (message) => failures.push(message);

// Written with / on every system, so the names compare alike on Windows.
const files = readdirSync(dist, { recursive: true }).map((file) => String(file).replaceAll('\\', '/'));
const pages = files.filter((file) => file.endsWith('.html')).sort();
if (pages.length === 0) fail('no pages in dist/');

// Every page loads Simple Analytics once in its head, and counts a visit
// without JavaScript once in its body.
const SCRIPT = '<script async defer src="https://scripts.simpleanalyticscdn.com/latest.js">';
const IMAGE = '<noscript><img src="https://queue.simpleanalyticscdn.com/noscript.gif"';
const count = (text, part) => text.split(part).length - 1;

for (const page of pages) {
	const html = readFileSync(join(dist, page), 'utf8');
	const [head, rest] = html.split('</head>');
	if (count(html, SCRIPT) !== 1 || count(head, SCRIPT) !== 1) {
		fail(`${page}: the Simple Analytics script is not in its head exactly once`);
	}
	if (count(html, IMAGE) !== 1 || count(rest ?? '', IMAGE) !== 1) {
		fail(`${page}: the Simple Analytics image is not in its body exactly once`);
	}

	// The site is served under /tabletist: every link and picture there,
	// written by hand in a page (the screenshots) or by Starlight, is a file.
	for (const [, path] of html.matchAll(/(?:href|src)="\/tabletist\/([^"#?]*)/g)) {
		const file = decodeURI(path);
		if (!existsSync(join(dist, file)) && !existsSync(join(dist, file, 'index.html'))) {
			fail(`${page}: /tabletist/${path} is not in the site`);
		}
	}
	// Every picture says what it shows (html-proofer checked this before).
	for (const [image] of html.matchAll(/<img\b[^>]*>/g)) {
		if (!/\salt="/.test(image)) fail(`${page}: a picture without alt text: ${image.slice(0, 100)}`);
	}
	// A link that leaves /tabletist would be a broken page on igor.works.
	for (const [, path] of html.matchAll(/(?:href|src)="(\/(?!tabletist\/|\/)[^"]*)/g)) {
		fail(`${page}: ${path} is not under /tabletist`);
	}
}

// What the Jekyll site served at these URLs stays.
for (const file of ['llms.txt', 'llms-full.txt', 'robots.txt', 'sitemap.xml', 'sitemap-0.xml', 'index.md', '404.html']) {
	if (!existsSync(join(dist, file))) fail(`${file} is not in the site`);
}
for (const page of pages.filter((file) => file.endsWith('/index.html'))) {
	const markdown = `${page.slice(0, -'/index.html'.length)}.md`;
	if (!existsSync(join(dist, markdown))) fail(`${markdown} is not in the site`);
}

// docs/ also holds the project's specs and plans. They are not the website.
if (files.some((file) => file.startsWith('superpowers'))) fail('docs/superpowers was published');

if (failures.length > 0) {
	for (const failure of failures) console.error(`check: ${failure}`);
	process.exit(1);
}
console.log(`check: ${pages.length} pages`);
```

- [ ] **Step 2: See it fail on a broken site**

Run:

```bash
(cd docs && mv dist/assets/images/macos-filter.webp dist/macos-filter.webp.bak && sed -i 's#<noscript><img src="https://queue.simpleanalyticscdn.com/noscript.gif"#<noscript><img src="https://x.invalid/n.gif"#' dist/agents/index.html && mv dist/llms.txt dist/llms.txt.bak && node scripts/check.mjs; echo "exit $?")
```

Expected:

```text
check: agents/index.html: the Simple Analytics image is not in its body exactly once
check: browsing-data/index.html: /tabletist/assets/images/macos-filter.webp is not in the site
check: browsing-data/index.html: /tabletist/assets/images/macos-filter.webp is not in the site
check: llms.txt is not in the site
exit 1
```

- [ ] **Step 3: See it pass on a fresh build**

Run: `(cd docs && npm run check)`
Expected: the build as in Task 2, then `check: 17 pages`. The build
writes `dist/` anew, so the `.bak` files are gone.

### Task 5: Jekyll out, the workflows and the Rust test

**Files:**
- Delete: `docs/_config.yml`, `docs/Gemfile`, `docs/Gemfile.lock`, `docs/_data/`, `docs/_includes/`, `docs/_plugins/`, `docs/bin/`
- Modify: `.github/workflows/docs.yml`, `.github/workflows/claude-review.yml`, `crates/tabletist-core/src/connections/file.rs:1613-1614`

- [ ] **Step 1: Take out Jekyll's files**

Run: `git rm -rq docs/_config.yml docs/Gemfile docs/Gemfile.lock docs/_data docs/_includes docs/_plugins docs/bin && rm -rf docs/_site docs/.jekyll-cache docs/.bundle docs/vendor`

The test that reads the settings page has failed since Task 2 moved it:

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --locked -p tabletist-core --lib the_websites_example_is_read_and_written_as_it_shows`
Expected: a compile error, `couldn't read .../docs/_reference/settings-and-files.md`.

- [ ] **Step 2: Point it at the page's new place**

````diff
diff --git a/crates/tabletist-core/src/connections/file.rs b/crates/tabletist-core/src/connections/file.rs
index a139a5ad..b0f6e713 100644
--- a/crates/tabletist-core/src/connections/file.rs
+++ b/crates/tabletist-core/src/connections/file.rs
@@ -1610,8 +1610,8 @@ masked       = ["orders.email", "\"odd.schema\".orders.phone"]
     #[test]
     fn the_websites_example_is_read_and_written_as_it_shows() {
         // Windows checks the page out with CRLF line ends.
-        let page =
-            include_str!("../../../../docs/_reference/settings-and-files.md").replace("\r\n", "\n");
+        let page = include_str!("../../../../docs/src/content/docs/settings-and-files.md")
+            .replace("\r\n", "\n");
         let (_, section) = page.split_once("## The connections file").unwrap();
         let (_, block) = section.split_once("```toml\n").unwrap();
         let (example, _) = block.split_once("```").unwrap();
````

Run the same test.
Expected: `test result: ok. 1 passed`.

Run: `~/.cargo/bin/cargo fmt --all --check`
Expected: no output, exit 0 (CI runs it; the longer path no longer fits
on one line).

- [ ] **Step 3: Build the site with Node in the Docs workflow**

```diff
diff --git a/.github/workflows/docs.yml b/.github/workflows/docs.yml
index 1016d821..42dd49c1 100644
--- a/.github/workflows/docs.yml
+++ b/.github/workflows/docs.yml
@@ -34,18 +34,21 @@ jobs:
     timeout-minutes: 10
     steps:
       - uses: actions/checkout@v4
-      - uses: ruby/setup-ruby@v1
+      - uses: actions/setup-node@v4
         with:
-          ruby-version: "4.0"
-          bundler-cache: true
-          working-directory: docs
+          node-version: 24
+          cache: npm
+          cache-dependency-path: docs/package-lock.json
+      - name: Install the site's packages
+        working-directory: docs
+        run: npm ci
       - name: Build and check the site
         working-directory: docs
-        run: bin/check
+        run: npm run check
       - uses: actions/upload-pages-artifact@v5
         if: github.ref == 'refs/heads/main'
         with:
-          path: docs/_site
+          path: docs/dist
 
   deploy:
     if: github.ref == 'refs/heads/main'
```

- [ ] **Step 4: Leave the site's lock file out of the review's diff**

```diff
diff --git a/.github/workflows/claude-review.yml b/.github/workflows/claude-review.yml
index 06cbc435..c86138da 100644
--- a/.github/workflows/claude-review.yml
+++ b/.github/workflows/claude-review.yml
@@ -186,9 +186,10 @@ jobs:
             > .review/pr.json
           from=$(git -C pr-head merge-base "origin/$BASE" HEAD)
           git -C pr-head diff --no-ext-diff --no-textconv --stat=200 "$from" HEAD > .review/files.txt
-          # The lock file and the plans are long and are not what is reviewed.
+          # The lock files and the plans are long and are not what is reviewed.
           git -C pr-head diff --no-ext-diff --no-textconv "$from" HEAD \
-            -- . ':(exclude)Cargo.lock' ':(exclude)docs/superpowers' > .review/pr.diff
+            -- . ':(exclude)Cargo.lock' ':(exclude)docs/package-lock.json' \
+            ':(exclude)docs/superpowers' > .review/pr.diff
           # What earlier reviews already said on the lines, so it is not said twice.
           gh api --paginate "repos/$GH_REPO/pulls/$PR/comments" \
             --jq '.[] | select(.user.login == "github-actions[bot]") | {path, line, body}' \
```

- [ ] **Step 5: Check from a clean install, as the workflow does**

Run: `(cd docs && rm -rf node_modules dist .astro public/assets/images && npm ci && npm run check)`
Expected: `check: 17 pages`.

Run: `git status --short`
Expected: no `node_modules`, `dist`, `.astro` or `public/assets/images`
(ignored), and nothing left under `docs/_guide` or `docs/_reference`.

- [ ] **Step 6: Commit**

```bash
git add .gitignore .github/workflows/docs.yml .github/workflows/claude-review.yml crates/tabletist-core/src/connections/file.rs docs
git commit -m "Build the website with Starlight"
```

### Task 6: AGENTS.md

**Files:**
- Modify: `AGENTS.md` (the Website section)

- [ ] **Step 1: Describe the new site**

```diff
diff --git a/AGENTS.md b/AGENTS.md
index cf8e21a4..4d109bf6 100644
--- a/AGENTS.md
+++ b/AGENTS.md
@@ -180,31 +180,43 @@ requires an approval, take the review step out of the workflow.
 
 ## Website
 
-The website is a Jekyll site in `docs/`, on jekyll-vitepress-theme. `docs.yml`
-builds and checks it on a pull request that touches it, and publishes it to
-GitHub Pages from `main`. `docs/superpowers/` is not part of the site:
-`docs/_config.yml` excludes it.
+The website is an Astro site in `docs/`, on Starlight. `docs.yml` builds and
+checks it on a pull request that touches it, and publishes it to GitHub Pages
+from `main`. `docs/superpowers/` is not part of the site: only
+`docs/src/` and `docs/public/` are. It needs Node 22.23.4 or later (CI
+uses 24).
 
-    cd docs && bundle install
-    bin/check                                 # build and check, as docs.yml does
-    bundle exec jekyll serve --livereload     # http://localhost:4000/tabletist/
+    cd docs && npm ci
+    npm run check        # build and check, as docs.yml does
+    npm run dev          # http://localhost:4321/tabletist/
 
 - Update the pages when user-visible behaviour, settings, files or keys
-  change. The keys are `BINDINGS` in `crates/tabletist-core/src/keymap.rs`:
-  `_reference/keyboard-shortcuts.md` follows its macOS column, written for
-  macOS and Windows together, `_guide/macos.md` writes that column with
-  Cmd, and `_guide/omarchy.md` writes the Omarchy column, the keys of its
-  dialogs too. `_reference/settings-and-files.md` follows
+  change. The pages are `docs/src/content/docs/<name>.md`, served at
+  `/tabletist/<name>/`; the home page is `index.mdx`, where every HTML
+  tag must be closed (`<img ... />`). Each page's front matter needs a
+  `title` and a `description`: `llms.txt` lists them, and the build fails
+  without one. The keys are `BINDINGS` in
+  `crates/tabletist-core/src/keymap.rs`: `keyboard-shortcuts.md` follows its
+  macOS column, written for macOS and Windows together, `macos.md` writes
+  that column with Cmd, and `omarchy.md` writes the Omarchy column, the keys
+  of its dialogs too. `settings-and-files.md` follows
   `crates/tabletist-core/src/settings.rs` and
-  `crates/tabletist-core/src/paths.rs`.
+  `crates/tabletist-core/src/paths.rs`, and a test reads its
+  connections file example.
 - The site is served under `/tabletist`. Link to a page with
-  `{% link _guide/name.md %}` and to a file with the `relative_url` filter,
-  never with a bare `/path/`.
-- The icon and the screenshots stay in `assets/`: `docs/_plugins/repo_assets.rb`
-  publishes the icon and every picture in `assets/screenshots/`. Do not copy
-  them into `docs/`. A page shows one with `{% include shot.html %}`. The
-  site's are lossless WebP, rendered from the scenes of `src/shots.rs` (the
-  Bookshop data, never a real project's).
+  `/tabletist/name/`, never with a bare `/name/`; the build fails on a link
+  to a page or heading that does not exist. A heading's text is its anchor,
+  and the README and the app link to some (`/download/#install-it-the-release-archive`),
+  so renaming one breaks those links. A new page goes into the sidebar in
+  `docs/src/sidebar.mjs`; `llms.txt` and `llms-full.txt` list only the
+  pages there.
+- The icon and the screenshots stay in `assets/`: `docs/scripts/repo-assets.mjs`
+  copies the icon and every picture in `assets/screenshots/` into the site
+  at build time. Do not copy them into `docs/`. A page shows one as
+  `<a class="shot" href="/tabletist/assets/images/name.webp"><img src="/tabletist/assets/images/name.webp" alt="..." width="2560" height="1600" loading="lazy"></a>`,
+  with the picture's size if it is not 2560 by 1600.
+  The site's are lossless WebP, rendered from the scenes of `src/shots.rs`
+  (the Bookshop data, never a real project's).
 - The pages name no version, so a release does not touch them.
 - The paths that start `docs.yml` are listed twice, as in `packaging.yml`.
   Change them together.
```

- [ ] **Step 2: Check no em dash came in**

Run: `git diff HEAD -- AGENTS.md | grep '^+' | LC_ALL=C.UTF-8 grep -cP '\x{2014}'`
Expected: `0`.

- [ ] **Step 3: Commit**

```bash
git add AGENTS.md
git commit -m "Describe the Starlight site in AGENTS.md"
```

### Task 7: The anchors, a look by eye, then the pull request

- [ ] **Step 1: Every heading anchor of the live site is still there**

Links from outside (the README, the app's Translating link, other sites)
point at headings, and Starlight makes heading ids its own way. Save as
`<scratchpad>/anchors.py`:

```python
"""anchors.py, run from docs/dist: every heading anchor of the live site is in the built site."""
import pathlib
import re
import urllib.request

PAGES = ["", "what-is-tabletist", "speed-and-security", "download", "getting-started", "browsing-data",
         "editing-data", "sql-editor", "agents", "omarchy", "macos", "connections", "keyboard-shortcuts",
         "settings-and-files", "build-from-source", "translating"]
missing = 0
for page in PAGES:
    old = urllib.request.urlopen(f"https://igor.works/tabletist/{page}/" if page else "https://igor.works/tabletist/").read().decode()
    new = pathlib.Path(f"{page}/index.html" if page else "index.html").read_text()
    gone = sorted(set(re.findall(r'<h[1-6][^>]*\bid="([^"]+)"', old)) - set(re.findall(r'\bid="([^"]+)"', new)))
    missing += len(gone)
    for anchor in gone:
        print(f"{page or '(home)'}#{anchor} is gone")
print("anchors missing:", missing)
```

Run: `(cd docs/dist && python3 -I <scratchpad>/anchors.py)`
Expected: `anchors missing: 0`.

- [ ] **Step 2: Serve the built site**

Run: `(cd docs && npx astro preview --background --port 4329 --host 127.0.0.1)`
Expected: `Preview server running at http://127.0.0.1:4329`. If that port
is taken Astro picks the next one and says so; use the address it prints.
`(cd docs && npx astro preview stop)` stops it.

- [ ] **Step 3: Look at it beside the live site**

Open the preview's `/tabletist/` and `https://igor.works/tabletist/` in
light and dark, and at phone width. Check: the home page's hero, cards,
the two screenshot sections and the footer with the MacPip badge; a long
page (`/browsing-data/`) with its screenshots and the "On this page" list;
the `.po` example on `/translating/`; search (Ctrl K) finds "foreign key";
"Edit page" opens `docs/src/content/docs/<name>.md` on GitHub (it 404s
until merged); `/tabletist/llms.txt`, `/tabletist/browsing-data.md`,
`/tabletist/sitemap.xml` and a missing page's 404. Screenshots of the app
or the site stay on this machine; none go into the PR.

- [ ] **Step 4: Push and open the pull request**

```bash
git push -u origin HEAD
gh pr create --base main --title "Build the website with Starlight" --body-file <scratchpad>/pr-body.md
```

Write `<scratchpad>/pr-body.md` first: what moved and why (the look), the
departures above as a list for the review, how it was checked (Tasks 4,
5 and 7), and that the plan is
`docs/superpowers/plans/2026-12-02-website-starlight.md`. The Docs
workflow builds and checks the site on the PR; it deploys only from
`main`.

---

## Run 2 (later, its own plan)

Bring back what the review wants of: the GitHub star count in the header
(override `SocialIcons`), a "Copy page" button (override `PageTitle`,
copying the page's `.md`), the JSON-LD (in `routeData.ts`), the big
"Tabletist" name on the home page, and the Download link in the header.
