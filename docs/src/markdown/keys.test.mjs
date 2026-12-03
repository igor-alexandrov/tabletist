import assert from 'node:assert/strict';
import { test } from 'node:test';
import { splitCode, splitKeys } from './keys.mjs';

// What a cell reads as: [Ctrl+P] for a combination, the rest as it is.
const show = (parts) =>
	parts.map((part) => (part.keys ? `[${part.keys.join('+')}]` : part.code ? `\`${part.code}\`` : part.text)).join('');

test('combinations are keys joined by +', () => {
	assert.equal(show(splitKeys('Ctrl+Shift+C')), '[Ctrl+Shift+C]');
	assert.equal(show(splitKeys('Cmd/Ctrl+Backspace')), '[Cmd/Ctrl+Backspace]');
	assert.equal(show(splitKeys('Mod+Shift+Return')), '[Mod+Shift+Return]');
	assert.deepEqual(splitKeys('Mod+Shift+Return'), [{ keys: ['Mod', 'Shift', 'Return'] }]);
});

test('the last key can be a punctuation mark', () => {
	assert.equal(show(splitKeys("Cmd+'")), "[Cmd+']");
	assert.equal(show(splitKeys('Cmd+,')), '[Cmd+,]');
	assert.equal(show(splitKeys('Cmd+=, Cmd+-, Cmd+0')), '[Cmd+=], [Cmd+-], [Cmd+0]');
	assert.deepEqual(splitKeys('Cmd+-'), [{ keys: ['Cmd', '-'] }]);
	assert.equal(show(splitKeys('Ctrl+[')), '[Ctrl+[]');
	// Smart punctuation curls a quote key: the cap shows it straight.
	assert.deepEqual(splitKeys('Cmd/Ctrl+\u2019'), [{ keys: ['Cmd/Ctrl', "'"] }]);
});

test('lists, ranges and words between keys', () => {
	assert.equal(show(splitKeys('Ctrl+Shift+1 to 9, Ctrl+Tab')), '[Ctrl+Shift+1] to [9], [Ctrl+Tab]');
	assert.equal(show(splitKeys('Ctrl+Cmd+1, 2, 3')), '[Ctrl+Cmd+1], [2], [3]');
	assert.equal(show(splitKeys('Cmd+Shift+[ and ]')), '[Cmd+Shift+[] and []]');
	assert.equal(show(splitKeys('Mod+Alt+Left and Right')), '[Mod+Alt+Left] and [Right]');
	assert.equal(show(splitKeys('Enter, or Tab to move on')), '[Enter], or [Tab] to move on');
	assert.equal(show(splitKeys('Arrows, Page Up, Page Down, Home, End')), 'Arrows, [Page Up], [Page Down], [Home], [End]');
	assert.equal(show(splitKeys('Backspace, Forward Delete')), '[Backspace], [Forward Delete]');
	assert.equal(show(splitKeys('?')), '[?]');
	assert.equal(show(splitKeys('F6, Shift+F6')), '[F6], [Shift+F6]');
});

test('words that only look like keys stay words', () => {
	assert.equal(show(splitKeys('Right-click')), 'Right-click');
	assert.equal(show(splitKeys('Shift+arrows, Shift-click, drag')), '[Shift]+arrows, Shift-click, drag');
	assert.equal(show(splitKeys("Click a row's number")), "Click a row's number");
	assert.equal(show(splitKeys("vim's keys")), "vim's keys");
	assert.equal(show(splitKeys('Up, Down (')), '[Up], [Down] (');
	assert.equal(show(splitKeys(' too in the Omarchy look)')), ' too in the Omarchy look)');
	assert.equal(
		show(splitKeys('Type the letter its name begins with (not in the Omarchy look, where letters are keys)')),
		'Type the letter its name begins with (not in the Omarchy look, where letters are keys)',
	);
});

test('code spans: commands stay code, the rest are keys', () => {
	assert.equal(show(splitCode(':w')), '`:w`');
	assert.equal(show(splitCode(':w ~/Downloads/reviews.csv')), '`:w ~/Downloads/reviews.csv`');
	assert.equal(show(splitCode('Ctrl+P')), '[Ctrl+P]');
	assert.equal(show(splitCode('gg')), '[gg]');
	assert.equal(show(splitCode(']e')), '[]e]');
	assert.equal(show(splitCode('1')), '[1]');
	assert.equal(show(splitCode('j k')), '[j] [k]');
	assert.equal(show(splitCode('Esc')), '[Esc]');
});
