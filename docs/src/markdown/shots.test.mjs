import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { markdownToHtml } from 'satteri';
import { directivesPlugin } from './directives.mjs';
import { shotLinks, shotsPlugin, webpSize } from './shots.mjs';

/** The header of a lossless WebP of this size, which is all webpSize reads. */
function webp(width, height) {
	const bytes = Buffer.alloc(30);
	bytes.write('RIFF', 0, 'ascii');
	bytes.writeUInt32LE(22, 4);
	bytes.write('WEBP', 8, 'ascii');
	bytes.write('VP8L', 12, 'ascii');
	bytes.writeUInt32LE(9, 16);
	bytes[20] = 0x2f;
	bytes.writeUInt32LE((width - 1) | ((height - 1) << 14), 21);
	return bytes;
}

/** A folder of screenshots with these names, each 1280x800 unless sized. */
function folder(names, sizes = {}) {
	const dir = mkdtempSync(join(tmpdir(), 'shots-'));
	for (const name of names) {
		const [width, height] = sizes[name] ?? [1280, 800];
		writeFileSync(join(dir, `${name}.webp`), webp(width, height));
	}
	return dir;
}

const html = async (markdown, dir) => {
	const result = await markdownToHtml(markdown, {
		features: { directive: true, gfm: true },
		mdastPlugins: [directivesPlugin({})],
		hastPlugins: [shotsPlugin({ dir })],
	});
	return (result.html ?? result).trim();
};

const LINK = (name) =>
	`<a class="shot" href="/tabletist/assets/images/${name}.webp"><img src="/tabletist/assets/images/${name}.webp" alt="A table" width="2560" height="1600" loading="lazy"></a>`;

test('webpSize reads the size of a lossless WebP and nothing else', () => {
	assert.deepEqual(webpSize(webp(2560, 1600)), { width: 2560, height: 1600 });
	assert.equal(webpSize(Buffer.from('not a picture at all, just words')), undefined);
});

test('a macOS picture gets each look that has its own copy, with its dark copy', () => {
	const dir = folder(['macos-table', 'macos-table-dark', 'windows-table', 'windows-table-dark', 'omarchy-table']);
	assert.deepEqual(shotLinks('macos-table', false, dir), [
		{ name: 'macos-table', looks: 'mac all linux', hidden: 'dark:sl-hidden' },
		{ name: 'macos-table-dark', looks: 'mac all linux', hidden: 'light:sl-hidden' },
		{ name: 'windows-table', looks: 'win', hidden: 'dark:sl-hidden' },
		{ name: 'windows-table-dark', looks: 'win', hidden: 'light:sl-hidden' },
		{ name: 'omarchy-table', looks: 'omarchy', hidden: undefined },
	]);
});

test('a picture in a look part, or of another look, gets only its dark copy', () => {
	const dir = folder(['macos-table', 'macos-table-dark', 'windows-table', 'omarchy-sql']);
	assert.deepEqual(shotLinks('macos-table', true, dir), [
		{ name: 'macos-table', looks: undefined, hidden: 'dark:sl-hidden' },
		{ name: 'macos-table-dark', looks: undefined, hidden: 'light:sl-hidden' },
	]);
	assert.deepEqual(shotLinks('omarchy-sql', false, dir), [{ name: 'omarchy-sql', looks: undefined, hidden: undefined }]);
});

test('a page writes one link per copy, each with its looks, class and size', async () => {
	const dir = folder(['macos-settings', 'omarchy-settings'], { 'macos-settings': [2560, 1600], 'omarchy-settings': [2880, 1800] });
	const page = await html(LINK('macos-settings'), dir);
	assert.equal(
		page,
		'<p><a class="shot" data-looks="mac all win linux" href="/tabletist/assets/images/macos-settings.webp"><img src="/tabletist/assets/images/macos-settings.webp" alt="A table" width="2560" height="1600" loading="lazy"></a>' +
			'<a class="shot" data-looks="omarchy" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="A table" width="2880" height="1800" loading="lazy"></a></p>',
	);
});

test('a link inside a look part is left as written', async () => {
	const dir = folder(['macos-table', 'windows-table']);
	const page = await html(`::::look{mac all}\n${LINK('macos-table')}\n::::`, dir);
	assert.equal((page.match(/class="shot/g) ?? []).length, 1);
	assert.doesNotMatch(page, /windows-table/);
});
