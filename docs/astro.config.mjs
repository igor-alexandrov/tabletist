// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import starlightLinksValidator from 'starlight-links-validator';
import { tabletistMarkdown } from './src/markdown/integration.mjs';
import { sidebar } from './src/sidebar.mjs';

// The site is served under /tabletist. Pages live flat in src/content/docs, so
// each page's URL is its file name, as on the Jekyll site before it.
export default defineConfig({
	site: 'https://igor.works',
	base: '/tabletist',
	trailingSlash: 'always',
	integrations: [
		starlight({
			title: 'Tabletist',
			description:
				'A fast, native database client for PostgreSQL, MySQL, MariaDB, SQLite and BigQuery, and for your CSV, Parquet and JSON files.',
			logo: { src: '../assets/icon/tabletist.svg', alt: 'Tabletist' },
			favicon: '/assets/images/tabletist.svg',
			social: [
				{ icon: 'github', label: 'GitHub', href: 'https://github.com/igor-alexandrov/tabletist' },
			],
			editLink: {
				baseUrl: 'https://github.com/igor-alexandrov/tabletist/edit/main/docs/',
			},
			customCss: ['./src/styles/tabletist.css'],
			components: {
				// Adds the Simple Analytics image for visits without JavaScript.
				Footer: './src/components/Footer.astro',
				// The look switch (LookSwitch.astro) before the theme menu, and
				// the script that sets the look before the page is drawn.
				ThemeSelect: './src/components/ThemeSelect.astro',
				ThemeProvider: './src/components/ThemeProvider.astro',
			},
			head: [
				// Simple Analytics: cookie-free visit counts, in igor.works'
				// dashboard.
				{
					tag: 'script',
					attrs: { async: true, defer: true, src: 'https://scripts.simpleanalyticscdn.com/latest.js' },
				},
				// Names the author's X account: Build in Public reads it to
				// verify that igor.works is Igor's.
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
			plugins: [starlightLinksValidator()],
		}),
		// The site's own Markdown transforms: src/markdown/.
		tabletistMarkdown(),
	],
});
