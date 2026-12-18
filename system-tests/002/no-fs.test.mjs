import { it } from 'node:test';

import stylelint from '../../napi/src-js/index.js';

import { caseCode, caseConfig, prepForSnapshot } from '../systemTestUtils.mjs';

const CASE_NUMBER = '002';

it('no-fs - invalid twbs buttons and their config', { timeout: 10000 }, async (t) => {
	t.assert.snapshot(
		prepForSnapshot(
			await stylelint.lint({
				code: await caseCode(CASE_NUMBER, 'scss'),
				config: await caseConfig(CASE_NUMBER),
				// oxstyle takes a built-in syntax name; JavaScript syntax modules are unsupported (D2).
				customSyntax: 'postcss-scss',
			}),
		),
	);
});
