// Transcripts captured from the real program, built from main: src/data/transcripts/.
// They were run through a pipe, so they carry --format table, which a terminal
// does by itself: it is left out here. Nothing else is changed.
import data from '../data/transcripts/cli.json';
import story from '../data/transcripts/story.json'; // the homepage's proposal, one run
type Entry = { id: string; command: string; stdout: string; stderr?: string; exit: number };
const all = new Map(([...data, ...story] as Entry[]).map((e) => [e.id, e]));
// jq over query-json's real answer, as jq printed it.
all.set('query-jq', { id: 'query-jq', command: `tabletist query 'Bookshop · dev' \\\n  'SELECT id, title, price FROM books ORDER BY id LIMIT 5' \\\n  | jq -r '.rows[] | @tsv'`, exit: 0, stdout: "1\tThe Salt Road\t18.5\n2\tA Field Guide to Fog\t24\n3\tLanterns\t12.99\n4\tThe Cartographer's Daughter\t21.75\n5\tSmall Engines\t15\n" });
export function cli(id: string, opts: { exit?: boolean; command?: string; max?: number } = {}) {
	const e = all.get(id);
	if (!e) throw new Error(`cli: no transcript ${id}`);
	let out = [e.stdout, e.stderr].filter(Boolean).map((s) => s!.replace(/\n+$/, '')).join('\n');
	if (opts.max) { const l = out.split('\n'); if (l.length > opts.max) out = [...l.slice(0, opts.max), '# …'].join('\n'); }
	// A long command is broken where a person would break it, before its SQL.
	const cmd = (c: string) => (c.length > 60 ? c.replace(/^(tabletist \w+ '[^']+') (?!\\)/, '$1 \\\n  ').replace(/ --params /, ' \\\n  --params ') : c);
	return `$ ${opts.command ?? cmd(e.command.replace(/ --format table$/, ''))}\n${out}${opts.exit ? `\n\n$ echo $?\n${e.exit}` : ''}`;
}
