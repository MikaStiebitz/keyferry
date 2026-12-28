// The background script says its own version, because the manifest may be newer.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';

const read = (name) => fs.readFileSync(path.resolve(import.meta.dirname, '../..', name), 'utf8');

test('all parts carry the same version', () => {
  const { version } = JSON.parse(read('extension/manifest.json'));
  assert.equal(read('extension/background.js').match(/^const VERSION = '(.+)';$/m)?.[1], version);
  assert.equal(read('Cargo.toml').match(/^version = "(.+)"$/m)?.[1], version);
});
