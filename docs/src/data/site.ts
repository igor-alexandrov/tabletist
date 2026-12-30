import icons from './icons.json';
export { icons };
// The latest release. Set it to NEXT when that is published: the pages then
// drop what they say about waiting for it (src/lib/release.mjs).
export const RELEASE: string = '2026.12.2';
// Calendar versions: year.month.release, by the UTC month of publication.
// If the release slips into another month, change it here (2027.1.1).
export const NEXT: string = '2026.12.2';
export const SHIPPED = RELEASE === NEXT;
export const NEXT_MONTH = new Date(Date.UTC(+NEXT.split('.')[0], +NEXT.split('.')[1] - 1)).toLocaleDateString('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' });
export const REPO = 'https://github.com/tabletist/tabletist';
export const DL = `${REPO}/releases/download/v${RELEASE}`;
// Read from the GitHub API on the date beside it.
export const GITHUB = { stars: 364, forks: 25, releases: 19, on: 'December 30, 2026' };
// The release and machine behind the figures on the home page and /benchmarks/.
export const MEASURED = '0.11.1';
export const product = [
	{ href: '/desktop/', label: 'Desktop app', text: 'Browse, query and edit, reviewed before it saves' },
	{ href: '/databases/', label: 'Databases', text: 'PostgreSQL, MySQL, MariaDB, SQLite, BigQuery, Redis' },
	{ href: '/files/', label: 'Files and DuckDB', text: 'Join a CSV to a live table in one query' },
	{ href: '/security/', label: 'Security', text: 'Where passwords, rows and logs stay' },
	{ href: '/compare/', label: 'Comparisons', text: 'Beside TablePlus and DBeaver, gaps included' },
];
export const nav = [
	{ href: '/cli/', label: 'CLI' },
	{ href: '/ai-agents/', label: 'Agents' },
	{ href: '/benchmarks/', label: 'Benchmarks' },
	{ href: '/docs/', label: 'Docs' },
];
export const footer = [
	{ title: 'Product', links: [['Desktop app', '/desktop/'], ['Command line', '/cli/'], ['AI agents', '/ai-agents/'], ['Files and DuckDB', '/files/'], ['Security and privacy', '/security/'], ['Benchmarks', '/benchmarks/'], ['Download', '/download/']] },
	{ title: 'Databases', links: [['PostgreSQL', '/databases/postgresql/'], ['MySQL', '/databases/mysql/'], ['MariaDB', '/databases/mariadb/'], ['SQLite', '/databases/sqlite/'], ['BigQuery', '/databases/bigquery/'], ['Redis', '/databases/redis/'], ['DuckDB', '/databases/duckdb/']] },
	{ title: 'Guides', links: [['DuckDB GUI', '/duckdb-gui/'], ['Parquet editor', '/parquet-editor/'], ['Query CSV with SQL', '/csv-sql/'], ['Join CSV to PostgreSQL', '/join-csv-postgres/'], ['Linux database client', '/linux-database-client/'], ['TablePlus alternative', '/tableplus-alternative/'], ['DBeaver alternative', '/dbeaver-alternative/'], ['Database MCP server', '/database-mcp-server/']] },
	{ title: 'Project', links: [['Documentation', '/docs/'], ['Changelog', '/changelog/'], ['Community', '/community/'], ['About', '/about/'], ['Contact', '/contact/'], ['GitHub', REPO]] },
] as { title: string; links: [string, string][] }[];
