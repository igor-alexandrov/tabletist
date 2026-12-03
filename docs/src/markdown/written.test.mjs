import assert from 'node:assert/strict';
import { test } from 'node:test';
import { writtenOut } from './written.mjs';

test('the .md copy writes every marker out', () => {
	assert.equal(
		writtenOut('Open it with :key[Mod+Alt+C]{omarchy="`gy`"} and pick.\n'),
		'Open it with Cmd/Ctrl+Alt+C (`gy` in the Omarchy look) and pick.\n',
	);
	assert.equal(
		writtenOut(':look[On macOS and Windows,]{all} :key[Mod+C]{omarchy="`y`"} copies. :look[In the Omarchy look `v` selects.]{omarchy all}\n'),
		'On macOS and Windows, Cmd/Ctrl+C (`y` in the Omarchy look) copies. In the Omarchy look `v` selects.\n',
	);
	// A passage that does not name all is for a look chosen only.
	assert.equal(writtenOut('Hold :look[Mod or Alt]{all}:look[:key[Cmd] or :key[Alt]]{mac}.\n'), 'Hold Mod or Alt.\n');
	assert.equal(writtenOut('A.\n\n:::look{omarchy}\nB.\n:::\n\nC.\n'), 'A.\n\nC.\n');
	assert.equal(
		writtenOut('Intro.\n\n:::look{mac win all}\n## Tables\n\nPress :key[Mod+F].\n\n| Keys | Do |\n| --- | --- |\n| Mod+F | Filter |\n\n:::\n\nAfter.\n'),
		'Intro.\n\n## Tables\n\nPress Cmd/Ctrl+F.\n\n| Keys | Do |\n| --- | --- |\n| Mod+F | Filter |\n\nAfter.\n',
	);
	// A key's [ is escaped in the marker and plain in the copy.
	assert.equal(writtenOut(':key[Mod+Shift+\\[]{omarchy="Alt+["}'), 'Cmd/Ctrl+Shift+[ (Alt+[ in the Omarchy look)');
	assert.equal(writtenOut('No markers: 10:30, a :w command.\n'), 'No markers: 10:30, a :w command.\n');
	// So is a list item: the copy keeps it when it names all.
	assert.equal(writtenOut('- A.\n- :look[On macOS :key[Mod+Q].]{mac all}\n- :look[B.]{omarchy}\n'), '- A.\n- On macOS Cmd+Q.\n');
	assert.equal(
		writtenOut('| A | B |\n| --- | --- |\n| :look[**Size**]{omarchy} | 9 to 32 |\n| **Wrap** | Off |\n'),
		'| A | B |\n| --- | --- |\n| **Wrap** | Off |\n',
	);
	// A row for some looks is a passage: Omarchy does not see its key.
	assert.equal(
		writtenOut('| A | B |\n| --- | --- |\n| :look[**Scale** (macOS and Windows)]{all}:look[**Scale**]{mac win} | :key[Mod+=] steps it |\n'),
		'| A | B |\n| --- | --- |\n| **Scale** (macOS and Windows) | Cmd/Ctrl+= steps it |\n',
	);
	// Linux's classic look's keys read as Windows'.
	assert.equal(writtenOut(':look[Press :key[Mod+F].]{linux all}\n'), 'Press Ctrl+F.\n');
	// A nested item left out takes its indent: the next item keeps its level.
	assert.equal(writtenOut('- Parent\n  - :look[Hidden]{omarchy}\n- Sibling\n'), '- Parent\n- Sibling\n');
	// Line ends written as on Windows.
	assert.equal(writtenOut('A.\r\n\r\n:::look{omarchy}\r\nB.\r\n:::\r\n\r\nC.\r\n'), 'A.\r\n\r\nC.\r\n');
});

test('the .md copy fails where the page would', () => {
	// The page's own error is only logged; this one, in the copies' route, fails the build.
	assert.throws(() => writtenOut('Press :key[Mod+F].\n'), /Mod and no omarchy value/);
	assert.throws(() => writtenOut(':look[Hold :key[Mod+C].]{all}\n'), /Mod and no omarchy value/);
	assert.throws(() => writtenOut('## Press :key[Esc]\n'), /:key in a heading/);
	// A row left out of the copy is still checked as its look sees it.
	assert.throws(() => writtenOut('| A | B |\n| --- | --- |\n| :look[**Find**]{omarchy} | :key[Mod+F] |\n'), /Mod and no omarchy value/);
	// So is a key in a passage for a look chosen, wherever it sits.
	assert.throws(() => writtenOut('| A | B |\n| --- | --- |\n| :look[Size]{omarchy} | :look[:key[Mod+F]]{omarchy} |\n'), /Mod and no omarchy value/);
	assert.throws(() => writtenOut('Find with :look[:key[Mod+F]]{omarchy}.\n'), /Mod and no omarchy value/);
	assert.throws(() => writtenOut('| :look[Label]{mac} | Value |\n| --- | --- |\n| A | B |\n'), /table head made of passages/);
});
