local M = {}

M.client_name = 'oxstyle'
M.fix_all_kind = 'source.fixAll.oxstyle'
M.command_lint_files = 'oxstyle.lintFiles'
M.command_clear_all_problems = 'oxstyle.clearAllProblems'

M.default_filetypes = {
  'css',
  'scss',
  'less',
  'sass',
  'postcss',
  'sugarss',
}

M.root_markers = {
  {
    '.oxstylerc',
    '.oxstylerc.json',
    '.oxstylerc.yaml',
    '.oxstylerc.yml',
    'oxstyle.config.js',
    'oxstyle.config.cjs',
    'oxstyle.config.mjs',
    'oxstyle.config.ts',
    '.oxstyleignore',
    '.stylelintrc',
    '.stylelintrc.json',
    '.stylelintrc.yaml',
    '.stylelintrc.yml',
    'stylelint.config.js',
    'stylelint.config.cjs',
    'stylelint.config.mjs',
    'stylelint.config.ts',
    '.stylelintignore',
    'package.json',
    '.git',
  },
}

M.default_validate = {
  'css',
  'postcss',
  'scss',
  'less',
  'sass',
  'sugarss',
}

function M.default_config()
  return {
    cmd = { 'oxstyle', '--lsp' },
    filetypes = vim.deepcopy(M.default_filetypes),
    root_markers = vim.deepcopy(M.root_markers),
    settings = {
      validate = vim.deepcopy(M.default_validate),
    },
  }
end

function M.build(opts)
  local config = M.default_config()
  if opts == nil then
    return config
  end
  return vim.tbl_deep_extend('force', config, vim.deepcopy(opts))
end

return M
