// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import sitemap from '@astrojs/sitemap';
import starlightLinksValidator from 'starlight-links-validator';
import { tabletistMarkdown } from './src/markdown/integration.mjs';
import { sidebar } from './src/sidebar.mjs';

// The site is served at the domain root. Pages live flat in src/content/docs, so
// each page's URL is its file name, as on the Jekyll site before it.
export default defineConfig({
	site: 'https://tabletist.com',
	trailingSlash: 'always',
	integrations: [
		// Starlight leaves the sitemap to this one. Search is noindex.
		sitemap({ filter: (url) => !url.endsWith('/search/') }),
		starlight({
			title: 'Tabletist',
			description:
				'A fast, open-source database client for Linux, macOS and Windows. Query databases and files together, explore query plans and review SQL before saving edits.',
			favicon: '/assets/images/tabletist.svg',
			social: [
				{ icon: 'github', label: 'GitHub', href: 'https://github.com/tabletist/tabletist' },
			],
			editLink: {
				baseUrl: 'https://github.com/tabletist/tabletist/edit/main/docs/',
			},
			customCss: ['./src/styles/tokens.css', './src/styles/tabletist.css', './src/styles/docs.css'],
			components: {
				// Adds the Simple Analytics image for visits without JavaScript.
				Footer: './src/components/Footer.astro',
				// The site's own header, with the look switch, over the docs.
				Header: './src/components/Header.astro',
				MobileMenuFooter: './src/components/MobileMenuFooter.astro',
				// Says which pages describe what no release has yet.
				PageTitle: './src/components/PageTitle.astro',
				// Sets the appearance and the look before the page is drawn.
				ThemeProvider: './src/components/ThemeProvider.astro',
			},
			// src/pages/404.astro
			disable404Route: true,
			head: [
				// Simple Analytics: cookie-free visit counts.
				{
					tag: 'script',
					attrs: { async: true, defer: true, src: 'https://scripts.simpleanalyticscdn.com/latest.js' },
				},
				// Names the author's X account: Build in Public reads it to
				// verify the site owner.
				{ tag: 'meta', attrs: { name: 'twitter:creator', content: '@igor_alexandrov' } },
			],
			sidebar,
			// The share picture, the robots hint and the home page's title.
			routeMiddleware: './src/routeData.ts',
			locales: { root: { label: 'English', lang: 'en-US' } },
			// Code in the GitHub colors, as before. A first line such as
			// "#: src/ui/settings/mod.rs" in a .po example is code, not a
			// file name for the frame's title.
			expressiveCode: {
				themes: ['github-dark', 'github-light'],
				frames: { extractFileNameFromCode: false },
			},
			// Fails the build on a link to a page or a heading that does not exist.
			// It knows only Starlight's pages: scripts/check.mjs covers the links
			// to and on the others.
			plugins: [starlightLinksValidator({ exclude: ['/cli/', '/desktop/', '/benchmarks/', '/compare/'] })],
		}),
		// The site's own Markdown transforms: src/markdown/.
		tabletistMarkdown(),
	],
});
