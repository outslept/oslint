//! YAML to JSON conversion for config files.
//!
//! The parser produces a span-faithful AST without cooked scalar values. This
//! module turns that AST into `serde_json::Value` using the YAML 1.2 core schema
//! for plain scalars and JSON's value types.

use std::collections::HashMap;

use oxc_yaml_parser::{
    Allocator, Parser, Span,
    ast::{
        BlockScalar, Chomping, Content, Document, FlowSequenceEntry, MappingItem, Node,
        SequenceItem,
    },
};
use serde_json::{Map, Number, Value};

/// Parses one YAML document into a JSON value.
pub(super) fn parse_yaml(text: &str) -> Result<Value, String> {
    let allocator = Allocator::default();
    let parser = Parser::new(&allocator, text);
    let root = parser.parse().map_err(|error| error.to_string())?;
    if root.children.len() > 1 {
        return Err(
            "deserializing from YAML containing more than one document is not supported".to_owned(),
        );
    }
    let Some(document) = root.children.first() else {
        return Ok(Value::Null);
    };
    let mut converter = Converter {
        source: text,
        anchors: HashMap::new(),
    };
    converter.document(document)
}

struct Converter<'s> {
    source: &'s str,
    anchors: HashMap<String, Value>,
}

impl Converter<'_> {
    fn document(&mut self, document: &Document<'_>) -> Result<Value, String> {
        match document.body.content.as_deref() {
            Some(node) => self.node(node),
            None => Ok(Value::Null),
        }
    }

    fn node(&mut self, node: &Node<'_>) -> Result<Value, String> {
        let tag = node.props.tag.map(|tag| tag.span.slice(self.source));
        let value = match &node.content {
            Content::Plain(plain) => self.plain(plain.span, plain.multiline, tag)?,
            Content::QuoteSingle(quote) => Value::String(self.single_quoted(quote.span)),
            Content::QuoteDouble(quote) => Value::String(self.double_quoted(quote.span)?),
            Content::BlockLiteral(block) => Value::String(self.block_scalar(block, false)),
            Content::BlockFolded(block) => Value::String(self.block_scalar(block, true)),
            Content::Mapping(mapping) => self.mapping(&mapping.children)?,
            Content::FlowMapping(mapping) => self.mapping(&mapping.children)?,
            Content::Sequence(sequence) => self.sequence(&sequence.children)?,
            Content::FlowSequence(sequence) => self.flow_sequence(&sequence.children)?,
            Content::Alias(alias) => {
                let name = alias.span.slice(self.source);
                let name = name.strip_prefix('*').unwrap_or(name);
                return self
                    .anchors
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("unknown YAML alias `*{name}`"));
            }
        };
        if let Some(anchor) = node.props.anchor {
            let name = anchor.span.slice(self.source);
            let name = name.strip_prefix('&').unwrap_or(name);
            self.anchors.insert(name.to_owned(), value.clone());
        }
        Ok(value)
    }

    fn mapping(&mut self, items: &[MappingItem<'_>]) -> Result<Value, String> {
        let mut map = Map::new();
        for item in items {
            let Some(key_node) = item.key_content() else {
                return Err("YAML mapping key is missing".to_owned());
            };
            let key_value = self.node(key_node)?;
            let key = match key_value {
                Value::String(key) => key,
                Value::Null => "null".to_owned(),
                Value::Bool(value) => value.to_string(),
                Value::Number(value) => value.to_string(),
                _ => return Err("YAML mapping keys must be scalars".to_owned()),
            };
            let value = match item.value_content() {
                Some(node) => self.node(node)?,
                None => Value::Null,
            };
            if key == "<<" {
                merge_into(&mut map, value)?;
            } else {
                map.insert(key, value);
            }
        }
        Ok(Value::Object(map))
    }

    fn sequence(&mut self, items: &[SequenceItem<'_>]) -> Result<Value, String> {
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            values.push(match item.content.as_deref() {
                Some(node) => self.node(node)?,
                None => Value::Null,
            });
        }
        Ok(Value::Array(values))
    }

    fn flow_sequence(&mut self, items: &[FlowSequenceEntry<'_>]) -> Result<Value, String> {
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            values.push(match item {
                FlowSequenceEntry::Item(node) => self.node(node)?,
                FlowSequenceEntry::Pair(pair) => {
                    let mut map = Map::new();
                    if let Some(key_node) = pair.key_content() {
                        let key = match self.node(key_node)? {
                            Value::String(key) => key,
                            Value::Null => "null".to_owned(),
                            Value::Bool(value) => value.to_string(),
                            Value::Number(value) => value.to_string(),
                            _ => return Err("YAML mapping keys must be scalars".to_owned()),
                        };
                        let value = match pair.value_content() {
                            Some(node) => self.node(node)?,
                            None => Value::Null,
                        };
                        map.insert(key, value);
                    }
                    Value::Object(map)
                }
            });
        }
        Ok(Value::Array(values))
    }

    fn plain(&self, span: Span, multiline: bool, tag: Option<&str>) -> Result<Value, String> {
        let raw = span.slice(self.source);
        let text = if multiline {
            fold_plain(raw)
        } else {
            raw.trim().to_owned()
        };
        if matches!(tag, Some("!!str" | "!<tag:yaml.org,2002:str>")) {
            return Ok(Value::String(text));
        }
        if let Some(boolean) = parse_bool(&text, tag) {
            return Ok(Value::Bool(boolean));
        }
        if is_null(&text, tag) {
            return Ok(Value::Null);
        }
        if let Some(value) = parse_number(&text, tag) {
            return Ok(value);
        }
        Ok(Value::String(text))
    }

    fn single_quoted(&self, span: Span) -> String {
        let raw = span.slice(self.source);
        let inner = raw.strip_prefix('\'').unwrap_or(raw);
        let inner = inner.strip_suffix('\'').unwrap_or(inner);
        let text = if inner.contains('\n') || inner.contains('\r') {
            fold_quoted(inner)
        } else {
            inner.to_owned()
        };
        text.replace("''", "'")
    }

    fn double_quoted(&self, span: Span) -> Result<String, String> {
        let raw = span.slice(self.source);
        let inner = raw.strip_prefix('"').unwrap_or(raw);
        let inner = inner.strip_suffix('"').unwrap_or(inner);
        unescape_double_quoted(inner)
    }

    fn block_scalar(&self, block: &BlockScalar, folded: bool) -> String {
        let content = Span::new(block.content_start, block.content_end).slice(self.source);
        let indent = block.content_indent as usize;
        let mut lines: Vec<String> = Vec::new();
        for line in content.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let without_indent = if line.len() >= indent
                && line.as_bytes()[..indent]
                    .iter()
                    .all(u8::is_ascii_whitespace)
            {
                &line[indent..]
            } else {
                line.trim_start_matches(' ')
            };
            lines.push(without_indent.to_owned());
        }
        let mut text = if folded {
            fold_block_lines(&lines)
        } else {
            lines.join("\n")
        };
        let trailing_breaks = self.source[block.content_end as usize..block.span.end as usize]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        match block.chomping {
            Chomping::Strip => {}
            Chomping::Clip => {
                if !text.is_empty() {
                    text.push('\n');
                }
            }
            Chomping::Keep => {
                for _ in 0..trailing_breaks {
                    text.push('\n');
                }
            }
        }
        text
    }
}

