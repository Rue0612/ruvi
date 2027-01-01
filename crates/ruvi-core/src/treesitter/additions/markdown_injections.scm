; The grammar leaves the cells of a table without links, bold and code.
((pipe_table_cell) @injection.content
  (#set! injection.language "markdown_inline"))
