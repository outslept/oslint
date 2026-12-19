local script = debug.getinfo(1, 'S').source:sub(2)
local plugin_root = vim.fs.dirname(vim.fs.dirname(vim.fn.fnamemodify(script, ':p')))
local repo_root = vim.fs.dirname(vim.fs.dirname(plugin_root))

vim.opt.runtimepath:prepend(plugin_root)
vim.cmd('filetype plugin indent on')

local tests = {}

local function test(name, fn)
  table.insert(tests, { name = name, fn = fn })
end

local function wait_for(predicate, timeout, message)
  assert(vim.wait(timeout or 5000, predicate, 50), message or 'timed out waiting for condition')
end

local function write_file(path, contents)
  local file = assert(io.open(path, 'w'))
  file:write(contents)
  file:close()
end

local function find_oxstyle()
  local env = vim.env.OXSTYLE_BIN
  if env and env ~= '' then
    assert(vim.fn.executable(env) == 1, 'OXSTYLE_BIN is not executable: ' .. env)
    return env
  end

  local executable = vim.fn.has('win32') == 1 and 'oxstyle.exe' or 'oxstyle'
  for _, directory in ipairs({ 'target/debug', 'target/release' }) do
    local candidate = repo_root .. '/' .. directory .. '/' .. executable
    if vim.fn.executable(candidate) == 1 then
      return candidate
    end
  end

  local path = vim.fn.exepath('oxstyle')
  if path ~= '' then
    return path
  end
  error('oxstyle binary not found; build target/debug/oxstyle or set OXSTYLE_BIN')
end

test('default config exposes oxstyle LSP defaults', function()
  local config = require('oxstyle.config')
  local defaults = config.default_config()
  assert(vim.deep_equal(defaults.cmd, { 'oxstyle', '--lsp' }))
  assert(vim.tbl_contains(defaults.filetypes, 'css'))
  assert(vim.tbl_contains(defaults.filetypes, 'scss'))
  assert(vim.tbl_contains(defaults.settings.validate, 'scss'))
  assert(defaults.settings.oxstyle == nil)

  local merged = config.build({
    cmd = { 'custom-oxstyle', '--lsp' },
    filetypes = { 'css' },
    settings = { validate = { 'css' } },
  })
  assert(vim.deep_equal(merged.cmd, { 'custom-oxstyle', '--lsp' }))
  assert(vim.deep_equal(merged.filetypes, { 'css' }))
  assert(vim.deep_equal(merged.settings.validate, { 'css' }))
  assert(vim.deep_equal(config.default_config().cmd, { 'oxstyle', '--lsp' }))
end)

test('setup registers oxstyle commands', function()
  require('oxstyle').setup({})
  assert(vim.fn.exists(':OxstyleFixAll') == 2)
  assert(vim.fn.exists(':OxstyleRestart') == 2)
  assert(vim.fn.exists(':OxstyleLintWorkspace') == 2)
  assert(vim.fn.exists(':OxstyleClearProblems') == 2)
end)

test('lints a buffer, applies fix-all and restarts the client', function()
  local oxstyle = require('oxstyle')
  local binary = find_oxstyle()
  local directory = vim.fn.tempname()
  vim.fn.mkdir(directory, 'p')
  write_file(directory .. '/.oxstylerc.json', '{"rules":{"color-hex-length":"short"}}')
  local source = directory .. '/a.css'
  write_file(source, 'a { color: #ffffff; }')

  oxstyle.setup({ cmd = { binary, '--lsp' } })
  vim.cmd('edit ' .. vim.fn.fnameescape(source))
  wait_for(function()
    return #vim.diagnostic.get(0) > 0
  end, 10000, 'oxstyle did not publish diagnostics')

  local diagnostic = vim.diagnostic.get(0)[1]
  assert(diagnostic.source == 'oxstyle')
  assert(diagnostic.code == 'color-hex-length')
  assert(#vim.lsp.get_clients({ name = 'oxstyle' }) >= 1)

  vim.cmd('OxstyleFixAll')
  wait_for(function()
    return vim.api.nvim_buf_get_lines(0, 0, 1, false)[1] == 'a { color: #fff; }'
  end, 5000, 'OxstyleFixAll did not apply the fix')
  wait_for(function()
    return #vim.diagnostic.get(0) == 0
  end, 5000, 'diagnostics were not cleared after fixing')

  local old_id = vim.lsp.get_clients({ name = 'oxstyle' })[1].id
  vim.cmd('OxstyleRestart')
  wait_for(function()
    local clients = vim.lsp.get_clients({ name = 'oxstyle' })
    return #clients == 1 and clients[1].id ~= old_id
  end, 5000, 'OxstyleRestart did not start a new client')

  vim.lsp.enable('oxstyle', false)
  vim.wait(1000, function()
    return #vim.lsp.get_clients({ name = 'oxstyle' }) == 0
  end, 50)
  vim.fn.delete(directory, 'rf')
end)

local failures = 0
for _, case in ipairs(tests) do
  local ok, error_message = xpcall(case.fn, debug.traceback)
  if ok then
    print('ok - ' .. case.name)
  else
    failures = failures + 1
    print('not ok - ' .. case.name)
    print(error_message)
  end
end

if failures > 0 then
  vim.cmd('cquit 1')
end
print(string.format('%d tests passed', #tests))
vim.cmd('qa!')
