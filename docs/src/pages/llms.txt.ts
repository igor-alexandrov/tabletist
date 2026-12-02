// llms.txt: what the site covers and a link to each page, for language models.

import type { APIRoute } from 'astro';
import { LLMS_DESCRIPTION, SITE, pagesInOrder, url, type Page } from '../lib/markdown';

const item = (page: Page) => {
	if (!page.data.description) throw new Error(`llms.txt: ${page.id} has no description in its front matter`);
	return `- [${page.data.title}](${url(page)}): ${page.data.description}`;
};

export const GET: APIRoute = async () => {
	const { home, groups } = await pagesInOrder();
	const text = [
		'# Tabletist',
		`> ${LLMS_DESCRIPTION}`,
		'Covers installation, speed and security, connections, browsing and editing data, the SQL editor, agents, keyboard shortcuts, and settings. Source is on [GitHub](https://github.com/igor-alexandrov/tabletist).',
		'## Full Documentation',
		`- [Complete documentation](${SITE}/llms-full.txt): All canonical pages in one Markdown document.`,
		'## Overview',
		item(home),
		...groups.map(({ label, pages }) => [`## ${label}`, pages.map(item).join('\n')].join('\n\n')),
	].join('\n\n');
	return new Response(`${text}\n`, { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
};
