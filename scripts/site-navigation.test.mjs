// Exercise the shipped script with the rendered IDs and just the DOM events it uses.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { Script } from 'node:vm';

const { anchors } = JSON.parse(readFileSync('page.json', 'utf8'));
const script = new Script(readFileSync('search.js', 'utf8'), { filename: 'search.js' });
const unity = 'rule-arch/forbidden-dependency';
const bom = 'rule-files/no-bom';

function load(hash) {
  const location = new URL(hash, 'https://example.org/docs/');
  const history = { replaceState: (_, __, url) => { location.href = new URL(url, location).href; } };
  const window = new EventTarget();
  const nodes = new Map();
  for (const { id, tag } of anchors) {
    nodes.set(id, Object.assign(new EventTarget(), {
      id, value: '', matches: name => name === tag,
      scrollIntoView() { this.scrolled = true; },
    }));
  }
  const get = id => nodes.get(id);
  // Two contrasting cards keep search and resource filters independent of catalog growth.
  Object.assign(get(unity), {
    textContent: 'Unity + C#',
    dataset: { pack: 'arch', category: 'architecture', tags: '["boundaries"]' },
    querySelector: selector => selector === '.example',
  });
  Object.assign(get(bom), {
    textContent: 'BOM',
    dataset: { pack: 'files', category: 'style', tags: '[]' },
    querySelector: selector => selector === '.fix',
  });
  const document = {
    getElementById: get,
    querySelector(selector) {
      assert.ok(selector.startsWith('#') && get(selector.slice(1)), selector);
      return get(selector.slice(1));
    },
    querySelectorAll(selector) {
      assert.equal(selector, '.rule');
      return [get(unity), get(bom)];
    },
  };
  const filters = get('filters');
  filters.reset = () => filters.dispatchEvent(new Event('reset'));
  script.runInNewContext({ window, document, location, history, URLSearchParams });
  function navigate(fragment) {
    const previous = location.hash;
    location.hash = fragment;
    if (previous !== location.hash) window.dispatchEvent(new Event('hashchange'));
  }
  function edit(id, value) {
    get(id).value = value;
    filters.dispatchEvent(new Event('input'));
  }
  return { get, location, filters, navigate, edit };
}

test('following the same guide link after filtering reveals its card again', () => {
  const { get, edit, navigate } = load(`#${unity}`);
  const card = get(unity);
  assert.ok(card.open);
  edit('show', 'fix');
  assert.ok(card.hidden);
  card.scrolled = false;
  navigate(`#${unity}`);
  assert.ok(card.open && !card.hidden && card.scrolled);
});

test('Reset clears shared filters across reload without changing other anchors', () => {
  const page = load('#rules?query=missing&show=fix');
  assert.match(page.get('count').textContent, /No matches/);
  page.filters.reset();
  assert.equal(load(page.location.hash).get('count').textContent, '2 of 2 rules');
  page.navigate('#fix-preview');
  page.filters.reset();
  assert.equal(page.location.hash, '#fix-preview');
});

test('shared results round-trip encoded text and restore on history navigation', () => {
  const { get, edit, navigate } = load('#rules');
  const selection = {
    query: 'Unity + C#', pack: 'arch', category: 'architecture', tag: 'boundaries', show: 'example',
  };
  for (const [id, value] of Object.entries(selection)) edit(id, value);
  const shared = get('share').href;
  assert.ok(!load(shared).get(unity).hidden);
  navigate(shared);
  navigate('#rules?show=fix');
  assert.ok(!get(bom).hidden && get(unity).hidden);
  navigate(shared);
  for (const [id, value] of Object.entries(selection)) assert.equal(get(id).value, value);
  assert.ok(get(bom).hidden && !get(unity).hidden);
});
