// Each page's Markdown at its name plus .md (/browsing-data.md, and /index.md
// for the home page), as the Jekyll site served them. Tools that read the
// docs fetch these, so the URLs stay.

import type { APIRoute, GetStaticPaths } from 'astro';
import { getCollection } from 'astro:content';
import { markdown, type Page } from '../lib/markdown';

export const getStaticPaths = (async () => {
	const pages = await getCollection('docs');
	return pages.map((page) => ({ params: { slug: page.id }, props: { page } }));
}) satisfies GetStaticPaths;

export const GET: APIRoute<{ page: Page }> = ({ props }) =>
	new Response(markdown(props.page), {
		headers: { 'Content-Type': 'text/markdown; charset=utf-8' },
	});
