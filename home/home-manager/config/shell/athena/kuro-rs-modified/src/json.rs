// Minimal JSON support. Kuro has no crate dependencies (it is compiled with a
// bare `rustc` invocation), but it needs to read `nixos-rebuild
// list-generations --json` and `flake.lock`, and to emit `--json` output.

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Number(value) if *value >= 0.0 => Some(*value as u64),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(entries) => Some(entries),
            _ => None,
        }
    }
}

/// Escape a string for use inside a JSON string literal.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn string(text: &str) -> String {
    format!("\"{}\"", escape(text))
}

impl Json {
    /// Serialize. `indent` of `None` produces compact output.
    pub fn render(&self, indent: Option<usize>) -> String {
        let mut out = String::new();
        self.write(&mut out, indent, 0);
        out
    }

    fn write(&self, out: &mut String, indent: Option<usize>, depth: usize) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Number(value) => {
                if value.fract() == 0.0 && value.abs() < 1e15 {
                    out.push_str(&format!("{}", *value as i64));
                } else {
                    out.push_str(&format!("{value}"));
                }
            }
            Json::String(value) => out.push_str(&string(value)),
            Json::Array(values) => {
                if values.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    if let Some(width) = indent {
                        out.push('\n');
                        out.push_str(&" ".repeat(width * (depth + 1)));
                    }
                    value.write(out, indent, depth + 1);
                }
                if let Some(width) = indent {
                    out.push('\n');
                    out.push_str(&" ".repeat(width * depth));
                }
                out.push(']');
            }
            Json::Object(entries) => {
                if entries.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push('{');
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    if let Some(width) = indent {
                        out.push('\n');
                        out.push_str(&" ".repeat(width * (depth + 1)));
                    }
                    out.push_str(&string(key));
                    out.push(':');
                    if indent.is_some() {
                        out.push(' ');
                    }
                    value.write(out, indent, depth + 1);
                }
                if let Some(width) = indent {
                    out.push('\n');
                    out.push_str(&" ".repeat(width * depth));
                }
                out.push('}');
            }
        }
    }
}

pub fn parse(input: &str) -> Result<Json, String> {
    let bytes = input.as_bytes();
    let mut cursor = 0usize;
    let value = parse_value(bytes, &mut cursor, 0)?;
    skip_ws(bytes, &mut cursor);
    if cursor != bytes.len() {
        return Err(format!("trailing data at byte {cursor}"));
    }
    Ok(value)
}

fn skip_ws(bytes: &[u8], cursor: &mut usize) {
    while *cursor < bytes.len() && matches!(bytes[*cursor], b' ' | b'\t' | b'\n' | b'\r') {
        *cursor += 1;
    }
}

fn parse_value(bytes: &[u8], cursor: &mut usize, depth: usize) -> Result<Json, String> {
    if depth > 128 {
        return Err("nesting too deep".into());
    }
    skip_ws(bytes, cursor);
    let Some(byte) = bytes.get(*cursor).copied() else {
        return Err("unexpected end of input".into());
    };
    match byte {
        b'n' => {
            expect_literal(bytes, cursor, b"null")?;
            Ok(Json::Null)
        }
        b't' => {
            expect_literal(bytes, cursor, b"true")?;
            Ok(Json::Bool(true))
        }
        b'f' => {
            expect_literal(bytes, cursor, b"false")?;
            Ok(Json::Bool(false))
        }
        b'"' => Ok(Json::String(parse_string(bytes, cursor)?)),
        b'[' => {
            *cursor += 1;
            let mut values = Vec::new();
            loop {
                skip_ws(bytes, cursor);
                match bytes.get(*cursor) {
                    Some(b']') => {
                        *cursor += 1;
                        break;
                    }
                    Some(_) => {
                        values.push(parse_value(bytes, cursor, depth + 1)?);
                        skip_ws(bytes, cursor);
                        match bytes.get(*cursor) {
                            Some(b',') => *cursor += 1,
                            Some(b']') => {
                                *cursor += 1;
                                break;
                            }
                            _ => return Err(format!("expected ',' or ']' at byte {cursor}")),
                        }
                    }
                    None => return Err("unterminated array".into()),
                }
            }
            Ok(Json::Array(values))
        }
        b'{' => {
            *cursor += 1;
            let mut entries = Vec::new();
            loop {
                skip_ws(bytes, cursor);
                match bytes.get(*cursor) {
                    Some(b'}') => {
                        *cursor += 1;
                        break;
                    }
                    Some(b'"') => {
                        let key = parse_string(bytes, cursor)?;
                        skip_ws(bytes, cursor);
                        if bytes.get(*cursor) != Some(&b':') {
                            return Err(format!("expected ':' at byte {cursor}"));
                        }
                        *cursor += 1;
                        let value = parse_value(bytes, cursor, depth + 1)?;
                        entries.push((key, value));
                        skip_ws(bytes, cursor);
                        match bytes.get(*cursor) {
                            Some(b',') => *cursor += 1,
                            Some(b'}') => {
                                *cursor += 1;
                                break;
                            }
                            _ => return Err(format!("expected ',' or '}}' at byte {cursor}")),
                        }
                    }
                    _ => return Err(format!("expected object key at byte {cursor}")),
                }
            }
            Ok(Json::Object(entries))
        }
        b'-' | b'0'..=b'9' => parse_number(bytes, cursor),
        other => Err(format!("unexpected byte '{}' at {}", other as char, cursor)),
    }
}

