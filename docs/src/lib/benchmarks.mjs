import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

export const engines = { sqlite: 'SQLite', postgres: 'PostgreSQL', mysql: 'MySQL' };
export const workloads = { one: 'SELECT 1', '1k': '1,000 rows', '10k': '10,000 rows', '100k': '100,000 rows', wide: '32 columns', sort: 'Filter and sort' };
export const desktop = { warm: 'Warm startup', cold: 'Cold startup', idle: 'Idle memory', connected: 'SQLite connected', loaded: 'SQLite with 100,000 rows' };
const names = {
	tabletist: 'Tabletist', sqlly: 'SQLly', barsql: 'BarSQL', tabularis: 'Tabularis', tablepro: 'TablePro',
	heidisql: 'HeidiSQL', 'db-browser-for-sqlite': 'DB Browser for SQLite', dbeaver: 'DBeaver CE',
	dbgate: 'DbGate', 'beekeeper-studio': 'Beekeeper Studio', tableplus: 'TablePlus', 'valentina-studio': 'Valentina Studio', rexadb: 'RexaDB',
};
const lines = readFileSync(resolve('public/benchmarks.csv'), 'utf8').trim().split('\n').slice(1);
export const clients = Object.entries(names).map(([id, name]) => {
	let version = id === 'rexadb' ? 'native-v1.3.51' : '';
	const results = new Map();
	for (const line of lines) {
		const [client, release, engine, test, unit, runs, median, p95, scope] = line.split(',');
		if (client !== name) continue;
		if (version && release !== version) throw Error('Mixed releases for ' + name);
		version = release;
		const key = engine ? engine + '-' + test : test;
		if (results.has(key)) throw Error('Duplicate ' + name + ' ' + key);
		results.set(key, { unit, runs: Number(runs), median: Number(median), p95: Number(p95), page: scope === 'page' });
	}
	return { id, name, version, results };
});
export const [us, ...others] = clients;
export function display(client, key, stat = 'median') {
	const result = client.results.get(key);
	if (!result) return 'N/A';
	return result[stat].toFixed(1) + ' ' + result.unit + (result.page ? '*' : '');
}
