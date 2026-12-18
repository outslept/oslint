//! Direct whitespace formatting for the LSP `textDocument/formatting` request.
//!
//! The reference language server maps the LSP options to Stylelint's
//! `indentation`, `no-missing-end-of-source-newline` and `no-eol-whitespace`
//! rules. Those stylistic rules are not part of the pinned Stylelint rule set
//! or of oxstyle's rule registry, so the same three options are applied here
//! without routing them through an inline Stylelint config.

use tower_lsp_server::gen_lsp_types::FormattingOptions;

/// Applies the LSP formatting options to `text`.
pub(crate) fn format_document(text: &str, options: &FormattingOptions) -> String {
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", text),
    };
    let trim_trailing = options.trim_trailing_whitespace == Some(true);
    let insert_final_newline = options.insert_final_newline == Some(true);
    let default_ending = dominant_line_ending(body);

    let mut output = String::with_capacity(text.len() + default_ending.len());
    output.push_str(bom);
    let mut depth = 0usize;
    let mut in_block_comment = false;

    for chunk in body.split_inclusive('\n') {
        let (content, line_ending) = split_line_ending(chunk);
        let trimmed_start = content.trim_start_matches([' ', '\t']);
        if trimmed_start.is_empty() {
            if !trim_trailing {
                output.push_str(content);
            }
        } else {
            let mut leading_closings = 0usize;
            if !in_block_comment {
                for character in trimmed_start.chars() {
                    if character != '}' {
                        break;
                    }
                    leading_closings += 1;
                }
            }
            let line_depth = depth.saturating_sub(leading_closings);
            let text = if trim_trailing {
                trimmed_start.trim_end_matches([' ', '\t'])
            } else {
                trimmed_start
            };
            if options.insert_spaces {
                for _ in 0..line_depth {
                    output.extend(std::iter::repeat_n(' ', options.tab_size as usize));
                }
            } else {
                for _ in 0..line_depth {
                    output.push('\t');
                }
            }
            output.push_str(text);

            let (delta, ends_in_comment) = scan_line(text, in_block_comment);
            depth = depth.saturating_add_signed(delta);
            in_block_comment = ends_in_comment;
        }
        output.push_str(line_ending);
    }

    if insert_final_newline
        && !output.is_empty()
        && !output.ends_with('\n')
        && !output.ends_with('\r')
    {
        output.push_str(default_ending);
    }
    output
}

fn split_line_ending(chunk: &str) -> (&str, &str) {
    if let Some(content) = chunk.strip_suffix("\r\n") {
        (content, "\r\n")
    } else if let Some(content) = chunk.strip_suffix('\n') {
        (content, "\n")
    } else if let Some(content) = chunk.strip_suffix('\r') {
        (content, "\r")
    } else {
        (chunk, "")
    }
}

fn dominant_line_ending(text: &str) -> &'static str {
    let bytes = text.as_bytes();
    let mut has_lf = false;
    let mut has_cr = false;
    for (index, &byte) in bytes.iter().enumerate() {
        match byte {
            b'\r' => {
                if bytes.get(index + 1) == Some(&b'\n') {
                    return "\r\n";
                }
                has_cr = true;
            }
            b'\n' => has_lf = true,
            _ => {}
        }
    }
    if has_lf {
        "\n"
    } else if has_cr {
        "\r"
    } else {
        "\n"
    }
}

/// Returns the brace depth delta and whether the line leaves a block comment open.
fn scan_line(line: &str, mut in_block_comment: bool) -> (isize, bool) {
    let mut delta = 0isize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut characters = line.chars().peekable();

    while let Some(character) = characters.next() {
        if in_block_comment {
            if character == '*' && characters.peek() == Some(&'/') {
                characters.next();
                in_block_comment = false;
            }
            continue;
        }
        if let Some(active_quote) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active_quote {
                quote = None;
            }
            continue;
        }
        match character {
            '"' | '\'' => quote = Some(character),
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                in_block_comment = true;
            }
            '/' if characters.peek() == Some(&'/') => break,
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    (delta, in_block_comment)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(
        insert_spaces: bool,
        tab_size: u32,
        insert_final_newline: Option<bool>,
        trim_trailing_whitespace: Option<bool>,
    ) -> FormattingOptions {
        FormattingOptions {
            tab_size,
            insert_spaces,
            trim_trailing_whitespace,
            insert_final_newline,
            ..FormattingOptions::default()
        }
    }

    #[test]
    fn trims_trailing_whitespace_and_inserts_the_final_newline() {
        let text = "a {  \n  color: red;  }";
        assert_eq!(
            format_document(text, &options(true, 2, Some(true), Some(true))),
            "a {\n  color: red;  }\n",
        );
        assert_eq!(
            format_document("a {}", &options(true, 2, Some(false), Some(false))),
            "a {}",
        );
        assert_eq!(
            format_document("", &options(true, 2, Some(true), Some(true))),
            "",
            "empty files do not get a newline",
        );
    }

    #[test]
    fn reindents_blocks_with_spaces_or_tabs() {
        let text = "a {\ncolor: red;\n@media print {\n.b { display: block; }\n}\n}\n";
        assert_eq!(
            format_document(text, &options(true, 2, Some(true), Some(true))),
            "a {\n  color: red;\n  @media print {\n    .b { display: block; }\n  }\n}\n",
        );
        assert_eq!(
            format_document(text, &options(false, 2, Some(true), Some(true))),
            "a {\n\tcolor: red;\n\t@media print {\n\t\t.b { display: block; }\n\t}\n}\n",
        );
    }

    #[test]
    fn ignores_braces_in_comments_and_strings_and_preserves_bom_and_crlf() {
        let text = "\u{feff}a {\r\n  content: \"{\"; /* } */\r\n  // }\r\n  color: red;   \r\n}";
        assert_eq!(
            format_document(text, &options(true, 2, Some(true), Some(true))),
            "\u{feff}a {\r\n  content: \"{\"; /* } */\r\n  // }\r\n  color: red;\r\n}\r\n",
        );
    }

    #[test]
    fn block_comments_keep_tracking_across_lines() {
        let text = "a {\n/* {\n} still comment\n*/\ncolor: red;\n}\n";
        assert_eq!(
            format_document(text, &options(true, 2, Some(true), Some(true))),
            "a {\n  /* {\n  } still comment\n  */\n  color: red;\n}\n",
        );
    }
}
