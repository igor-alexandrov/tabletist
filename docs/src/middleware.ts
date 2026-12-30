// Publishes the side of today-only and next-only text that is true for the
// latest release (src/lib/release.mjs, SHIPPED in src/data/site.ts).
import { defineMiddleware } from 'astro:middleware';
import { SHIPPED } from './data/site';
import { without } from './lib/release.mjs';

export const onRequest = defineMiddleware(async (_, next) => {
	const response = await next();
	if (!response.headers.get('content-type')?.includes('text/html')) return response;
	const html = without(await response.text(), SHIPPED ? 'today-only' : 'next-only');
	return new Response(html, { status: response.status, headers: response.headers });
});
