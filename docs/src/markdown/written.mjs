// A page's Markdown with every look written out, for the .md copies,
// llms.txt and llms-full.txt: each :key as writtenKey says it, each :look
// passage that names all as its own words, the marker gone, and the other
// passages left out. The page itself shows the same words while no look is
// chosen (directives.mjs).

import { markdownToMdast } from 'satteri';
import { looksOfBlock } from './directives.mjs';
import { checkKey, looksOf, seenThrough, writtenFor, writtenKey } from './looks.mjs';

const FEATURES = { directive: true, gfm: true };
const isLook = (node) => (node.type === 'textDirective' || node.type === 'containerDirective') && node.name === 'look';
const isKey = (node) => node.type === 'textDirective' && node.name === 'key';
const textOf = (node) => (node.value !== undefined ? node.value : (node.children ?? []).map(textOf).join(''));

/**
 * The directives at the top of a node's subtree, the ones not inside
 * another, each with the looks of the rows and list items for some looks it
 * sits in.
 */
function outermost(node, rows = []) {
	return (node.children ?? []).flatMap((child) => {
		if (isLook(child) || isKey(child)) {
			if (node.type === 'heading') throw new Error(`:${child.name} in a heading`);
			return [{ node: child, rows }];
		}
		const block = looksOfBlock(child);
		// A table's head is no row for some looks: the copy would lose it and keep its rule.
		if (block && node.type === 'table' && child === node.children[0]) throw new Error('a table head made of passages');
		// A row or a list item for looks chosen alone is left out, line and all.
		if (block && !block.includes('all')) return [{ node: child, rows: [...rows, block], drop: true }];
		return outermost(child, block ? [...rows, block] : rows);
	});
}

/**
 * The source between `from` and `to` with each marker in `nodes` written out.
 * It checks each key as directives.mjs does: an error there is logged and
 * leaves the page empty, while one here, in the .md copies' route, fails the
 * build.
 */
function rewrite(source, from, to, nodes, outer) {
	let result = '';
	let at = from;
	for (const { node, rows, drop } of nodes) {
		const passages = [...outer, ...rows];
		const start = node.position.start.offset;
		const end = node.position.end.offset;
		result += source.slice(at, start);
		if (drop) {
			// Its keys are checked as the look it is for sees them.
			rewrite(source, start, end, outermost(node, rows), outer);
			// A nested item takes its indent with it, so the next one keeps its level.
			result = result.replace(/(^|\n)[ \t]+$/, '$1');
			at = end;
			if (source.startsWith('\r\n', at)) at += 2;
			else if (source[at] === '\n') at += 1;
			continue;
		}
		if (isKey(node)) {
			const looks = writtenFor(seenThrough(passages));
			checkKey(textOf(node), node.attributes ?? {}, looks);
			result += writtenKey(textOf(node), node.attributes ?? {}, looks);
		} else {
			const inner = node.children ?? [];
			const names = looksOf(node.attributes);
			if (inner.length > 0) {
				const looks = [...passages, names];
				const innerFrom = inner[0].position.start.offset;
				const innerTo = inner[inner.length - 1].position.end.offset;
				const written = rewrite(source, innerFrom, innerTo, outermost(node), looks);
				// A passage that does not name all is for a look chosen, not for this
				// reading: its keys are checked, and its words left out.
				if (names.includes('all')) result += written;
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
