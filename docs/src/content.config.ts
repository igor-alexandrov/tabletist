import { defineCollection } from 'astro:content';
import { z } from 'astro/zod';
import { glob } from 'astro/loaders';
import { docsLoader } from '@astrojs/starlight/loaders';
import { docsSchema } from '@astrojs/starlight/schema';

export const collections = {
	docs: defineCollection({ loader: docsLoader(), schema: docsSchema() }),
	// One file per release, with its notes on GitHub as its body.
	changelog: defineCollection({
		loader: glob({ pattern: '*.md', base: './src/content/changelog' }),
		schema: z.object({ version: z.string(), date: z.coerce.date(), name: z.string() }),
	}),
};
