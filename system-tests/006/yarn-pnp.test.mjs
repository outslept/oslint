import assert from 'node:assert/strict';
import test from 'node:test';

import stylelint from '../../napi/src-js/index.js';

import { caseFilePath } from '../systemTestUtils.mjs';

const CASE_NUMBER = '006';

// D1: the Yarn PnP fixtures load config.mjs, which oxstyle cannot read without a
// JavaScript runtime. The package-resolution scenarios cannot run against oxstyle,
// so the test pins the config rejection instead.
test('yarn_pnp_config_differs_from_stylelint_it_is_unsupported', async () => {
	await assert.rejects(
		() =>
			stylelint.lint({
				files: caseFilePath(CASE_NUMBER, 'templates/combined/stylesheet.css'),
				configFile: caseFilePath(CASE_NUMBER, 'templates/combined/config.mjs'),
			}),
		/Unsupported config format.*use JSON or YAML/,
	);
});
