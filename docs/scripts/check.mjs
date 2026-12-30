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

	// Every local link and picture at the domain root,
	// written by hand in a page (the screenshots) or by Starlight, is a file.
	for (const [, path] of html.matchAll(/(?:href|src)="\/(?!\/)([^"#?]*)/g)) {
		const file = decodeURI(path);
		if (!existsSync(join(dist, file)) && !existsSync(join(dist, file, 'index.html'))) {
			fail(`${page}: /${path} is not in the site`);
		}
	}
	// Every picture says what it shows (html-proofer checked this before).
	for (const [image] of html.matchAll(/<img\b[^>]*>/g)) {
		if (!/\salt="/.test(image)) fail(`${page}: a picture without alt text: ${image.slice(0, 100)}`);
	}
	// Two elements with one id make a link to it land on the first: the
	// option rows' anchors (src/markdown/tables.mjs) sit beside the headings'.
	const ids = [...html.matchAll(/\sid="([^"]+)"/g)].map(([, id]) => id);
	for (const id of new Set(ids.filter((id, index) => ids.indexOf(id) !== index))) {
		fail(`${page}: two elements have the id ${id}`);
	}
	// A domain move must update both navigation and search metadata.
	if (html.includes('https://igor.works/tabletist') || /(?:href|src)="\/tabletist\//.test(html)) {
		fail(`${page}: obsolete site URL`);
	}
	const search = page === 'search/index.html'; // noindex, as 404.html is
	if (page !== '404.html' && !search) {
		const url = 'https://tabletist.com/' + page.replace(/index\.html$/, '');
		if (!head.includes(`rel="canonical" href="${url}"`)) fail(`${page}: wrong canonical URL`);
	}
}

// The build checks links to headings on Starlight's pages alone. The pages in
// src/pages link to those and to each other.
const html = new Map(pages.map((page) => [page, readFileSync(join(dist, page), 'utf8')]));
const anchors = new Map([...html].map(([page, text]) => [page, new Set([...text.matchAll(/\sid="([^"]+)"/g)].map(([, id]) => id))]));
for (const [page, text] of html) {
	for (const [, path, id] of text.matchAll(/<a\b[^>]*?\shref="([^"#?:]*)#([^"]+)"/g)) {
		const to = path === '' ? page : path === '/' ? 'index.html' : `${path.slice(1)}index.html`;
		if (anchors.has(to) && !anchors.get(to).has(decodeURIComponent(id))) fail(`${page}: ${path}#${id} is no heading or element`);
	}
	for (const [, picture] of text.matchAll(/\sdata-dark="\/([^"]+)"/g)) {
		if (!existsSync(join(dist, picture))) fail(`${page}: /${picture} is not in the site`);
	}
	if (count(text, '<h1') !== 1) fail(`${page}: not one h1`);
}
// Two pages with one title or description compete in a search.
for (const [what, find] of [['title', /<title>([^<]*)/], ['description', /<meta name="description" content="([^"]*)"/]]) {
	const seen = new Map();
	for (const [page, text] of html) {
		const words = text.match(find)?.[1];
		if (!words) fail(`${page}: no ${what}`);
		else if (seen.has(words)) fail(`${page}: the same ${what} as ${seen.get(words)}`);
		else seen.set(words, page);
	}
}
// src/middleware.ts leaves one side of what waits for a release.
const waits = ['today-only', 'next-only'].filter((name) => [...html.values()].some((text) => new RegExp(`\\sclass="[^"]*\\b${name}\\b`).test(text)));
if (waits.length > 1) fail('the text for before and for after the next release are both published');

// What the Jekyll site served at these URLs stays.
for (const file of ['llms.txt', 'llms-full.txt', 'robots.txt', 'sitemap.xml', 'sitemap-0.xml', 'index.md', '404.html']) {
	if (!existsSync(join(dist, file))) fail(`${file} is not in the site`);
}
// Each page of the docs has its Markdown beside it.
for (const name of readdirSync(join(dist, '..', 'src/content/docs'))) {
	if (!existsSync(join(dist, name))) fail(`${name} is not in the site`);
}

// Crawlers and Markdown readers should go directly to the new domain.
for (const file of ['robots.txt', 'sitemap.xml', 'sitemap-0.xml', 'llms.txt', 'llms-full.txt']) {
	const text = readFileSync(join(dist, file), 'utf8');
	if (!text.includes('https://tabletist.com/') || text.includes('https://igor.works/tabletist')) {
		fail(`${file}: incorrect site origin`);
	}
}

// A link to a heading of a page that was split goes on to the heading's new
// page (src/moved.json, src/components/MovedAnchors.astro). Each id there has
// left its old page, which carries the script, and is where the map says.
const idsOf = (page) => {
	const file = join(dist, page, 'index.html');
	if (!existsSync(file)) return null;
	return new Set([...readFileSync(file, 'utf8').matchAll(/\sid="([^"]+)"/g)].map(([, id]) => id));
};
const moved = JSON.parse(readFileSync(join(dist, '..', 'src', 'moved.json'), 'utf8'));
for (const [old, map] of Object.entries(moved)) {
	const still = idsOf(old);
	if (!still) {
		fail(`moved.json: ${old}/ is not in the site`);
		continue;
	}
	if (!readFileSync(join(dist, old, 'index.html'), 'utf8').includes('location.replace(')) {
		fail(`${old}/index.html: no script sends its moved headings on`);
	}
	for (const [id, to] of Object.entries(map)) {
		const [page, heading] = to.split('/#');
		const there = idsOf(page.replace(/\/$/, ''));
		if (still.has(id)) fail(`moved.json: ${old}/#${id} is still on ${old}/`);
		if (!there) fail(`moved.json: ${old}/#${id} goes to ${to}, which is not in the site`);
		else if (heading && !there.has(heading)) fail(`moved.json: ${old}/#${id} goes to ${to}, which has no such id`);
	}
}

// A look marker (src/markdown/directives.mjs) is HTML in a page and words in
// the Markdown copies (src/markdown/written.mjs). One left as it is was not
// read as one: a typo in its name, a table that swallowed a ::: line, or
// a label broken over two lines, which leaves its {omarchy=...} as text.
const MARKER = /:key\[|:look\[|:::look\b|\{(?:mac|win|linux|omarchy|all)\b/;
// A ::: a table swallowed shows as a cell (or a paragraph) of colons. The
// .md copies keep their asides' ::: lines, so only the pages are looked at.
// A cell has attributes (src/markdown/tables.mjs gives it role="cell").
const SWALLOWED = /<(?:td|p)\b[^>]*>:{3,}/;
for (const file of files.filter((file) => /\.(html|md|txt)$/.test(file))) {
	const text = readFileSync(join(dist, file), 'utf8');
	if (MARKER.test(text)) fail(`${file}: a :key or :look marker is left as it is`);
	if (file.endsWith('.html') && SWALLOWED.test(text)) fail(`${file}: a ::: line is a table's cell or a paragraph`);
}

// A Markdown plugin's error (src/markdown/) is logged, and the page built
// with nothing in it: every page has its text (Starlight's 404 page draws
// its own).
for (const page of pages.filter((file) => file !== '404.html')) {
	if (/<div class="sl-markdown-content">\s*<\/div>/.test(readFileSync(join(dist, page), 'utf8'))) {
		fail(`${page}: the page has no text; the build logged why`);
	}
}

// docs/ also holds the project's specs and plans. They are not the website.
if (files.some((file) => file.startsWith('superpowers'))) fail('docs/superpowers was published');

if (failures.length > 0) {
	for (const failure of failures) console.error(`check: ${failure}`);
	process.exit(1);
}
console.log(`check: ${pages.length} pages`);
