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
