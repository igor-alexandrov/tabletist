// Draws two kinds of table by their header row, so the pages stay plain
// Markdown tables:
//
// - An option table (Option, Choices, Default) gets the class "options",
//   which tabletist.css draws as a list, a link anchor on each row named after
//   the option ("Rows per page" is #rows-per-page), and its last header on
//   each last cell, as the label the list writes before the default. Its
//   anchor is named after the words the reading with every look written
//   out has.
// - A key column (Keys, Press) has its keys drawn as keycaps: in a :look
//   passage (directives.mjs), as each look that sees it draws them; outside
//   one, as they are written, since a page not yet marked writes its tables
//   for one look (Omarchy keys for Omarchy, macOS for macOS).
//
// In any table, a row whose first cell is made of :look passages alone is
// a passage itself (looks.mjs rowLooks): shown in the looks they name.

import GithubSlugger from 'github-slugger';
import { lookKey, writtenCodeNodes, writtenNodes } from './caps.mjs';
import { splitKeys } from './keys.mjs';
import { checkKey, looksOf, rowLooks, seenThrough, writtenFor } from './looks.mjs';

const OPTION_HEADERS = [
	['Option', 'Key', 'Menu'],
	['Choices', 'Values'],
	['Default', 'Without it'],
];
const KEY_HEADERS = ['Keys', 'Press'];

const isElement = (node, tag) => node.type === 'element' && (tag === undefined || node.tagName === tag);
const textOf = (node) => (node.type === 'text' ? node.value : (node.children ?? []).map(textOf).join(''));
const looksOfNode = (node) => (node.properties?.dataLooks === undefined ? undefined : String(node.properties.dataLooks).split(' '));
const isPassage = (node) => isElement(node) && (node.properties?.className ?? []).includes('look-text');

/** A node's text as the reading with every look written out has it. */
function writtenText(node) {
	if (node.type === 'text') return node.value;
	const looks = looksOfNode(node);
	if (looks && !looks.includes('all')) return '';
	return (node.children ?? []).map(writtenText).join('');
}

/** The looks a row is for, when its first cell is made of passages alone. */
const looksOfRow = (row) => rowLooks(cellsOf(row)[0]?.children ?? [], (node) => (isPassage(node) ? looksOfNode(node) : undefined));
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

/**
 * A key cell's children: its text as keys for every look that sees the
 * table (`seen`), or as written when the table is in no passage
 * (`marked` false); its code spans as keycaps; and anything else, such as
 * a marked key, as it is.
 */
function keyCell(cell, seen, marked) {
	const children = cell.children.flatMap((child) => {
		if (child.type === 'text') {
			if (!splitKeys(child.value).some((part) => part.keys)) return [copy(child)];
			checkKey(child.value, {}, writtenFor(seen));
			if (!marked) return writtenNodes(child.value);
			return [lookKey(child.value, {}, seen, writtenNodes(child.value))];
		}
		if (isElement(child, 'code')) return writtenCodeNodes(textOf(child));
		return [copy(child)];
	});
	return { ...copy(cell), children };
}

/** The looks of each passage (directives.mjs) a node sits in, outermost first. */
function passagesAt(node, ctx) {
	const passages = [];
	for (let parent = ctx.parent(node); parent; parent = ctx.parent(parent)) {
		const looks = parent.properties?.dataLooks;
		if (parent.type === 'element' && (parent.properties?.className ?? []).includes('look-text') && looks) {
			passages.unshift(looksOf(Object.fromEntries(String(looks).split(' ').map((look) => [look, '']))));
		}
	}
	return passages;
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
			visit(table, ctx) {
				const head = childrenOf(childrenOf(table, 'thead')[0], 'tr')[0];
				if (!head) return;
				const headers = cellsOf(head).map((cell) => textOf(cell).trim());
				const options =
					headers.length === OPTION_HEADERS.length &&
					headers.every((header, index) => OPTION_HEADERS[index].includes(header));
				const keyColumns = headers.flatMap((header, index) => (KEY_HEADERS.includes(header) ? [index] : []));
				const body = childrenOf(childrenOf(table, 'tbody')[0], 'tr');
				if (!options && keyColumns.length === 0 && !body.some(looksOfRow)) return;

				const result = copy(table);
				if (options) {
					result.properties.className = [...(result.properties.className ?? []), 'options'];
					markRoles(result);
				}
				const passages = passagesAt(table, ctx);
				for (const row of childrenOf(childrenOf(result, 'tbody')[0], 'tr')) {
					const cells = cellsOf(row);
					const looks = looksOfRow(row);
					if (looks) row.properties.dataLooks = looks.join(' ');
					if (options) {
						// A dotted key's dots as dashes: data.page_size is #data-page_size.
						const id = slugger.slug(writtenText(cells[0]).trim().replaceAll('.', '-'));
						if (id) row.properties.id = id;
						cells[2].properties.dataLabel = headers[2];
					}
					const rowPassages = looks ? [...passages, looks] : passages;
					for (const column of keyColumns) {
						if (!cells[column]) continue;
						const index = row.children.indexOf(cells[column]);
						row.children[index] = keyCell(cells[column], seenThrough(rowPassages), rowPassages.length > 0);
					}
				}
				return result;
			},
		},
	};
}
