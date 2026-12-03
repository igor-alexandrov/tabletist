// Keys as keycaps, as HTML (hast) nodes: one <kbd> per combination holding a
// <kbd> per key, as HTML writes a combination. Key tables (tables.mjs) and
// marked keys (directives.mjs) draw theirs here, for every look and for the
// reading with every look written out.

import { LOOKS, keyFor, macKeys, otherKeys } from './looks.mjs';
import { splitCode, splitKeys } from './keys.mjs';

export const element = (tagName, properties, children) => ({ type: 'element', tagName, properties, children });
export const text = (value) => ({ type: 'text', value });

/** <kbd><kbd>Ctrl</kbd>+<kbd>P</kbd></kbd>, keys as the page writes them. */
function writtenCaps(keys) {
	const children = keys.flatMap((key, index) => [...(index > 0 ? [text('+')] : []), element('kbd', {}, [text(key)])]);
	return element('kbd', {}, children);
}

/** A cap for each key as a look draws it: the Mac's side by side, the others joined by +. */
function lookCaps(look, keys) {
	if (look === 'mac') {
		const caps = macKeys(keys).map((key) =>
			key.symbol
				? element('kbd', { title: key.name }, [
						element('span', { ariaHidden: 'true' }, [text(key.symbol)]),
						element('span', { className: ['sr-only'] }, [text(key.name)]),
					])
				: element('kbd', {}, [text(key.key)]),
		);
		return element('kbd', { className: ['mac'] }, caps);
	}
	return writtenCaps(otherKeys(keys).map((key) => key.key));
}

/** Parts of keys.mjs as nodes, the keys drawn by `caps`. */
function partsToNodes(parts, caps) {
	return parts.map((part) =>
		part.keys ? caps(part.keys) : part.code !== undefined ? element('code', {}, [text(part.code)]) : text(part.text),
	);
}

/** A cell's or a key's text as nodes, with its keys as caps written as they are. */
export function writtenNodes(value) {
	return partsToNodes(splitKeys(value), writtenCaps);
}

/** A code span's text as nodes, its keys as caps written as they are. */
export function writtenCodeNodes(value) {
	return partsToNodes(splitCode(value), writtenCaps);
}

const BACKTICKED = /^`([^`]+)`$/;

/** A key's value as one look draws it: a combination, a vim sequence or a : command. */
export function lookNodes(look, value) {
	const code = BACKTICKED.exec(value);
	const caps = (keys) => lookCaps(look, keys);
	return code ? partsToNodes(splitCode(code[1]), caps) : partsToNodes(splitKeys(value), caps);
}

/**
 * Text with `code` spans in it as nodes: "Cmd/Ctrl+Alt+C (`gy` in the
 * Omarchy look)". In a key table (`caps`) its keys are caps, as the table's
 * other keys are.
 */
export function inlineNodes(value, caps = false) {
	return value
		.split(/(`[^`]+`)/)
		.filter((piece) => piece !== '')
		.flatMap((piece) => {
			const code = BACKTICKED.test(piece) ? piece.slice(1, -1) : undefined;
			if (caps) return code !== undefined ? writtenCodeNodes(code) : writtenNodes(piece);
			return [code !== undefined ? element('code', {}, [text(code)]) : text(piece)];
		});
}

/**
 * A key for every look that sees it: the reading with every look written out
 * (`written`, nodes) in a span for no look chosen, then a span per key the
 * looks draw. tabletist.css shows the one for the look chosen.
 */
export function lookKey(label, attributes, seen, written) {
	// Looks that draw the key alike share a span: the macOS look draws it
	// its own way even where its key is written as another look's.
	const groups = [];
	for (const look of LOOKS.filter((look) => seen.has(look))) {
		const nodes = lookNodes(look, keyFor(look, label, attributes));
		const drawn = JSON.stringify(nodes);
		const group = groups.find((group) => group.drawn === drawn);
		if (group) group.looks.push(look);
		else groups.push({ looks: [look], drawn, nodes });
	}
	const spans = groups.map(({ looks, nodes }) =>
		element('span', { className: ['look-variant'], dataLooks: looks.join(' '), dataPagefindIgnore: '' }, nodes),
	);
	return element('span', { className: ['look-key'] }, [element('span', { dataLooks: 'all' }, written), ...spans]);
}
