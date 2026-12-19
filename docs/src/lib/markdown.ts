// The pages as Markdown, for the .md copies, llms.txt and llms-full.txt.

import { getCollection, type CollectionEntry } from 'astro:content';
import { writtenOut } from '../markdown/written.mjs';
import { sidebar } from '../sidebar.mjs';

export type Page = CollectionEntry<'docs'>;

export const SITE = 'https://igor.works/tabletist';

export const LLMS_DESCRIPTION =
	'Documentation for a native database client for PostgreSQL, MySQL, MariaDB, SQLite and BigQuery, and for CSV, Parquet, JSON and Excel files, that runs on Linux, macOS and Windows.';

/** The home page, then each sidebar group's pages in the sidebar's order. */
export async function pagesInOrder(): Promise<{ home: Page; groups: { label: string; pages: Page[] }[] }> {
	const pages = new Map((await getCollection('docs')).map((page) => [page.id, page]));
	const get = (id: string) => {
		const page = pages.get(id);
		if (!page) throw new Error(`markdown: no page ${id} in src/content/docs`);
		return page;
	};
	return {
		home: get('index'),
		groups: sidebar.map(({ label, items }) => ({ label, pages: items.map(get) })),
	};
}

/** The page's URL on the site. */
export function url(page: Page): string {
	return page.id === 'index' ? `${SITE}/` : `${SITE}/${page.id}/`;
}

/**
 * The page's own text, with every look written out (src/markdown/written.mjs).
 * The home page's MDX parts (its imports, the feature cards and the footer)
 * are left out, as the Jekyll site's copy had none.
 */
export function body(page: Page): string {
	return writtenOut((page.body ?? '').replace(/\r\n/g, '\n'))
		.replace('<Demo />', '[Watch the 15-second demo](/tabletist/assets/images/macos-core-loop.webp)')
		.replace(/^import .*\n/gm, '')
		.replace(/^<CardGrid>\n[\s\S]*?^<\/CardGrid>\n/m, '')
		.replace(/^<footer class="home-footer">\n[\s\S]*?^<\/footer>\n?/m, '')
		.trim();
}

/** The page as one Markdown document, under its title. */
export function markdown(page: Page): string {
	return `# ${page.data.title}\n\n${body(page)}\n`;
}
