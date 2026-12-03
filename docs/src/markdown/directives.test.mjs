import assert from 'node:assert/strict';
import { test } from 'node:test';
import { markdownToHtml } from 'satteri';
import { directivesPlugin } from './directives.mjs';
import { tablesPlugin } from './tables.mjs';

// A page's HTML as the site builds it, with the look markers and key tables.
const html = async (markdown) => {
	const result = await markdownToHtml(markdown, {
		features: { directive: true, gfm: true },
		mdastPlugins: [directivesPlugin({})],
		hastPlugins: [tablesPlugin],
	});
	return (result.html ?? result).trim();
};

// The HTML of the span for these looks, or undefined when there is none.
const variant = (page, looks) => {
	const match = new RegExp(`<span class="look-variant" data-looks="${looks}" data-pagefind-ignore="">(.*?)</span>(?=<span class="look-variant"|</span>)`).exec(page);
	return match ? match[1] : undefined;
};

const MAC_OPTION = '<kbd title="Option"><span aria-hidden="true">⌥</span><span class="sr-only">Option</span></kbd>';
const MAC_COMMAND = '<kbd title="Command"><span aria-hidden="true">⌘</span><span class="sr-only">Command</span></kbd>';
const MAC_SHIFT = '<kbd title="Shift"><span aria-hidden="true">⇧</span><span class="sr-only">Shift</span></kbd>';

test('a key reads as every look writes it, then as each look draws it', async () => {
	const page = await html('Open it with :key[Mod+Alt+C]{omarchy="`gy`"} and pick.');
	assert.match(page, /<span class="look-key"><span data-looks="all">Cmd\/Ctrl\+Alt\+C \(<code>gy<\/code> in the Omarchy look\)<\/span>/);
	assert.equal(variant(page, 'mac'), `<kbd class="mac">${MAC_OPTION}${MAC_COMMAND}<kbd>C</kbd></kbd>`);
	assert.equal(variant(page, 'win linux'), '<kbd><kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>C</kbd></kbd>');
	// A vim sequence is one cap, as the Omarchy look's key tables draw it.
	assert.equal(variant(page, 'omarchy'), '<kbd><kbd>gy</kbd></kbd>');
});

test('looks that draw a key alike share one span, and the macOS look draws its own', async () => {
	const page = await html('Press :key[Esc].');
	assert.equal(variant(page, 'mac'), '<kbd class="mac"><kbd>Esc</kbd></kbd>');
	assert.equal(variant(page, 'win linux omarchy'), '<kbd><kbd>Esc</kbd></kbd>');
	assert.equal((page.match(/look-variant/g) ?? []).length, 2);
});

test('a key the macOS look names its own way keeps its name in the other looks', async () => {
	const page = await html(':::look{mac win omarchy all}\n| Keys | Do |\n| --- | --- |\n| Arrows, Enter | Pick |\n| Ctrl+Shift+C | Open |\n\n:::');
	assert.equal(variant(page, 'mac'), 'Arrows, <kbd class="mac"><kbd>Return</kbd></kbd>');
	assert.equal(variant(page, 'win omarchy'), 'Arrows, <kbd><kbd>Enter</kbd></kbd>');
	assert.match(page, /data-looks="win omarchy" data-pagefind-ignore=""><kbd><kbd>Ctrl<\/kbd>\+<kbd>Shift<\/kbd>\+<kbd>C<\/kbd><\/kbd>/);
});

test('a key in a passage is drawn only for the looks that see it', async () => {
	const page = await html(':look[Press :key[Mod+F] to filter.]{mac win all}');
	assert.match(page, /^<p><span class="look-text" data-looks="mac win all">Press <span class="look-key"><span data-looks="all">Cmd\/Ctrl\+F<\/span>/);
	assert.equal(variant(page, 'omarchy'), undefined);
	assert.equal((page.match(/look-variant/g) ?? []).length, 2);
});

test('a passage block is a div for its looks', async () => {
	const page = await html(':::look{omarchy}\nThe Omarchy look has keys of its own.\n:::');
	assert.equal(page, '<div class="look-text" data-looks="omarchy"><p>The Omarchy look has keys of its own.</p></div>');
});

test('a key table draws its keys for each look that sees it', async () => {
	const page = await html(':::look{mac win}\n| Keys | Do |\n| --- | --- |\n| Mod+Shift+C, Esc | Copy |\n\n:::');
	assert.match(page, /<td><span class="look-key"><span data-looks="all"><kbd><kbd>Mod<\/kbd>\+<kbd>Shift<\/kbd>\+<kbd>C<\/kbd><\/kbd>, <kbd><kbd>Esc<\/kbd><\/kbd><\/span>/);
	assert.equal(variant(page, 'mac'), `<kbd class="mac">${MAC_SHIFT}${MAC_COMMAND}<kbd>C</kbd></kbd>, <kbd class="mac"><kbd>Esc</kbd></kbd>`);
	assert.equal(variant(page, 'win'), '<kbd><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd></kbd>, <kbd><kbd>Esc</kbd></kbd>');
	assert.equal(variant(page, 'omarchy'), undefined);
});

