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
