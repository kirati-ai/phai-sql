//! CSV read as Excel and the grid's export write it (RFC 4180): fields split at commas, a field in
//! double quotes may hold commas, new lines and `""` for a quote; a UTF-8 BOM at the start is
//! left out. Rows of other lengths are kept as they come - the caller says what is wrong.

/// The rows of `text`, each its fields.
pub fn parse(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                c => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                any = false;
            }
            c => field.push(c),
        }
    }
    if any {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_quoted_and_not() {
        let rows = parse("\u{FEFF}name,phone,note\r\nสมชาย,081,\"says \"\"hi\"\", then, goes\"\r\n\"two\nlines\",,x\n");
        assert_eq!(rows, vec![vec!["name", "phone", "note"], vec!["สมชาย", "081", "says \"hi\", then, goes"], vec!["two\nlines", "", "x"]]);
        assert_eq!(parse("a,b"), vec![vec!["a", "b"]]);
        assert!(parse("").is_empty());
    }
}
