const assert = require('node:assert/strict');
const test = require('node:test');
const path = require('node:path');

const stylelint = require('../../napi/src-js/index.js');

// D1: Stylelint loads CommonJS config files; oxstyle has no JavaScript runtime
// and rejects them before linting.
test(
	'commonjs_api_and_config_differs_from_stylelint_it_is_unsupported',
	async () => {
		await assert.rejects(
			() =>
				stylelint.lint({
					files: [caseFilePath('stylesheet.css')],
					configFile: caseFilePath('config.cjs'),
				}),
			/Unsupported config format.*use JSON or YAML/,
		);
	},
	{ timeout: 20000 },
);

function caseFilePath(basename) {
	return path.join(__dirname, basename).replaceAll('\\', '/');
}
