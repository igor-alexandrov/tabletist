// The site shows the app's icon and its screenshots. They live in the
// repository's assets/ folder, outside the site's source, so that there is one
// copy of each. This copies the icon and every picture in assets/screenshots
// into public/assets/images/ (ignored by git), which the site publishes under
// /assets/images/. The build and the dev server run it first.

import { copyFileSync, mkdirSync, readdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const site = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(site, '..');
const out = join(site, 'public/assets/images');

const screenshots = readdirSync(join(repo, 'assets/screenshots'))
	.filter((name) => /\.(png|webp)$/.test(name))
	.sort();
if (screenshots.length === 0) {
	throw new Error('repo-assets: no screenshots in assets/screenshots');
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
copyFileSync(join(repo, 'assets/icon/tabletist.svg'), join(out, 'tabletist.svg'));
for (const name of screenshots) {
	copyFileSync(join(repo, 'assets/screenshots', name), join(out, name));
}
console.log(`repo-assets: the icon and ${screenshots.length} screenshots`);
