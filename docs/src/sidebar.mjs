// The sidebar's groups and the order of their pages, by file name in
// src/content/docs. astro.config.mjs builds the sidebar from it, and llms.txt
// and llms-full.txt list the pages in the same order.
export const sidebar = [
	{
		label: 'Start',
		items: ['what-is-tabletist', 'download', 'getting-started'],
	},
	{
		label: 'Use',
		items: ['browsing-data', 'editing-data', 'editing-files', 'sql-editor', 'saved-queries', 'agents', 'proposed-changes', 'command-line', 'standalone-command-line', 'your-look'],
	},
	{
		label: 'Guides',
		items: [
			'neon',
			'duckdb-gui',
			'parquet-editor',
			'csv-sql',
			'join-csv-postgres',
			'linux-database-client',
			'database-mcp-server',
			'mcp-migration',
			'tableplus-alternative',
			'dbeaver-alternative',
		],
	},
	{
		label: 'Reference',
		items: [
			'connections',
			'keyboard-shortcuts',
			'settings-window',
			'settings-file',
			'connections-file',
			'files-and-command-line',
			'administrator-policy',
		],
	},
	{
		label: 'Project',
		items: ['speed-and-security', 'build-from-source', 'translating'],
	},
];
