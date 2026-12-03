// Draws two kinds of table by their header row, so the pages stay plain
// Markdown tables:
//
// - An option table (Option, Choices, Default) gets the class "options",
//   which tabletist.css draws as a list, a link anchor on each row named after
//   the option ("Rows per page" is #rows-per-page), and its last header on
//   each last cell, as the label the list writes before the default.
// - A key column (Keys, Press) has its keys drawn as keycaps.

import GithubSlugger from 'github-slugger';
import { splitCode, splitKeys } from './keys.mjs';

const OPTION_HEADERS = [
	['Option', 'Key', 'Menu'],
	['Choices', 'Values'],
	['Default', 'Without it'],
];
const KEY_HEADERS = ['Keys', 'Press'];

const isElement = (node, tag) => node.type === 'element' && (tag === undefined || node.tagName === tag);
const textOf = (node) => (node.type === 'text' ? node.value : (node.children ?? []).map(textOf).join(''));
const childrenOf = (node, tag) => (node?.children ?? []).filter((child) => isElement(child, tag));
const cellsOf = (row) => row.children.filter((child) => isElement(child, 'th') || isElement(child, 'td'));

/** A plain copy of a node, which the visitor's read-only nodes are not. */
function copy(node) {
	const { position, ...rest } = node;
	return {
		...rest,
		...(node.properties ? { properties: { ...node.properties } } : {}),
		...(node.children ? { children: node.children.map(copy) } : {}),
	};
}

const element = (tagName, properties, children) => ({ type: 'element', tagName, properties, children });
const text = (value) => ({ type: 'text', value });

/** One combination: <kbd><kbd>Ctrl</kbd>+<kbd>P</kbd></kbd>, as HTML writes one. */
function keycaps(keys) {
	const children = keys.flatMap((key, index) => [
		...(index > 0 ? [text('+')] : []),
		element('kbd', {}, [text(key)]),
	]);
	return element('kbd', {}, children);
}

function partsToNodes(parts) {
	return parts.map((part) =>
		part.keys ? keycaps(part.keys) : part.code !== undefined ? element('code', {}, [text(part.code)]) : text(part.text),
	);
}

/** A key cell's children, with its keys as keycaps. */
function keyCell(cell) {
	const children = cell.children.flatMap((child) => {
		if (child.type === 'text') return partsToNodes(splitKeys(child.value));
		if (isElement(child, 'code')) return partsToNodes(splitCode(textOf(child)));
		return [copy(child)];
	});
	return { ...copy(cell), children };
}

// A table drawn with display: block or flex is no longer a table to some
// screen readers (WebKit's), so the option list says what each part is.
const ROLES = { table: 'table', thead: 'rowgroup', tbody: 'rowgroup', tr: 'row', th: 'columnheader', td: 'cell' };

function markRoles(node) {
	if (node.type !== 'element') return;
	if (ROLES[node.tagName]) node.properties.role = ROLES[node.tagName];
	for (const child of node.children ?? []) markRoles(child);
}

export function tablesPlugin() {
	// One per page, so two rows of one name get distinct anchors.
	const slugger = new GithubSlugger();
	return {
		name: 'tabletist-tables',
		element: {
			filter: ['table'],
			visit(table) {
				const head = childrenOf(childrenOf(table, 'thead')[0], 'tr')[0];
				if (!head) return;
				const headers = cellsOf(head).map((cell) => textOf(cell).trim());
				const options =
					headers.length === OPTION_HEADERS.length &&
					headers.every((header, index) => OPTION_HEADERS[index].includes(header));
				const keyColumns = headers.flatMap((header, index) => (KEY_HEADERS.includes(header) ? [index] : []));
				if (!options && keyColumns.length === 0) return;

				const result = copy(table);
				if (options) {
					result.properties.className = [...(result.properties.className ?? []), 'options'];
					markRoles(result);
				}
				const body = childrenOf(result, 'tbody')[0];
				for (const row of childrenOf(body, 'tr')) {
					const cells = cellsOf(row);
					if (options) {
						// A dotted key's dots as dashes: data.page_size is #data-page_size.
						const id = slugger.slug(textOf(cells[0]).trim().replaceAll('.', '-'));
						if (id) row.properties.id = id;
						cells[2].properties.dataLabel = headers[2];
					}
					for (const column of keyColumns) {
						if (!cells[column]) continue;
						const index = row.children.indexOf(cells[column]);
						row.children[index] = keyCell(cells[column]);
					}
				}
				return result;
			},
		},
	};
}
