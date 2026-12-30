// Turns a transcript into HTML. A line that starts with "$ " is a command,
// "> " its continuation; a line above a rule of ─ is a header. Nothing is
// rewritten: only colours are added.
const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
function command(s: string) {
	return esc(s)
		.replace(/('[^']*'|"[^"]*")/g, '<i class="s">$1</i>')
		.replace(/(^|\s)(--[a-z-]+)/g, '$1<i class="f">$2</i>')
		.replace(/^(tabletist(?:-cli)?)( [a-z]+)?/, '<b>$1$2</b>');
}
/** `mark` starts a line of output to point at. */
export function term(text: string, mark?: string) {
	const lines = text.replace(/^\n|\n$/g, '').split('\n');
	let sql = false; // inside a quoted argument that spans lines
	const at = mark ? lines.findIndex((l) => l.startsWith(mark)) : -1;
	if (mark && at < 0) throw new Error(`term: no line starts with ${mark}`);
	return lines.map((l, i) => {
		if (i && /\\$/.test(lines[i - 1])) return `<span class="w">${command(l)}</span>`;
		if (l.startsWith('$ ') || l === '$') {
			const c = l.slice(2);
			sql = ((c.match(/'/g) ?? []).length % 2 === 1) || ((c.match(/"/g) ?? []).length % 2 === 1);
			let h = command(c);
			if (sql) h = h.replace(/(['"])([^'"]*)$/, '<i class="s">$1$2</i>');
			return `<span class="w"><span class="p">$</span> ${h}</span>`;
		}
		if (sql) { if (/['"]/.test(l.replace(/'[^']*'(?=.*['"])/g, ''))) sql = false; return `<i class="s">${esc(l)}</i>`; }
		if (/^\s*#/.test(l)) return `<i class="c">${esc(l)}</i>`;
		if (/^[─┼]+$/.test(l)) return `<i class="c">${l}</i>`;
		if (/^[─┼]+$/.test(lines[i + 1] ?? '')) return `<b class="h">${esc(l).replace(/│/g, '<i class="c">│</i>')}</b>`;
		if (/^tabletist: /.test(l)) return `<i class="e w">${esc(l)}</i>`;
		if (/^\(.*(row|ms|match)/.test(l)) return `<i class="c w">${esc(l)}</i>`;
		if (/^[A-Z{].{60,}[.}]$/.test(l)) return `<i class="w">${esc(l)}</i>`;
		if (/^[a-z]+(_[a-z]+)*$/.test(l) && / {2,}/.test(lines[i - 1] ?? '') && !/│/.test(lines[i - 1]) || /^(rows_written|database_code)$/.test(l)) return `<i class="c">${l}</i>`;
		return esc(l).replace(/│/g, '<i class="c">│</i>').replace(/•••/g, '<i class="m">•••</i>')
			.replace(/^([\w ]+?) {2,}(?=[^\s│])/, (m) => `<i class="c">${m}</i>`)
			.replace(/(&quot;|")([a-z_]+)("|&quot;)(?=:)/g, '<i class="k">"$2"</i>');
	}).map((h, i) => (i === at ? `<mark>${h}</mark>` : h)).join('\n');
}
/** The commands of a transcript alone, for the copy button. */
export const commands = (text: string) => {
	const out: string[] = []; let open = false;
	for (const l of text.replace(/^\n/, '').split('\n')) {
		if (l.startsWith('$ ')) { out.push(l.slice(2)); open = /\\$/.test(l) || (l.match(/'/g) ?? []).length % 2 === 1; }
		else if (open && /\\$/.test(out[out.length - 1])) { out.push(l); open = /\\$/.test(l); }
		else if (open) { out.push(l); if ((l.match(/'/g) ?? []).length % 2 === 1) open = false; }
	}
	return out.join('\n');
};
