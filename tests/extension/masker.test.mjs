import assert from 'node:assert/strict';
import test from 'node:test';
import '../../extension/masker.js';

const Masker = globalThis.KeyferryMasker;
const M = Masker.MASK;
const TOKEN = `github_pat_${'A1b2'.repeat(5)}Zz_${'c3D4'.repeat(14)}xyz`;
const OTHER = `github_pat_${'Q'.repeat(82)}`;

function link(parent, children) {
  children.forEach((child, i) => {
    child.previousSibling = children[i - 1] ?? null;
    child.nextSibling = children[i + 1] ?? null;
  });
  parent.firstChild = children[0] ?? null;
  return parent;
}
const text = (data) => ({ nodeType: 3, data, firstChild: null });
function el(attributes = {}, children = [], extra = {}) {
  const map = new Map(Object.entries(attributes));
  return link({
    nodeType: 1,
    get attributes() { return [...map].map(([name, value]) => ({ name, value })); },
    getAttribute: (name) => map.get(name) ?? null,
    setAttribute: (name, value) => map.set(name, value),
    ...extra,
  }, children);
}

test('masks text, attributes and live values together and restores them', () => {
  const code = text(`Token: ${TOKEN}.`);
  const input = el({ value: TOKEN }, [], { value: TOKEN, defaultValue: '' });
  const copy = el({ 'data-clipboard': TOKEN, 'aria-label': 'Copy' });
  const root = el({}, [el({}, [code]), input, copy]);
  const masker = new Masker();
  assert.deepEqual([...masker.scan(root)], [TOKEN]);
  assert.equal(code.data, `Token: ${M}.`);
  assert.equal(input.value, M);
  assert.equal(input.getAttribute('value'), M);
  assert.equal(copy.getAttribute('data-clipboard'), M);
  assert.equal(copy.getAttribute('aria-label'), 'Copy');
  assert.equal(masker.scan(root).size, 0);
  masker.restore(TOKEN);
  assert.equal(code.data, `Token: ${TOKEN}.`);
  assert.equal(input.value, TOKEN);
  assert.equal(copy.getAttribute('data-clipboard'), TOKEN);
});

test('joins a token split over neighbouring text nodes, whichever node changed', () => {
  for (const start of [0, 1, 2]) {
    const nodes = [text(TOKEN.slice(0, 9)), text(TOKEN.slice(9, 50)), text(TOKEN.slice(50))];
    el({}, nodes);
    const masker = new Masker();
    assert.deepEqual([...masker.scan(nodes[start])], [TOKEN]);
    assert.deepEqual(nodes.map((n) => n.data), [M, '', '']);
    masker.restore(TOKEN);
    assert.equal(nodes.map((n) => n.data).join(''), TOKEN);
    assert.equal(nodes[1].data, TOKEN.slice(9, 50));
  }
});

test('does not glue text of different elements to a token', () => {
  const root = el({}, [el({}, [text(TOKEN)]), el({}, [text('Copy')])]);
  assert.deepEqual([...new Masker().scan(root)], [TOKEN]);
});

test('leaves help text, short and embedded look-alikes alone', () => {
  for (const sample of ['github_pat_', 'github_pat_abc', `x${TOKEN}`, `github_pat_${'a'.repeat(300)}`]) {
    const node = text(sample);
    el({}, [node]);
    assert.equal(new Masker().scan(node).size, 0);
    assert.equal(node.data, sample);
  }
});

test('skips released tokens, forgets stored ones, keeps later page changes', () => {
  const a = text(TOKEN);
  const b = text(OTHER);
  const root = el({}, [el({}, [a]), el({}, [b])]);
  const masker = new Masker();
  assert.deepEqual([...masker.scan(root, new Set([OTHER]))], [TOKEN]);
  assert.equal(b.data, OTHER);
  masker.forget(TOKEN);
  masker.restore(TOKEN);
  assert.equal(a.data, M);

  const c = text(TOKEN);
  el({}, [c]);
  masker.scan(c);
  c.data = 'page moved on';
  masker.restore(TOKEN);
  assert.equal(c.data, 'page moved on');
});
