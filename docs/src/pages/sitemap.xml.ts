// sitemap.xml, where robots.txt and search consoles found the Jekyll site's
// sitemap: a sitemap index naming the one Astro writes (sitemap-0.xml).

import type { APIRoute } from 'astro';

export const GET: APIRoute = () =>
	new Response(
		[
			'<?xml version="1.0" encoding="UTF-8"?>',
			'<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">',
			'<sitemap><loc>https://igor.works/tabletist/sitemap-0.xml</loc></sitemap>',
			'</sitemapindex>',
			'',
		].join('\n'),
		{ headers: { 'Content-Type': 'application/xml; charset=utf-8' } },
	);
