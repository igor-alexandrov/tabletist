import { cli } from '../lib/cli';
type Scenario = { tab: string; shot?: string; app?: string; shell?: string; alt?: string; text?: string };
export const scenarios: Scenario[] = [
	{ tab: 'Browse books', shot: 'books-table', app: 'Open books and read a row in the panel beside it.', shell: 'Read the same table by name, five rows at a time.',
		alt: 'The books table open in Tabletist on macOS, its first row shown in the row panel', text: cli('query-table') + '\n\n' + cli('tables') },
	{ tab: 'Filter records', shot: 'books-filter', app: 'Filter titles that contain “the”. The server does the work.', shell: 'The same rows, asked for in SQL.',
		alt: 'The books table filtered to titles that contain “the”', text: cli('query-filter') + '\n\n' + cli('query-params') },
	{ tab: 'Inspect a schema', shot: 'books-structure', app: 'See columns, types, keys and what points where.', shell: 'Describe a table before writing a query against it.',
		alt: 'The Structure view of the orders table with its columns and foreign keys', text: cli('describe') },
	{ tab: 'Query data', shot: 'sql-query', app: 'Write SQL with completion. Read-only unless you say otherwise.', shell: 'JSON to a pipe, CSV when you ask, a table for you.',
		alt: 'The SQL editor with a query over books and publishers, and its results', text: cli('query-jq') + '\n\n' + cli('query-csv') },
	{ tab: 'Review permissions', shot: 'agents-permissions', app: 'Set what programs may read, table by table.', shell: 'A refusal comes with its reason. Capabilities lists the limits.',
		alt: 'The Agents section of a connection, with access Read, a hidden table and a masked column', text: cli('query-masked-filter') + '\n\n' + cli('capabilities-production') },
	// Its own steps: src/data/proposal.ts
	{ tab: 'Propose a change' },
];
// Once proposals ship, the demo opens with one.
export const proposalFirst = [scenarios[5], ...scenarios.slice(0, 5)];
