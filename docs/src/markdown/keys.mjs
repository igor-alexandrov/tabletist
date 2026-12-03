// Splits the text of a key table's cell into keys and words, so the keys can
// be drawn as keycaps. "Ctrl+Shift+C" is one combination of three keys;
// "to", "arrows" and "or click it" are words.

const NAMED = [
	'Cmd/Ctrl',
	'Cmd',
	'Ctrl',
	'Alt',
	'Option',
	'Shift',
	'Mod',
	'Super',
	'Enter',
	'Return',
	'Esc',
	'Tab',
	'Space',
	'Backspace',
	'Forward Delete',
	'Delete',
	'Home',
	'End',
	'Page Up',
	'Page Down',
	'PgUp',
	'PgDn',
	'Up',
	'Down',
	'Left',
	'Right',
	'F1[0-9]',
	'F[1-9]',
];

// A named key, or any one character that is not a space.
const KEY = `(?:${NAMED.join('|')}|\\S)`;
// A combination starts with a named key, a digit, a bracket or a question
// mark ("1 to 9", "[ and ]", "?"), never inside a word ("Right-click",
// "Shift-click") and never a letter on its own ("a row").
const START = `(?:${NAMED.join('|')}|[\\p{N}\\[\\]?])`;
const COMBO = new RegExp(`(?<![\\p{L}\\p{N}-])${START}(?:\\+${KEY})*(?![\\p{L}\\p{N}-])`, 'gu');

/**
 * The parts of a cell's plain text: `{ keys: ['Ctrl', 'P'] }` for a
 * combination, `{ text: ', ' }` for what sits between.
 */
export function splitKeys(text) {
	const parts = [];
	let last = 0;
	for (const match of text.matchAll(COMBO)) {
		if (match.index > last) parts.push({ text: text.slice(last, match.index) });
		parts.push({ keys: keysOf(match[0]) });
		last = match.index + match[0].length;
	}
	if (last < text.length) parts.push({ text: text.slice(last) });
	return parts;
}

// Smart punctuation curls the quote keys before the cell gets here.
const STRAIGHT = { '\u2018': "'", '\u2019': "'", '\u201C': '"', '\u201D': '"' };
const straighten = (key) => key.replace(/[\u2018\u2019\u201C\u201D]/g, (mark) => STRAIGHT[mark]);

/** "Ctrl++" is Ctrl and +, "Cmd+-" is Cmd and -. */
function keysOf(combo) {
	const keys = [];
	let rest = combo;
	while (rest.length > 0) {
		const plus = rest.indexOf('+', 1);
		if (plus === -1) {
			keys.push(rest);
			break;
		}
		keys.push(rest.slice(0, plus));
		rest = rest.slice(plus + 1);
	}
	return keys.map(straighten);
}

/**
 * The parts of a code span in a key cell. A command (`:w`) stays code. Any
 * other span is keys: a combination (`Ctrl+P`) as its keys, and a vim
 * sequence (`gg`, `]e`) as one key each, split at spaces (`j` `k`).
 */
export function splitCode(text) {
	if (text.startsWith(':')) return [{ code: text }];
	const parts = [];
	for (const [index, word] of text.split(' ').entries()) {
		if (index > 0) parts.push({ text: ' ' });
		const combo = splitKeys(word);
		if (combo.length === 1 && combo[0].keys && combo[0].keys.length > 1) parts.push(combo[0]);
		else parts.push({ keys: [word] });
	}
	return parts;
}
