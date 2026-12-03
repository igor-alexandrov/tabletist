// llms-full.txt: every page in one Markdown document, in the sidebar's order.

import type { APIRoute } from 'astro';
import { LLMS_DESCRIPTION, body, pagesInOrder, url, type Page } from '../lib/markdown';

const section = (page: Page) => `# ${page.data.title}\n\nCanonical URL: ${url(page)}\n\n${body(page)}`;

export const GET: APIRoute = async () => {
	const { home, groups } = await pagesInOrder();
	const pages = [home, ...groups.flatMap(({ pages }) => pages)];
	const text = [`# Tabletist: Full Documentation\n\n> ${LLMS_DESCRIPTION}`, ...pages.map(section)].join(
		'\n\n---\n\n',
	);
	return new Response(`${text}\n`, { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
};