fn expect_literal(bytes: &[u8], cursor: &mut usize, literal: &[u8]) -> Result<(), String> {
    if bytes[*cursor..].starts_with(literal) {
        *cursor += literal.len();
        Ok(())
    } else {
        Err(format!("invalid literal at byte {cursor}"))
    }
}

fn parse_string(bytes: &[u8], cursor: &mut usize) -> Result<String, String> {
    *cursor += 1; // opening quote
    let mut out = String::new();
    while let Some(byte) = bytes.get(*cursor).copied() {
        *cursor += 1;
        match byte {
            b'"' => return Ok(out),
            b'\\' => {
                let Some(escape) = bytes.get(*cursor).copied() else {
                    return Err("unterminated escape".into());
                };
                *cursor += 1;
                match escape {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            let Some(hex) = bytes.get(*cursor).copied() else {
                                return Err("truncated unicode escape".into());
                            };
                            *cursor += 1;
                            let digit = (hex as char).to_digit(16).ok_or("bad unicode escape")?;
                            code = code * 16 + digit;
                        }
                        // Surrogate pairs.
                        if (0xD800..0xDC00).contains(&code) {
                            if bytes.get(*cursor) == Some(&b'\\') && bytes.get(*cursor + 1) == Some(&b'u') {
                                *cursor += 2;
                                let mut low = 0u32;
                                for _ in 0..4 {
                                    let hex = bytes.get(*cursor).copied().ok_or("truncated surrogate")?;
                                    *cursor += 1;
                                    low = low * 16 + (hex as char).to_digit(16).ok_or("bad surrogate")?;
                                }
                                code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                            }
                        }
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    _ => return Err(format!("invalid escape at byte {cursor}")),
                }
            }
            byte if byte < 0x20 => return Err("control character in string".into()),
            _ => {
                // Re-decode UTF-8: collect bytes until the next structural byte.
                let start = *cursor - 1;
                let mut end = *cursor;
                while end < bytes.len() && bytes[end] != b'"' && bytes[end] != b'\\' {
                    end += 1;
                }
                out.push_str(std::str::from_utf8(&bytes[start..end]).map_err(|_| "invalid utf-8")?);
                *cursor = end;
            }
        }
    }
    Err("unterminated string".into())
}

fn parse_number(bytes: &[u8], cursor: &mut usize) -> Result<Json, String> {
    let start = *cursor;
    if bytes[*cursor] == b'-' {
        *cursor += 1;
    }
    while *cursor < bytes.len() && bytes[*cursor].is_ascii_digit() {
        *cursor += 1;
    }
    if bytes.get(*cursor) == Some(&b'.') {
        *cursor += 1;
        while *cursor < bytes.len() && bytes[*cursor].is_ascii_digit() {
            *cursor += 1;
        }
    }
    if matches!(bytes.get(*cursor), Some(b'e') | Some(b'E')) {
        *cursor += 1;
        if matches!(bytes.get(*cursor), Some(b'+') | Some(b'-')) {
            *cursor += 1;
        }
        while *cursor < bytes.len() && bytes[*cursor].is_ascii_digit() {
            *cursor += 1;
        }
    }
    let text = std::str::from_utf8(&bytes[start..*cursor]).map_err(|_| "invalid number")?;
    text.parse::<f64>().map(Json::Number).map_err(|_| format!("invalid number '{text}'"))
}
