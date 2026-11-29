'use strict';

// Run with Node.js and the Ajv 8.20.0 Draft 2020-12 entry point installed in a scratch directory.
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join, resolve } = require('node:path');

const entry = process.argv[2];
assert(entry, 'Usage: node tests/check-schemas.cjs <path-to-ajv/dist/2020.js>');
const Ajv2020 = require(resolve(entry)).default;
const ajv = new Ajv2020({ allErrors: true });
const schemaRoot = join(__dirname, '..', 'spec', '1.0');
const fixtures = join(__dirname, 'fixtures');
const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const validators = new Map(['manifest', 'document', 'integrity'].map((name) => [
  name,
  ajv.compile(readJson(join(schemaRoot, name + '.schema.json'))),
]));

const corpus = readJson(join(fixtures, 'schema-conformance.json'));
for (const { name, schema, schema_accepts, input } of corpus.cases) {
  const validate = validators.get(schema);
  assert(validate, 'Unknown schema in ' + name);
  let value;
  switch (input.type) {
    case 'json':
      value = input.value;
      break;
    case 'raw':
      value = JSON.parse(input.value);
      break;
    case 'fixture':
      value = readJson(join(fixtures, input.value));
      break;
    default:
      throw new Error('Unknown fixture input type in ' + name);
  }
  assert.equal(validate(value), schema_accepts, `${name}: ${ajv.errorsText(validate.errors)}`);
}
console.log(`Draft 2020-12 conformance passed for ${corpus.cases.length} cases`);

const profile11 = join(__dirname, '..', 'spec', '1.1');
const manifest10 = validators.get('manifest');
const integrity10 = validators.get('integrity');
const manifest11 = ajv.compile(readJson(join(profile11, 'manifest.schema.json')));
const integrity11 = ajv.compile(readJson(join(profile11, 'integrity.schema.json')));
const cadEntry = {
  id: 'design',
  kind: 'cad',
  schema_version: '22',
  path: 'design.circad',
  extensions: { 'cirnet.representation': 'cad-container' },
};
const manifest = {
  format: 'cirnet.project',
  format_version: '1.1',
  project_id: 'cad-fixture',
  name: 'CAD fixture',
  domains: ['mechanical'],
  documents: [cadEntry],
};
assert.equal(manifest11(manifest), true, ajv.errorsText(manifest11.errors));
assert.equal(manifest10(manifest), false);
assert.equal(manifest11({ ...manifest, documents: [{ ...cadEntry, kind: 'schematic' }] }), false);
assert.equal(manifest11({ ...manifest, documents: [{ ...cadEntry, path: 'design.CIRCAD' }] }), false);
const inventory = {
  format: 'cirnet.package',
  format_version: '1.1',
  algorithm: 'sha256',
  entries: { 'project.cirproj': { bytes: 10, sha256: 'a'.repeat(64) } },
};
assert.equal(integrity11(inventory), true, ajv.errorsText(integrity11.errors));
assert.equal(integrity10(inventory), false);
assert.equal(integrity11({ ...inventory, entries: {} }), false);
console.log('Draft 2020-12 conformance passed for 7 additional Profile 1.1 assertions');

const cad11 = ajv.compile(readJson(join(profile11, 'cad-container.schema.json')));
const cadMetadata = {
  format: 'cirnet.cad-container',
  format_version: '1.0',
  schema: { format: 'solidcraft', version: '22' },
  document_sha256: 'b'.repeat(64),
  required_blobs: [{ sha256: 'a'.repeat(64), encoding: 'brep', bytes: 1 }],
};
assert.equal(cad11(cadMetadata), true, ajv.errorsText(cad11.errors));
assert.equal(cad11({ ...cadMetadata, extra_from_future: {} }), true);
assert.equal(cad11({ ...cadMetadata, format_version: '2.0' }), false);
assert.equal(cad11({ ...cadMetadata, required_blobs: [{ ...cadMetadata.required_blobs[0], encoding: 'BREP' }] }), false);
console.log('Draft 2020-12 conformance passed for 4 CAD container metadata assertions');

const engineering = join(__dirname, '..', 'spec', 'engineering');
const drafts = {
  library: { namespace: 'demo.parts', version: '1.0.0', name: 'Test library', symbols: [], footprints: [], components: [] },
  schematic: { sheets: [{ id: 'root', name: 'Main' }], instances: [], points: [], nets: [], wires: [] },
  assembly: { name: 'Test assembly', instances: [] },
};
for (const [kind, payload] of Object.entries(drafts)) {
  const validate = ajv.compile(readJson(join(engineering, `cirnet-${kind}-1.0.schema.json`)));
  assert.equal(validate(payload), true, ajv.errorsText(validate.errors));
  assert.equal(validate({ ...payload, extensions: { 'demo.extra': [3, false] } }), true);
  assert.equal(validate({ ...payload, extensions: { unqualified: true } }), false);
  assert.equal(validate({ ...payload, unknown: true }), false);
  const authored = ajv.compile(readJson(join(engineering, `cirnet-${kind}-1.1.schema.json`)));
  assert.equal(authored({ [kind]: payload }), true, ajv.errorsText(authored.errors));
  assert.equal(authored(payload), false);
  assert.equal(validate({ [kind]: payload }), false);
}
console.log('Draft 2020-12 conformance passed for 21 engineering payload assertions');
