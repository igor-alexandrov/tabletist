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
