import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const schema = JSON.parse(
  readFileSync(new URL('../configuration_schema.json', import.meta.url), 'utf8'),
)

test('ships a documented config schema for all built-in rules', () => {
  assert.equal(schema.$schema, 'http://json-schema.org/draft-07/schema#')
  assert.equal(schema.additionalProperties, false)
  assert.equal(schema.properties.$schema.type, 'string')
  assert.match(schema.properties.$schema.description, /configuration_schema\.json/)

  for (const key of [
    '$schema',
    '$import',
    'extends',
    'plugins',
    'ignoreFiles',
    'rules',
    'overrides',
    'languageOptions',
    'referenceFiles',
  ]) {
    assert.ok(schema.properties[key], key)
  }

  const rules = schema.definitions.Rules
  assert.equal(Object.keys(rules.properties).length, 234)
  assert.deepEqual(rules.properties['color-hex-length'].anyOf[1], {
    type: 'string',
    enum: ['short', 'long'],
  })
  assert.match(
    rules.properties['scss/at-else-empty-line-before'].description,
    /not typed in this schema/,
  )
  assert.deepEqual(schema.definitions.ConfigOverride.required, ['files'])
  assert.equal(schema.definitions.ConfigOverride.properties.$schema, undefined)
})
