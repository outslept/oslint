import { it } from 'node:test';

import stylelint from '../../napi/src-js/index.js';

import { caseConfigFile, caseFiles, prepForSnapshot } from '../systemTestUtils.mjs';

const CASE_NUMBER = '002';

it('fs - invalid twbs buttons and their config', { timeout: 10000 }, async (t) => {
	t.assert.snapshot(
		prepForSnapshot(
			await stylelint.lint({
				files: caseFiles(CASE_NUMBER),
				configFile: caseConfigFile(CASE_NUMBER),
				// oxstyle takes a built-in syntax name; JavaScript syntax modules are unsupported (D2).
				customSyntax: 'postcss-scss',
			}),
		),
	);
});
