if vim.g.loaded_oxstyle then
  return
end
vim.g.loaded_oxstyle = true
require('oxstyle').create_commands()