fn merge_into(map: &mut Map<String, Value>, value: Value) -> Result<(), String> {
    match value {
        Value::Object(source) => {
            for (key, value) in source {
                map.entry(key).or_insert(value);
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                merge_into(map, item)?;
            }
            Ok(())
        }
        _ => Err("YAML merge key must map to a mapping or a sequence of mappings".to_owned()),
    }
}

fn fold_plain(raw: &str) -> String {
    let lines: Vec<&str> = raw
        .split('\n')
        .map(|line| line.trim_end_matches('\r').trim())
        .collect();
    fold_lines(&lines)
}

fn fold_quoted(raw: &str) -> String {
    let lines: Vec<&str> = raw
        .split('\n')
        .map(|line| line.trim_end_matches('\r').trim())
        .collect();
    fold_lines(&lines)
}

fn fold_lines(lines: &[&str]) -> String {
    let mut out = String::new();
    let mut pending_breaks = 0usize;
    for line in lines {
        if line.is_empty() {
            pending_breaks += 1;
            continue;
        }
        if out.is_empty() {
            for _ in 0..pending_breaks {
                out.push('\n');
            }
        } else if pending_breaks == 0 {
            out.push(' ');
        } else {
            for _ in 0..pending_breaks {
                out.push('\n');
            }
        }
        out.push_str(line);
        pending_breaks = 0;
    }
    out
}

