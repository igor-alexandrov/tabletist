// A page's Markdown with every look written out, for the .md copies,
// llms.txt and llms-full.txt: each :key as writtenKey says it, each :look
// passage that names all as its own words, the marker gone, and the other
// passages left out. The page itself shows the same words while no look is
// chosen (directives.mjs).

import { markdownToMdast } from 'satteri';
import { checkKey, looksOf, seenThrough, writtenFor, writtenKey } from './looks.mjs';

const FEATURES = { directive: true, gfm: true };
const isLook = (node) => (node.type === 'textDirective' || node.type === 'containerDirective') && node.name === 'look';
const isKey = (node) => node.type === 'textDirective' && node.name === 'key';
const textOf = (node) => (node.value !== undefined ? node.value : (node.children ?? []).map(textOf).join(''));

/** The directives at the top of a node's subtree, the ones not inside another. */
function outermost(node) {
	return (node.children ?? []).flatMap((child) => {
		if (isLook(child) || isKey(child)) {
			if (node.type === 'heading') throw new Error(`:${child.name} in a heading`);
			return [child];
		}
		return outermost(child);
	});
}

/**
 * The source between `from` and `to` with each marker in `nodes` written out.
 * It checks each key as directives.mjs does: an error there is logged and
 * leaves the page empty, while one here, in the .md copies' route, fails the
 * build.
 */
function rewrite(source, from, to, nodes, passages) {
	let result = '';
	let at = from;
	for (const node of nodes) {
		const start = node.position.start.offset;
		const end = node.position.end.offset;
		result += source.slice(at, start);
		if (isKey(node)) {
			const looks = writtenFor(seenThrough(passages));
			checkKey(textOf(node), node.attributes ?? {}, looks);
			result += writtenKey(textOf(node), node.attributes ?? {}, looks);
		} else {
			const inner = node.children ?? [];
			const names = looksOf(node.attributes);
			// A passage that does not name all is for a look chosen, not for this reading.
			if (inner.length > 0 && names.includes('all')) {
				const looks = [...passages, names];
				const innerFrom = inner[0].position.start.offset;
				const innerTo = inner[inner.length - 1].position.end.offset;
				result += rewrite(source, innerFrom, innerTo, outermost(node), looks);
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
