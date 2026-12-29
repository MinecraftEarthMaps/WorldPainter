// SPDX-License-Identifier: GPL-3.0-or-later
//! Lower Nashorn source constants and value iteration before compiling a script (including load()).
//! Edits leave line terminators and the expression's evaluation count intact.
use std::borrow::Cow;

fn identifier(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | 128..=255)
}

fn quoted(bytes: &[u8], mut i: usize) -> usize {
    let quote = bytes[i];
    let mut class = false;
    i += 1;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        if b == b'\\' {
            i = (i + 1).min(bytes.len());
        } else if quote == b'/' && b == b'[' {
            class = true;
        } else if quote == b'/' && b == b']' {
            class = false;
        } else if b == quote && !class {
            break;
        }
    }
    i
}

// Return offsets for syntax tokens. Keep quoted strings, template literals,
// comments and regular expressions opaque, even when they contain parentheses.
fn tokens(source: &str) -> Vec<(usize, usize)> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut expression = true;
    while i < bytes.len() {
        let start = i;
        let next = bytes.get(i + 1).copied();
        match bytes[i] {
            b if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'/' if next == Some(b'/') => {
                while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                    i += 1;
                }
                continue;
            }
            b'/' if next == Some(b'*') => {
                i += 2;
                while i + 1 < bytes.len() && &bytes[i..i + 2] != b"*/" {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                continue;
            }
            b'\'' | b'"' | b'`' => i = quoted(bytes, i),
            b'/' if expression => i = quoted(bytes, i),
            b if identifier(b) => {
                while i < bytes.len() && identifier(bytes[i]) {
                    i += 1;
                }
            }
            b @ (b'+' | b'-') if next == Some(b) => i += 2,
            _ => i += 1,
        }
        expression = match &source[start..i] {
            "return" | "throw" | "case" | "in" | "typeof" | "void" | "delete" | "yield" | "new" => {
                true
            }
            ")" | "]" | "}" | "++" | "--" => false,
            _ => {
                !identifier(bytes[start])
                    && !matches!(bytes[start], b'\'' | b'"' | b'`')
                    && !(bytes[start] == b'/' && expression)
            }
        };
        out.push((start, i));
    }
    out
}

pub fn lower<'s>(source: &'s str, name: &str, base: Option<&str>) -> Cow<'s, str> {
    if !["each", "__FILE__", "__DIR__", "__LINE__"]
        .iter()
        .any(|key| source.contains(key))
    {
        return Cow::Borrowed(source);
    }
    let spans = tokens(source);
    let token = |i: usize| spans.get(i).map(|&(a, b)| &source[a..b]).unwrap_or("");
    let mut edits = vec![];
    let (mut line, mut counted) = (1usize, 0usize);
    for i in 0..spans.len() {
        // Bake locations into the defining source so callbacks invoked after
        // another load() still see their own file, directory and line number.
        if matches!(token(i), "__FILE__" | "__DIR__" | "__LINE__") {
            let prev = token(i.wrapping_sub(1));
            if matches!(prev, "." | "var" | "let" | "const" | "function")
                || (token(i + 1) == ":" && matches!(prev, "{" | ","))
            {
                continue;
            }
            let start = spans[i].0;
            line += source.as_bytes()[counted..start]
                .iter()
                .filter(|&&b| b == b'\n')
                .count();
            counted = start;
            let value = match token(i) {
                "__FILE__" => serde_json::to_string(name).unwrap(),
                "__DIR__" => serde_json::to_string(&base).unwrap(),
                _ => line.to_string(),
            };
            edits.push((spans[i], format!("({value})")));
            continue;
        }
        if token(i) != "for" || token(i + 1) != "each" || token(i + 2) != "(" {
            continue;
        }
        let mut depth = 0;
        let mut separator = None;
        for j in i + 3..spans.len() {
            match token(j) {
                "(" | "[" | "{" => depth += 1,
                ")" if depth == 0 => {
                    if let Some(k) = separator {
                        edits.push((spans[i + 1], String::new()));
                        edits.push((spans[k], " of __wpEach(".into()));
                        edits.push((spans[j], "))".into()));
                    }
                    break;
                }
                ")" | "]" | "}" if depth > 0 => depth -= 1,
                "in" if depth == 0 && separator.is_none() => separator = Some(j),
                _ => {}
            }
        }
    }
    if edits.is_empty() {
        return Cow::Borrowed(source);
    }
    edits.sort_unstable_by_key(|e| e.0);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for ((start, end), replacement) in edits {
        output.push_str(&source[cursor..start]);
        output.push_str(&replacement);
        cursor = end;
    }
    output.push_str(&source[cursor..]);
    Cow::Owned(output)
}
