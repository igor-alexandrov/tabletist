import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { clients, display, us, workloads } from './benchmarks.mjs';

test('the published Linux comparison includes the measured clients and preserves missing data', () => {
	assert.equal(clients.length, 13);
	assert.equal(clients.filter(c => c.results.has('warm')).length, 12);
	assert.equal(clients.find(c => c.id === 'rexadb').results.size, 0);
	assert.equal(display(clients.find(c => c.id === 'sqlly'), 'loaded'), 'N/A');
	assert.equal(display(clients.find(c => c.id === 'dbeaver'), 'sqlite-10k'), '32.4 ms*');
	assert.equal(display(us, 'warm'), '93.7 ms');
	assert.equal(display(us, 'warm', 'p95'), '98.7 ms');
	assert.equal(display(us, 'idle'), '126.8 MiB');
	assert.equal(display(us, 'postgres-10k'), '12.9 ms');
	assert.equal(Math.min(...clients.map(c => c.results.get('warm')?.median ?? Infinity)), us.results.get('warm').median);
});

test('CSV and chart contain only the published workloads and verified samples', () => {
	const lines = readFileSync('public/benchmarks.csv','utf8').trim().split('\n').slice(1);
	assert.equal(lines.length, clients.reduce((n,c) => n+c.results.size,0));
	assert.equal(lines.length, 250);
	assert.deepEqual(Object.keys(workloads), ['one','1k','10k','100k','wide','sort']);
	for (const client of clients) {
		for (const [key, result] of client.results) {
			assert.ok(result.p95 >= result.median && result.median > 0);
			assert.equal(result.runs, result.unit === 'ms' ? 20 : 5);
			if (key.includes('-')) assert.ok(Object.hasOwn(workloads, key.split('-')[1]));
		}
	}
});