fn fold_block_lines(lines: &[String]) -> String {
    let mut out = String::new();
    let mut pending_breaks = 0usize;
    let mut previous_more_indented = false;
    let mut first = true;
    for line in lines {
        if line.is_empty() {
            pending_breaks += 1;
            continue;
        }
        let more_indented = line.starts_with([' ', '\t']);
        if first {
            for _ in 0..pending_breaks {
                out.push('\n');
            }
            first = false;
        } else if pending_breaks == 0 && !more_indented && !previous_more_indented {
            out.push(' ');
        } else {
            for _ in 0..pending_breaks.max(1) {
                out.push('\n');
            }
        }
        out.push_str(line);
        pending_breaks = 0;
        previous_more_indented = more_indented;
    }
    out
}

fn parse_bool(text: &str, tag: Option<&str>) -> Option<bool> {
    match tag {
        Some("!!bool" | "!<tag:yaml.org,2002:bool>") => {}
        Some(_) => return None,
        None => {}
    }
    match text {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

fn is_null(text: &str, tag: Option<&str>) -> bool {
    if matches!(tag, Some("!!null" | "!<tag:yaml.org,2002:null>")) {
        return true;
    }
    if matches!(text, "" | "~" | "null" | "Null" | "NULL") {
        return true;
    }
    false
}

fn parse_number(text: &str, tag: Option<&str>) -> Option<Value> {
    let forced_int = matches!(tag, Some("!!int" | "!<tag:yaml.org,2002:int>"));
    let forced_float = matches!(tag, Some("!!float" | "!<tag:yaml.org,2002:float>"));
    if tag.is_some() && !forced_int && !forced_float {
        return None;
    }
    let cleaned = text.replace('_', "");
    if !forced_float && let Some(value) = parse_integer(&cleaned) {
        return Some(value);
    }
    if forced_int {
        return cleaned
            .parse::<i64>()
            .ok()
            .map(|value| Value::Number(Number::from(value)));
    }
    let value = cleaned.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    Number::from_f64(value).map(Value::Number)
}

fn parse_integer(text: &str) -> Option<Value> {
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'+') => (1i64, &text[1..]),
        Some(b'-') => (-1i64, &text[1..]),
        _ => (1i64, text),
    };
    if digits.is_empty() {
        return None;
    }
    let (radix, digits) = if let Some(rest) = digits.strip_prefix("0x") {
        (16, rest)
    } else if let Some(rest) = digits.strip_prefix("0o") {
        (8, rest)
    } else if let Some(rest) = digits.strip_prefix("0b") {
        (2, rest)
    } else {
        (10, digits)
    };
    if radix == 10 && digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    let value = i64::from_str_radix(digits, radix).ok()?;
    if sign < 0 {
        value.checked_neg().map(Number::from).map(Value::Number)
    } else {
        Some(Value::Number(Number::from(value)))
    }
}

