import assert from 'node:assert/strict';
import test from 'node:test';

import stylelint from '../../napi/src-js/index.js';

import { caseFilePath } from '../systemTestUtils.mjs';

const CASE_NUMBER = '007';

// D1: Stylelint loads TypeScript config files; oxstyle has no JavaScript runtime
// and rejects them before linting.
test('typescript_config_differs_from_stylelint_it_is_unsupported', async () => {
	await assert.rejects(
		() =>
			stylelint.lint({
				files: caseFilePath(CASE_NUMBER, 'fixtures/stylesheet.css'),
				configFile: caseFilePath(CASE_NUMBER, 'fixtures/config.ts'),
			}),
		/Unsupported config format.*use JSON or YAML/,
	);
});
