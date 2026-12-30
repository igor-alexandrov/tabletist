// Text about a feature that main has and no release does. An element whose
// class has `today-only` is for readers of the latest release, one with
// `next-only` for the time after the next. Only the side that is true now is
// published: src/middleware.ts drops the other from every page.

const VOID = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'source', 'track', 'wbr']);
const TAG = /<(\/?)([a-zA-Z][\w-]*)((?:"[^"]*"|'[^']*'|[^>"'])*)>/g;

/** Drops each element of `html` that has the class `name`, with what is in it. */
export function without(html, name) {
	const has = new RegExp(`\\sclass=(["'])(?:[^"']*\\s)?${name}(?:\\s[^"']*)?\\1`);
	let out = '';
	let from = 0;
	let open = null; // the element being dropped: its tag and how deep we are in it
	for (const tag of html.matchAll(TAG)) {
		const [text, slash, tagName, attributes] = tag;
		const element = tagName.toLowerCase();
		const alone = VOID.has(element) || attributes.endsWith('/');
		if (open) {
			if (element !== open.element || alone) continue;
			open.depth += slash ? -1 : 1;
			if (open.depth === 0) {
				from = tag.index + text.length;
				open = null;
			}
		} else if (!slash && has.test(attributes)) {
			out += html.slice(from, tag.index);
			from = tag.index + text.length;
			if (!alone) open = { element, depth: 1 };
		}
	}
	if (open) throw new Error(`release: a <${open.element} class="${name}"> is not closed`);
	return out + html.slice(from);
}
