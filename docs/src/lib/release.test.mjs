import assert from 'node:assert/strict';
import { test } from 'node:test';
import { without } from './release.mjs';

test('drops an element with what is in it, nested ones of its kind too', () => {
	assert.equal(without('<p>a</p><div class="x next-only y"><div>b</div>c</div><p>d</p>', 'next-only'), '<p>a</p><p>d</p>');
});

test('leaves other classes and the words alone', () => {
	const html = '<p class="not-next-only">a</p><p class="today-only">b</p><p>next-only</p>';
	assert.equal(without(html, 'next-only'), html);
});

test('reads past a > in an attribute and an element with no end', () => {
	assert.equal(without('<p title="a > b" class="next-only">c<br><img alt="">d</p>e', 'next-only'), 'e');
	assert.equal(without('a<img class="next-only" alt="b">c', 'next-only'), 'ac');
});

test('says so when an element is not closed', () => {
	assert.throws(() => without('<p class="next-only">a', 'next-only'), /not closed/);
});
