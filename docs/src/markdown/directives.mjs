// The look markers of a page (looks.mjs says what they mean) as HTML:
//
// - :key[Mod+I]{omarchy="Enter"} is a span holding the key as the reading
//   with every look written out says it, then a span per key the looks
//   draw, as keycaps (caps.mjs);
// - :look[...]{omarchy all} is a span, and :::look{mac win} a div, marked
//   with the looks they are for;
// - a table row whose first cell, or a list item whose one paragraph, is
//   made of :look passages alone is a passage itself, for what they name
//   together (tables.mjs marks the row, this plugin the list item).
//
// tabletist.css shows what names the look chosen (LookSwitch.astro), and
// what names all while none is. A key with Mod that the Omarchy look
// sees and gives no key of its own, or a look not known, fails the build.

import { inlineNodes, lookKey } from './caps.mjs';
import { checkKey, looksOf, rowLooks, seenThrough, writtenFor, writtenKey } from './looks.mjs';

const isLook = (node) => (node.type === 'textDirective' || node.type === 'containerDirective') && node.name === 'look';

/**
 * The looks a table row or a list item is for, when its first cell, or its
 * one paragraph, is made of passages alone; undefined for any other node.
 */
export function looksOfBlock(node) {
	let content;
	if (node.type === 'tableRow') content = node.children?.[0]?.children;
	else if (node.type === 'listItem' && node.children?.length === 1 && node.children[0].type === 'paragraph') content = node.children[0].children;
	if (!content) return undefined;
	return rowLooks(content, (child) => (child.type === 'textDirective' && child.name === 'look' ? looksOf(child.attributes) : undefined));
}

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

/** The looks of each passage a node sits in, a row for some looks too, outermost first. */
function passagesAround(node, ctx) {
	const passages = [];
	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) {
		if (isLook(parent)) passages.unshift(looksOf(parent.attributes));
		const block = looksOfBlock(parent);
		if (block) passages.unshift(block);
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
		listItem(node, ctx) {
			let looks;
			try {
				looks = looksOfBlock(node);
			} catch (error) {
				fail(error);
			}
			if (looks) ctx.setProperty(node, 'data', { ...node.data, hProperties: { ...node.data?.hProperties, dataLooks: looks.join(' ') } });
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