test('a key table in no passage is drawn as written, in every look', async () => {
	const page = await html('| Keys | Do |\n| --- | --- |\n| Ctrl+Shift+C | Open |\n| Backspace, Delete | Remove |');
	assert.doesNotMatch(page, /look-key|look-variant|Return|Forward/);
	assert.match(page, /<td><kbd><kbd>Ctrl<\/kbd>\+<kbd>Shift<\/kbd>\+<kbd>C<\/kbd><\/kbd><\/td>/);
	assert.match(page, /<td><kbd><kbd>Backspace<\/kbd><\/kbd>, <kbd><kbd>Delete<\/kbd><\/kbd><\/td>/);
});

test('an option row whose name is passages is shown in their looks, and keeps its anchor', async () => {
	const page = await html(
		'| Option | Choices | Default |\n| --- | --- | --- |\n' +
			'| :look[**Theme** (Omarchy)]{all}:look[**Theme**]{omarchy} | Follow Omarchy | Follow Omarchy |\n' +
			'| :look[**Row density** (Omarchy: row height)]{all}:look[**Row density**]{mac win}:look[**row height**]{omarchy} | Compact | Regular |\n' +
			'| **Wrap** :look[(macOS)]{mac all} | On or off | Off |',
	);
	assert.match(page, /<tr role="row" data-looks="omarchy all" id="theme-omarchy">/);
	assert.match(page, /<tr role="row" data-looks="mac win omarchy all" id="row-density-omarchy-row-height">/);
	// A name with words outside a passage is every look's row.
	assert.match(page, /<tr role="row" id="wrap-macos">/);
});

test('a row for some looks is a passage: its keys are drawn for those looks alone', async () => {
	const page = await html('| Option | Choices |\n| --- | --- |\n| :look[**Scale** (macOS and Windows)]{all}:look[**Scale**]{mac win} | :key[Mod+=] steps it |');
	assert.match(page, /<tr data-looks="mac win all">/);
	assert.match(page, /<span data-looks="all"><kbd><kbd>Cmd\/Ctrl<\/kbd>\+<kbd>=<\/kbd><\/kbd><\/span>/);
	assert.equal(variant(page, 'omarchy'), undefined);
	// Outside such a row the Omarchy look sees the key, and needs its own.
	await assert.rejects(html('| Option | Choices |\n| --- | --- |\n| **Scale** | :key[Mod+=] steps it |'), /Mod and no omarchy value/);
});

test('a list item made of passages alone is shown in their looks', async () => {
	const page = await html('- Every look.\n- :look[On macOS, :key[Mod+Q].]{mac all}\n- In :look[Omarchy]{omarchy} words.');
	assert.match(page, /<li>Every look.<\/li>/);
	assert.match(page, /<li data-looks="mac all">/);
	// Only macOS sees the key, so Mod needs no Omarchy value.
	assert.equal(variant(page, 'mac'), `<kbd class="mac">${MAC_COMMAND}<kbd>Q</kbd></kbd>`);
	assert.match(page, /<li>In <span class="look-text" data-looks="omarchy">Omarchy<\/span> words.<\/li>/);
});

test("Linux's classic look draws its keys as the Windows look does", async () => {
	const page = await html(':::look{mac win linux}\n| Keys | Do |\n| --- | --- |\n| Mod+Shift+C | Copy |\n\n:::\n\n:look[Press :key[Ctrl+Cmd+1]{win="Alt+1"}.]{linux}');
	assert.match(page, /<div class="look-text" data-looks="mac win linux">/);
	assert.equal(variant(page, 'win linux'), '<kbd><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd></kbd>');
	assert.match(page, /<span class="look-text" data-looks="linux">Press <span class="look-key"><span data-looks="all">Alt\+1<\/span><span class="look-variant" data-looks="linux" data-pagefind-ignore=""><kbd><kbd>Alt<\/kbd>\+<kbd>1<\/kbd><\/kbd>/);
});

test('a key cell with no keys stays as it is', async () => {
	const page = await html('| Keys | Do |\n| --- | --- |\n| Click a row’s number | Select it |');
	assert.match(page, /<td>Click a row’s number<\/td>/);
});

test('a Mod the Omarchy look sees, and a look not known, fail the build', async () => {
	await assert.rejects(html('Press :key[Mod+F].'), /Mod and no omarchy value/);
	await assert.rejects(html('| Keys | Do |\n| --- | --- |\n| Mod+F | Filter |'), /Mod and no omarchy value/);
	await assert.rejects(html(':look[Hi]{gnome}'), /names gnome/);
	await assert.rejects(html('Press :key[Mod+R]{omarchy="`R`" linux="Ctrl+R"}.'), /names linux/);
	// What only the reading with every look written out shows is written for every look.
	await assert.rejects(html(':look[Hold :key[Mod+C] to copy.]{all}'), /Mod and no omarchy value/);
});

test('a marker in a heading fails the build', async () => {
	await assert.rejects(html('## Press :key[Esc] to close'), /:key in a heading/);
	await assert.rejects(html('## Keys :look[for macOS]{mac}'), /:look in a heading/);
});
