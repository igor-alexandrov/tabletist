import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkKey, keyFor, looksOf, macKeys, seenThrough, writtenFor, writtenKey } from './looks.mjs';

const only = (...looks) => new Set(looks);

test('Mod is Cmd in the macOS look and Ctrl in the others', () => {
	assert.equal(keyFor('mac', 'Mod+Alt+C'), 'Cmd+Alt+C');
	assert.equal(keyFor('win', 'Mod+Alt+C'), 'Ctrl+Alt+C');
	assert.equal(keyFor('omarchy', 'Mod+Alt+C'), 'Ctrl+Alt+C');
	assert.equal(keyFor('linux', 'Mod+Alt+C'), 'Ctrl+Alt+C');
	assert.equal(keyFor('mac', 'Mod'), 'Cmd');
	// So is a Mod alone before a comma or a word.
	assert.equal(keyFor('mac', 'Mod, Alt'), 'Cmd, Alt');
	assert.equal(keyFor('win', 'Mod or Alt'), 'Ctrl or Alt');
	// A word that holds Mod is not the key.
	assert.equal(keyFor('mac', 'Modal+X'), 'Modal+X');
});

test("a look's own key stands instead of the label", () => {
	assert.equal(keyFor('omarchy', 'Mod+Alt+C', { omarchy: '`gy`' }), '`gy`');
	assert.equal(keyFor('win', 'Ctrl+Cmd+1', { win: 'Alt+1' }), 'Alt+1');
	assert.equal(keyFor('mac', 'Ctrl+Cmd+1', { win: 'Alt+1' }), 'Ctrl+Cmd+1');
	// Linux's classic look binds the Windows look's keys.
	assert.equal(keyFor('linux', 'Ctrl+Cmd+1', { win: 'Alt+1' }), 'Alt+1');
});

test('the reading with every look written out', () => {
	assert.equal(writtenKey('Mod+Alt+C', { omarchy: '`gy`' }), 'Cmd/Ctrl+Alt+C (`gy` in the Omarchy look)');
	assert.equal(writtenKey('Mod+.', { omarchy: 'Ctrl+C' }), 'Cmd/Ctrl+. (Ctrl+C in the Omarchy look)');
	assert.equal(writtenKey('Esc'), 'Esc');
	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }), 'Ctrl+Cmd+1 on macOS, Alt+1 on Windows (Ctrl+Cmd+1 in the Omarchy look)');
	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }, only('mac', 'win')), 'Ctrl+Cmd+1 on macOS, Alt+1 on Windows');
	assert.equal(writtenKey('Mod+P', { omarchy: 'Ctrl+P' }), 'Cmd/Ctrl+P');
	assert.equal(writtenKey('Cmd+0', { win: 'Ctrl+0', omarchy: 'Ctrl+0' }), 'Cmd+0 on macOS, Ctrl+0 on Windows and in the Omarchy look');
	assert.equal(writtenKey('Mod+W', {}, only('mac', 'win')), 'Cmd/Ctrl+W');
	assert.equal(writtenKey('Mod+W', {}, only('mac')), 'Cmd+W');
	assert.equal(writtenKey('Mod+W', { omarchy: 'Ctrl+W' }, only('omarchy')), 'Ctrl+W');
	assert.equal(writtenKey('Ctrl+Space', {}, only('win', 'omarchy')), 'Ctrl+Space');
	// Linux's classic look reads as Windows: "Ctrl" and "on Windows" say its keys.
	assert.equal(writtenKey('Mod+W', {}, only('mac', 'win', 'linux')), 'Cmd/Ctrl+W');
	assert.equal(writtenKey('Mod+W', {}, only('linux')), 'Ctrl+W');
	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }, only('linux')), 'Alt+1');
	assert.equal(writtenKey('Ctrl+Cmd+1', { win: 'Alt+1' }, only('mac', 'linux')), 'Ctrl+Cmd+1 on macOS, Alt+1 on Windows');
});

test('the macOS look draws modifiers as symbols, in its menus’ order, and names keys as a Mac does', () => {
	assert.deepEqual(
		macKeys(['Cmd', 'Shift', 'C']).map((key) => key.symbol ?? key.key),
		['⇧', '⌘', 'C'],
	);
	assert.deepEqual(
		macKeys(['Cmd', 'Alt', 'Ctrl', 'Shift', 'X']).map((key) => key.symbol ?? key.key),
		['⌃', '⌥', '⇧', '⌘', 'X'],
	);
	assert.deepEqual(macKeys(['Cmd']), [{ symbol: '⌘', name: 'Command' }]);
	assert.deepEqual(
		macKeys(['Option', 'Enter']).map((key) => key.symbol ?? key.key),
		['⌥', 'Return'],
	);
	assert.deepEqual(macKeys(['Backspace']), [{ key: 'Delete' }]);
	assert.deepEqual(macKeys(['Delete']), [{ key: 'Forward Delete' }]);
});

test('passages narrow the looks that see what is in them', () => {
	assert.deepEqual([...seenThrough([])], ['mac', 'win', 'linux', 'omarchy']);
	assert.deepEqual([...seenThrough([['mac', 'win', 'linux']])], ['mac', 'win', 'linux']);
	assert.deepEqual([...seenThrough([['mac', 'win']])], ['mac', 'win']);
	assert.deepEqual([...seenThrough([['mac', 'win'], ['win', 'omarchy']])], ['win']);
	assert.deepEqual([...seenThrough([['all']])], []);
});

test('a Mod the Omarchy look sees needs a key of its own', () => {
	assert.throws(() => checkKey('Mod+I', {}, only('mac', 'win', 'omarchy')), /Mod and no omarchy value/);
	assert.doesNotThrow(() => checkKey('Mod+I', { omarchy: 'Enter' }, only('mac', 'win', 'omarchy')));
	assert.throws(() => checkKey('Mod, Alt', {}, only('mac', 'win', 'omarchy')), /Mod and no omarchy value/);
	assert.doesNotThrow(() => checkKey('Modal+X', {}, only('mac', 'win', 'omarchy')));
	assert.doesNotThrow(() => checkKey('Mod+I', {}, only('mac', 'win')));
	assert.doesNotThrow(() => checkKey('Ctrl+P', {}, only('mac', 'win', 'omarchy')));
	assert.throws(() => checkKey('', {}, only('mac')), /has no key/);
	// Linux's classic look reads Mod as Ctrl, and takes Windows' key, not one of its own.
	assert.doesNotThrow(() => checkKey('Mod+I', {}, only('mac', 'win', 'linux')));
	assert.throws(() => checkKey('Mod+I', { linux: 'Ctrl+I' }, only('linux')), /names linux, not one of mac, win, omarchy/);
});

test('a key only the reading with every look written out sees is written, and checked, for every look', () => {
	assert.deepEqual([...writtenFor(only())], ['mac', 'win', 'linux', 'omarchy']);
	assert.deepEqual([...writtenFor(only('mac'))], ['mac']);
	assert.throws(() => checkKey('Mod+C', {}, writtenFor(only())), /Mod and no omarchy value/);
});

test('a look not known fails', () => {
	assert.throws(() => checkKey('Esc', { linux: 'Esc' }, only('mac')), /names linux/);
	assert.throws(() => looksOf({ macos: '' }), /names macos/);
	assert.throws(() => looksOf({}), /names no look/);
	assert.deepEqual(looksOf({ mac: '', win: '' }), ['mac', 'win']);
});
