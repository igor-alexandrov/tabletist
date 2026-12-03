// Adds the site's own Markdown transforms to Astro's Markdown processor,
// Sätteri, the way Starlight adds its asides and heading links.

import { directivesPlugin } from './directives.mjs';
import { shotsPlugin } from './shots.mjs';
import { tablesPlugin } from './tables.mjs';

export function tabletistMarkdown() {
	return {
		name: 'tabletist-markdown',
		hooks: {
			'astro:config:setup': ({ config }) => {
				const plugins = config.markdown?.processor?.options?.hastPlugins;
				const mdastPlugins = config.markdown?.processor?.options?.mdastPlugins;
				if (!Array.isArray(plugins) || !Array.isArray(mdastPlugins)) {
					throw new Error('tabletist-markdown: the Markdown processor is not Sätteri, which these transforms are written for');
				}
				// First, so that starlight-links-validator, which Starlight registers
				// earlier, sees the option rows' anchors.
				plugins.unshift(tablesPlugin, shotsPlugin);
				// First, so that the look markers are HTML before Starlight turns
				// the directives it does not know back into text.
				mdastPlugins.unshift(directivesPlugin);
			},
		},
	};
}
