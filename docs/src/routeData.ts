// The head tags Starlight does not write, as the Jekyll site had them: the
// share picture with each page's title as its alt text, the title and
// description for X, the robots hint for a large preview, and on the home
// page the name alone as its title. The 404 page names no canonical URL.

import { defineRouteMiddleware } from '@astrojs/starlight/route-data';

const IMAGE = 'https://igor.works/tabletist/assets/images/macos.png';

export const onRequest = defineRouteMiddleware((context) => {
	const { head, entry } = context.locals.starlightRoute;
	const title = entry.data.title;
	const description = entry.data.description;
	// Here the home page's id is "" (in getCollection it is "index").
	if (entry.id === '') {
		for (const tag of head) {
			if (tag.tag === 'title') tag.content = title;
			if (tag.attrs?.property === 'og:type') tag.attrs.content = 'website';
		}
	}
	if (entry.id === '404') {
		const canonical = head.findIndex((tag) => tag.tag === 'link' && tag.attrs?.rel === 'canonical');
		if (canonical >= 0) head.splice(canonical, 1);
	}
	head.push(
		{
			tag: 'meta',
			attrs: { name: 'robots', content: 'index,follow,max-image-preview:large,max-snippet:-1,max-video-preview:-1' },
		},
		{ tag: 'meta', attrs: { property: 'og:image', content: IMAGE } },
		{ tag: 'meta', attrs: { property: 'og:image:secure_url', content: IMAGE } },
		{ tag: 'meta', attrs: { property: 'og:image:alt', content: title } },
		{ tag: 'meta', attrs: { name: 'twitter:title', content: title } },
		{ tag: 'meta', attrs: { name: 'twitter:image', content: IMAGE } },
		{ tag: 'meta', attrs: { name: 'twitter:image:alt', content: title } },
	);
	if (description) head.push({ tag: 'meta', attrs: { name: 'twitter:description', content: description } });
});
