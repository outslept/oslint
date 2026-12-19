local config = require('oxstyle.config')

local M = {}

local commands_created = false

local function current_workspace_folder()
  local folder = vim.fs.root(0, config.root_markers[1])
  return folder or vim.fn.getcwd()
end

local function execute_command(command, arguments)
  for _, client in ipairs(vim.lsp.get_clients({ name = config.client_name })) do
    client:request('workspace/executeCommand', {
      command = command,
      arguments = arguments,
    }, function() end, 0)
  end
end

function M.create_commands()
  if commands_created then
    return
  end
  commands_created = true

  if vim.fn.exists(':OxstyleFixAll') == 0 then
    vim.api.nvim_create_user_command('OxstyleFixAll', function()
      M.fix_all()
    end, { desc = 'Apply all oxstyle auto-fixable problems in the current buffer' })
  end

  if vim.fn.exists(':OxstyleRestart') == 0 then
    vim.api.nvim_create_user_command('OxstyleRestart', function()
      M.restart()
    end, { desc = 'Restart oxstyle language servers' })
  end

  if vim.fn.exists(':OxstyleLintWorkspace') == 0 then
    vim.api.nvim_create_user_command('OxstyleLintWorkspace', function()
      M.lint_workspace()
    end, { desc = 'Ask oxstyle to lint all files in the workspace' })
  end

  if vim.fn.exists(':OxstyleClearProblems') == 0 then
    vim.api.nvim_create_user_command('OxstyleClearProblems', function()
      M.clear_problems()
    end, { desc = 'Clear all oxstyle-published diagnostics' })
  end
end

function M.setup(opts)
  M.create_commands()
  vim.lsp.config(config.client_name, config.build(opts))
  vim.lsp.enable(config.client_name)
end

function M.fix_all()
  vim.lsp.buf.code_action({
    context = {
      only = { config.fix_all_kind },
      diagnostics = {},
    },
    apply = true,
  })
end

function M.restart()
  vim.lsp.enable(config.client_name, false)
  vim.lsp.enable(config.client_name, true)
end

function M.lint_workspace(folder)
  if #vim.lsp.get_clients({ name = config.client_name }) == 0 then
    return
  end
  folder = folder or current_workspace_folder()
  local uri = vim.uri_from_fname(vim.fn.fnamemodify(folder, ':p'))
  execute_command(config.command_lint_files, { uri })
end

function M.clear_problems()
  execute_command(config.command_clear_all_problems, {})
end

return M
