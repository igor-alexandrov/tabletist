// The sidebar's groups and the order of their pages, by file name in
// src/content/docs. astro.config.mjs builds the sidebar from it, and llms.txt
// and llms-full.txt list the pages in the same order.
export const sidebar = [
	{
		label: 'Guide',
		items: [
			'what-is-tabletist',
			'speed-and-security',
			'download',
			'getting-started',
			'browsing-data',
			'editing-data',
			'sql-editor',
			'agents',
			'omarchy',
			'macos',
		],
	},
	{
		label: 'Reference',
		items: [
			'connections',
			'keyboard-shortcuts',
			'settings-and-files',
			'build-from-source',
			'translating',
		],
	},
];
