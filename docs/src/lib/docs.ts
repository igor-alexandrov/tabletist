import { getCollection } from 'astro:content';
import { sidebar } from '../sidebar.mjs';
export async function docsNav() {
	const all = new Map((await getCollection('docs')).map((p) => [p.id, p]));
	return sidebar.map((g: any) => ({ label: g.label as string, pages: (g.items as string[]).map((id) => ({ id, title: all.get(id)!.data.title, text: all.get(id)!.data.description ?? '' })) }));
}
