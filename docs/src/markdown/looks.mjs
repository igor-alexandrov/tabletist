// The four looks a page can be read in, and how a marked key reads in each:
// macOS, Windows, Linux's classic look (linux) and the Omarchy look.
//
// A page marks a key as :key[Mod+Alt+C]{omarchy="`gy`"}: the label is the
// key in every look, Mod standing for Cmd in the macOS look and Ctrl in the
// others, and mac, win or omarchy give a look a key of its own. Linux's
// classic look binds the Windows look's keys (the app's Layout::Windows), so
// it reads win's and has no value of its own. A value in backticks is a vim
// sequence or a : command. A passage is :look[...]{omarchy} or a
// :::look{mac win linux} block, shown in the looks it names; it names all to
// be part of the reading with every look written out too (no JavaScript, the
// .md copies): :look[In the Omarchy look `v` selects.]{omarchy all}.

export const LOOKS = ['mac', 'win', 'linux', 'omarchy'];
const NAMES = [...LOOKS, 'all'];
// The looks a :key can give a key of their own.
const KEY_LOOKS = ['mac', 'win', 'omarchy'];

/** The looks a passage's attributes name, or an error for a name not known. */
export function looksOf(attributes) {
	const names = Object.keys(attributes ?? {});
	const unknown = names.filter((name) => !NAMES.includes(name));
	if (unknown.length > 0) throw new Error(`:look names ${unknown.join(', ')}, not one of ${NAMES.join(', ')}`);
	if (names.length === 0) throw new Error(':look names no look');
	return names;
}

/** The looks that see what sits inside passages naming these looks, outermost first. */
export function seenThrough(passages) {
	let seen = new Set(LOOKS);
	for (const names of passages) seen = new Set([...seen].filter((look) => names.includes(look)));
	// What only the reading with every look written out shows, no look sees.
	return seen;
}

/**
 * The looks of a table row whose first cell is made of passages alone, which
 * the row then is for: what they name together, in order. `passageLooks`
 * gives a node's names, or undefined for anything but a passage.
 */
export function rowLooks(cellChildren, passageLooks) {
	const parts = cellChildren.filter((child) => !(child.type === 'text' && !child.value.trim()));
	const names = parts.map(passageLooks);
	if (names.length === 0 || names.some((looks) => looks === undefined)) return undefined;
	const named = new Set(names.flat());
	return NAMES.filter((name) => named.has(name));
}

// Mod as a word of its own: before a +, a comma, a space or the end, never
// inside a word ("Modal").
const MOD = /(?<![\p{L}\p{N}])Mod(?![\p{L}\p{N}])/gu;

/** One look's key: its own value (Windows' for Linux's classic look), or the label with Mod as Cmd or Ctrl. */
export function keyFor(look, label, attributes = {}) {
	const own = attributes[look === 'linux' ? 'win' : look];
	if (own !== undefined && own !== '') return own;
	return label.replace(MOD, look === 'mac' ? 'Cmd' : 'Ctrl');
}

const hasMod = (label) => new RegExp(MOD.source, 'u').test(label);

/**
 * Fails when the Omarchy look sees a key with Mod and the key gives it none
 * of its own: its Mod is not Ctrl often enough to take it for one.
 */
export function checkKey(label, attributes, seen) {
	if (label.trim() === '') throw new Error(':key[] has no key');
	const unknown = Object.keys(attributes ?? {}).filter((name) => !KEY_LOOKS.includes(name));
	if (unknown.length > 0) throw new Error(`:key[${label}] names ${unknown.join(', ')}, not one of ${KEY_LOOKS.join(', ')}`);
	if (seen.has('omarchy') && hasMod(label) && !attributes?.omarchy) {
		throw new Error(`:key[${label}] has Mod and no omarchy value, and the Omarchy look sees it`);
	}
}

/**
 * The looks a key is written for in the reading with every look written out:
 * those that see it, or every look for a key only that reading sees (in an
 * {all} passage), so that it reads as it would anywhere else.
 */
export const writtenFor = (seen) => (seen.size > 0 ? seen : new Set(LOOKS));

/**
 * The key as the reading with every look written out says it, for the looks
 * that see it: "Cmd/Ctrl+Alt+C (`gy` in the Omarchy look)". Where the
 * Omarchy look's key is Windows', "Cmd/Ctrl" already says it, and two
 * systems' keys end "on Windows and in the Omarchy look".
 */
export function writtenKey(label, attributes = {}, seen = new Set(LOOKS)) {
	const mac = keyFor('mac', label, attributes);
	const win = keyFor('win', label, attributes);
	const omarchy = keyFor('omarchy', label, attributes);
	// Linux's classic look has Windows' keys, which "Ctrl" and "on Windows" already say.
	const seesWin = seen.has('win') || seen.has('linux');
	const both = seen.has('mac') && seesWin;
	const asWindows = both && seen.has('omarchy') && omarchy === win;
	let main;
	if (both) {
		if (mac === win) main = mac;
		else if (hasMod(label) && !attributes.mac && !attributes.win) main = label.replace(MOD, 'Cmd/Ctrl');
		else main = `${mac} on macOS, ${win} on Windows${asWindows ? ' and in the Omarchy look' : ''}`;
	} else if (seen.has('mac')) main = mac;
	else if (seesWin) main = win;
	if (!seen.has('omarchy')) return main ?? label;
	if (main === undefined) return omarchy;
	return omarchy === main || asWindows ? main : `${main} (${omarchy} in the Omarchy look)`;
}

// The macOS look draws modifiers as the symbols its menus use, in their
// order, and names a few keys as a Mac keyboard does.
const MAC_MODIFIERS = [
	{ names: ['Ctrl'], symbol: '⌃', name: 'Control' },
	{ names: ['Alt', 'Option'], symbol: '⌥', name: 'Option' },
	{ names: ['Shift'], symbol: '⇧', name: 'Shift' },
	{ names: ['Cmd', 'Cmd/Ctrl', 'Mod'], symbol: '⌘', name: 'Command' },
];
const MAC_NAMES = { Enter: 'Return', Backspace: 'Delete', Delete: 'Forward Delete' };

/**
 * One combination's keys as the macOS look draws them:
 * [{ symbol: '⇧', name: 'Shift' }, { symbol: '⌘', name: 'Command' }, { key: 'C' }].
 */
export function macKeys(keys) {
	const modifiers = MAC_MODIFIERS.filter((modifier) => keys.some((key) => modifier.names.includes(key)));
	const rest = keys.filter((key) => !MAC_MODIFIERS.some((modifier) => modifier.names.includes(key)));
	return [
		...modifiers.map(({ symbol, name }) => ({ symbol, name })),
		...rest.map((key) => ({ key: MAC_NAMES[key] ?? key })),
	];
}

/** One combination's keys as the Windows, Linux classic and Omarchy looks draw them. */
export function otherKeys(keys) {
	return keys.map((key) => ({ key: key === 'Cmd/Ctrl' || key === 'Mod' ? 'Ctrl' : key }));
}