fn unescape_double_quoted(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            let Some(escape) = chars.next() else {
                return Err("unterminated escape in YAML double-quoted scalar".to_owned());
            };
            match escape {
                '0' => out.push('\0'),
                'a' => out.push('\u{7}'),
                'b' => out.push('\u{8}'),
                't' | '\t' => out.push('\t'),
                'n' => out.push('\n'),
                'v' => out.push('\u{b}'),
                'f' => out.push('\u{c}'),
                'r' => out.push('\r'),
                'e' => out.push('\u{1b}'),
                ' ' => out.push(' '),
                '"' => out.push('"'),
                '/' => out.push('/'),
                '\\' => out.push('\\'),
                'N' => out.push('\u{85}'),
                '_' => out.push('\u{a0}'),
                'L' => out.push('\u{2028}'),
                'P' => out.push('\u{2029}'),
                'x' => out.push(parse_hex(&mut chars, 2)?),
                'u' => out.push(parse_hex(&mut chars, 4)?),
                'U' => out.push(parse_hex(&mut chars, 8)?),
                '\n' => {
                    while chars.peek().is_some_and(|c| c.is_whitespace()) {
                        chars.next();
                    }
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    while chars.peek().is_some_and(|c| c.is_whitespace()) {
                        chars.next();
                    }
                }
                other => return Err(format!("unsupported YAML escape `\\{other}`")),
            }
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn parse_hex(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    len: usize,
) -> Result<char, String> {
    let mut value = 0u32;
    for _ in 0..len {
        let Some(ch) = chars.next() else {
            return Err("short hex escape in YAML double-quoted scalar".to_owned());
        };
        let digit = ch
            .to_digit(16)
            .ok_or_else(|| "invalid hex escape in YAML double-quoted scalar".to_owned())?;
        value = value
            .checked_mul(16)
            .and_then(|value| value.checked_add(digit))
            .ok_or_else(|| "hex escape out of range in YAML double-quoted scalar".to_owned())?;
    }
    char::from_u32(value).ok_or_else(|| "invalid Unicode scalar in YAML escape".to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_yaml;

    #[test]
    fn scalars_and_collections() {
        let value = parse_yaml(
            "name: oxstyle\nenabled: true\ncount: 4\nratio: 0.5\nnothing: null\nlist:\n  - one\n  - 2\nmap:\n  nested: yes\n",
        )
        .expect("parses");
        assert_eq!(
            value,
            json!({
                "name": "oxstyle",
                "enabled": true,
                "count": 4,
                "ratio": 0.5,
                "nothing": null,
                "list": ["one", 2],
                "map": {"nested": "yes"},
            })
        );
    }

    #[test]
    fn quoted_and_block_scalars() {
        let value = parse_yaml(
            "single: 'it''s'\ndouble: \"line\\nnext\"\nplain: one\n  two\nliteral: |\n  a\n  b\nfolded: >\n  a\n  b\n",
        )
        .expect("parses");
        assert_eq!(value["single"], "it's");
        assert_eq!(value["double"], "line\nnext");
        assert_eq!(value["plain"], "one two");
        assert_eq!(value["literal"], "a\nb\n");
        assert_eq!(value["folded"], "a b\n");
    }

    #[test]
    fn comments_and_anchors() {
        let value = parse_yaml(
            "# comment\nbase: &base\n  color: red\ncopy: *base\nmerged:\n  <<: *base\n  width: 1px\n",
        )
        .expect("parses");
        assert_eq!(value["copy"], json!({"color": "red"}));
        assert_eq!(value["merged"], json!({"color": "red", "width": "1px"}));
    }

    #[test]
    fn empty_and_invalid_documents() {
        assert_eq!(
            parse_yaml("# nothing here\n").expect("parses"),
            serde_json::Value::Null
        );
        assert!(parse_yaml("rules: [unterminated\n").is_err());
        assert!(parse_yaml("a: 1\n---\nb: 2\n").is_err());
    }
}
