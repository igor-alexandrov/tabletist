// The site shows the app's icon and its screenshots. They live in the
// repository's assets/ folder, outside the site's source, so that there is one
// copy of each. This copies the icon and every picture in assets/screenshots
// into public/assets/images/ (ignored by git), which the site publishes under
// /assets/images/, with a copy 1280 pixels wide of each larger WebP in m/ for
// small windows (src/components/site/Shot.astro). The build and the dev server
// run it first.

import { copyFileSync, mkdirSync, readdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import sharp from 'sharp';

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
mkdirSync(join(out, 'm'));
await Promise.all(
	screenshots.map(async (name) => {
		const picture = sharp(join(out, name));
		const { width, pages = 1 } = await picture.metadata();
		if (!name.endsWith('.webp') || pages > 1 || width <= 1280) return;
		await picture.resize(1280).webp({ quality: 86 }).toFile(join(out, 'm', name));
	}),
);
console.log(`repo-assets: the icon and ${screenshots.length} screenshots`);
