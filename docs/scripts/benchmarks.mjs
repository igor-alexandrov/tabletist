// Regenerate the public subset from the two local runner summaries.
import { readFileSync, writeFileSync } from 'node:fs';

const path = (name) => new URL('../../contrib/measure/results/' + name + '/summary.csv', import.meta.url);
const output = new URL('../public/benchmarks.csv', import.meta.url);
const rows = ['client,version,engine,test,unit,runs,median,p95,scope'];
const metrics = new Map([
	['warm_window_ms', 'warm'], ['cold_window_ms', 'cold'], ['idle_total_MiB', 'idle'],
	['connected_total_MiB', 'connected'], ['loaded_total_MiB', 'loaded'],
]);
function add(name, version, engine, test, unit, n, median, p95, scope) {
	if (!(Number(median) > 0 && Number(p95) >= Number(median))) throw Error('Invalid measurement for ' + name);
	rows.push([name, version, engine, test, unit, n, Number(median).toFixed(1), Number(p95).toFixed(1), scope].join(','));
}
for (const source of ['2027-01-02', '2027-01-02-queries']) {
	// Both runners emit simple CSV with no quoting in these datasets.
	const [head, ...lines] = readFileSync(path(source), 'utf8').trim().split(/\r?\n/);
	const keys = head.split(',');
	for (const line of lines) {
		const values = line.split(',');
		if (values.length !== keys.length || line.includes('"')) throw Error('Unexpected CSV layout');
		const r = Object.fromEntries(keys.map((key, i) => [key, values[i]]));
		if (metrics.has(r.metric) && r.client !== 'Tabletist AppImage') {
			add(r.client, r.version, '', metrics.get(r.metric), r.metric.endsWith('MiB') ? 'MiB' : 'ms', r.n, r.median, r.p95, 'desktop');
		} else if (['one', '1k', '10k', '100k', 'wide', 'sort'].includes(r.case)) {
			add(r.client, r.release, r.engine, r.case, 'ms', 20, r.first_ms, r.first_ms_p95, r.review === 'page' ? 'page' : 'grid');
		}
	}
}
writeFileSync(output, rows.join('\n') + '\n');
