const HEX_MAX: usize = 4096;

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::from("0x");
    out.push_str(&hex::encode(&bytes[..bytes.len().min(HEX_MAX)]));
    if bytes.len() > HEX_MAX {
        out.push('…');
    }

    out
}

pub fn hex_digits(text: &str) -> Option<&str> {
    let digits = text.strip_prefix("0x")?;
    let valid = digits.len() % 2 == 0 && digits.bytes().all(|b| b.is_ascii_hexdigit());

    valid.then_some(digits)
}

pub fn is_clipped(cell: &Option<String>) -> bool {
    let digits = cell.as_deref().and_then(|v| v.strip_suffix('…')).and_then(hex_digits);

    digits.is_some_and(|d| d.len() == HEX_MAX * 2)
}

pub fn text_or_hex(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) if !s.contains('\0') => s.to_string(),
        _ => hex(bytes),
    }
}

pub fn json_text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

pub fn pretty_json(text: &str) -> Option<String> {
    let t = text.trim_start();
    if !(t.starts_with('{') || t.starts_with('[')) {
        return None;
    }

    let v: serde_json::Value = serde_json::from_str(text).ok()?;

    serde_json::to_string_pretty(&v).ok()
}

pub fn relaxed_json(src: &str) -> String {
    let mut out = String::with_capacity(src.len() + 16);
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            i = copy_string(&chars, i, &mut out);
            continue;
        }

        let after_digit = i > 0 && chars[i - 1].is_ascii_digit();
        if (c.is_alphabetic() || c == '_' || c == '$') && !after_digit {
            i = copy_word(&chars, i, &mut out);
            continue;
        }

        out.push(c);
        i += 1;
    }

    out
}

fn copy_string(chars: &[char], start: usize, out: &mut String) -> usize {
    let q = chars[start];
    let mut i = start + 1;
    out.push('"');
    while i < chars.len() && chars[i] != q {
        if chars[i] == '\\' && i + 1 < chars.len() {
            if chars[i + 1] != '\'' {
                out.push(chars[i]);
            }

            out.push(chars[i + 1]);
            i += 2;
            continue;
        }

        if chars[i] == '"' {
            out.push('\\');
        }

        out.push(chars[i]);
        i += 1;
    }

    out.push('"');

    i + 1
}

fn copy_word(chars: &[char], start: usize, out: &mut String) -> usize {
    let mut i = start;
    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$' || chars[i] == '.') {
        i += 1;
    }

    let word: String = chars[start..i].iter().collect();
    let mut j = i;
    while j < chars.len() && chars[j].is_whitespace() {
        j += 1;
    }

    let is_key = chars.get(j) == Some(&':');
    match (is_key, word.as_str()) {
        (true, _) => out.push_str(&format!("\"{word}\"")),
        (false, "true" | "false" | "null") => out.push_str(&word),
        (false, "undefined") => out.push_str("null"),
        _ => out.push_str(&format!("\"{word}\"")),
    }

    i
}

pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match (c, chars.peek()) {
                ('"', Some('"')) => {
                    field.push('"');
                    chars.next();
                }
                ('"', _) => quoted = false,
                _ => field.push(c),
            }

            continue;
        }

        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }

    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relaxed() {
        let v: serde_json::Value = serde_json::from_str(&relaxed_json("{name: 'jo\"e', age: {$gt: 3}, ok: true}")).unwrap();
        assert_eq!(v["name"], "jo\"e");
        assert_eq!(v["age"]["$gt"], 3);
        assert_eq!(v["ok"], true);
    }

    #[test]
    fn relaxed_escaped_quote() {
        let v: serde_json::Value = serde_json::from_str(&relaxed_json(r#"{name: 'O\'Brien', note: "say \"hi\"", path: 'a\\b'}"#)).unwrap();
        assert_eq!(v["name"], "O'Brien");
        assert_eq!(v["note"], "say \"hi\"");
        assert_eq!(v["path"], "a\\b");
    }

    #[test]
    fn csv() {
        let rows = parse_csv("a,\"b,\"\"c\"\"\"\n1,2\n\n");
        assert_eq!(rows, vec![vec!["a".to_string(), "b,\"c\"".to_string()], vec!["1".to_string(), "2".to_string()], vec!["".to_string()]]);
    }

    #[test]
    fn hexes() {
        assert_eq!(text_or_hex(&[0, 255]), "0x00ff");
        assert_eq!(text_or_hex(b"hi"), "hi");
        assert_eq!(hex_digits("0x00ff"), Some("00ff"));
        assert_eq!(hex_digits("0x0"), None);
        assert!(is_clipped(&Some(hex(&[1; 4097]))));
        assert!(!is_clipped(&Some(hex(&[1; 4096]))));
    }
}
