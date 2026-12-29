//! Commit only complete, single-table SQL statements. Never save values.
use super::{Kind, Trace, ident};
struct Parser<'a> {
    words: Vec<(&'a str, u64)>,
    cursor: usize,
    cols: Vec<(Kind, &'a str, u64)>,
}
impl<'a> Parser<'a> {
    fn next(&mut self) -> Option<(&'a str, u64)> {
        let p = self.words.get(self.cursor)?;
        self.cursor += 1;
        Some(*p)
    }
    fn eat(&mut self, s: &str) -> bool {
        if self
            .words
            .get(self.cursor)
            .is_some_and(|p| p.0.eq_ignore_ascii_case(s))
        {
            self.cursor += 1;
            true
        } else {
            false
        }
    }
    fn name(&mut self) -> Option<(&'a str, u64)> {
        let (word, line) = self.next()?;
        let name = word
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(word);
        if word == name
            && matches!(
                name.to_ascii_uppercase().as_str(),
                "NULL"
                    | "TRUE"
                    | "FALSE"
                    | "DEFAULT"
                    | "CURRENT_DATE"
                    | "CURRENT_TIME"
                    | "CURRENT_TIMESTAMP"
                    | "CURRENT_USER"
                    | "CURRENT_ROLE"
                    | "CURRENT_SCHEMA"
                    | "LOCALTIME"
                    | "LOCALTIMESTAMP"
                    | "SESSION_USER"
                    | "SYSTEM_USER"
                    | "USER"
                    | "SYSDATE"
                    | "CURRENT_CATALOG"
                    | "FROM"
                    | "ALL"
                    | "DISTINCT"
                    | "WHERE"
                    | "NOW"
            )
        {
            return None;
        }
        ident(name).then_some((name, line))
    }
    fn col(&mut self, kind: Kind) -> Option<()> {
        let (n, line) = self.name()?;
        self.cols.push((kind, n, line));
        Some(())
    }
    fn param(&mut self) -> Option<()> {
        let w = self.next()?.0;
        (w == "?"
            || w.strip_prefix('$').unwrap_or(w).parse::<u64>().is_ok()
            || w.strip_prefix(':').is_some_and(ident))
        .then_some(())
    }
    fn statement(&mut self) -> Option<&'a str> {
        let table;
        if self.eat("select") {
            loop {
                self.col(Kind::Select)?;
                if !self.eat(",") {
                    break;
                }
            }
            self.eat("from").then_some(())?;
            table = self.name()?.0;
        } else if self.eat("update") {
            table = self.name()?.0;
            self.eat("set").then_some(())?;
            loop {
                self.col(Kind::Update)?;
                self.eat("=").then_some(())?;
                self.param()?;
                if !self.eat(",") {
                    break;
                }
            }
        } else if self.eat("insert") && self.eat("into") {
            table = self.name()?.0;
            self.eat("(").then_some(())?;
            loop {
                self.col(Kind::Insert)?;
                if !self.eat(",") {
                    break;
                }
            }
            (self.eat(")") && self.eat("values") && self.eat("(")).then_some(())?;
            for i in 0..self.cols.len() {
                if i > 0 {
                    self.eat(",").then_some(())?
                }
                self.param()?;
            }
            self.eat(")").then_some(())?;
        } else if self.eat("delete") && self.eat("from") {
            table = self.name()?.0;
            self.cols.push((Kind::Delete, "", self.words[0].1));
        } else if self.eat("alter") && self.eat("table") {
            table = self.name()?.0;
            let rename = self.eat("rename");
            let add = !rename && self.eat("add");
            if !rename && !add && !self.eat("drop") {
                return None;
            }
            self.eat("column").then_some(())?;
            self.col(Kind::Alter)?;
            if rename {
                self.eat("to").then_some(())?;
                self.col(Kind::Alter)?;
            }
            if add {
                self.name()?;
            }
            return (self.cursor == self.words.len()).then_some(table);
        } else {
            return None;
        }
        if self.eat("where") {
            loop {
                self.col(Kind::Filter)?;
                self.eat("=").then_some(())?;
                self.param()?;
                if !self.eat("and") {
                    break;
                }
            }
        }
        (self.cursor == self.words.len()).then_some(table)
    }
}
pub(super) fn collect(out: &mut Trace, file: &str, line: u64, owner: &str, source: &str) {
    // Retain only identifier/parameter tokens. Skip quoted values and comments
    // before splitting statements so semicolons in them cannot start a new query.
    let mut words = Vec::new();
    let mut n = line;
    let bytes = source.as_bytes();
    let mut i = 0;
    let mut unsupported = None;
    while i <= bytes.len() {
        if i < bytes.len() && bytes[i] != b';' {
            let start = i;
            let at = n;
            match bytes[i] {
                b'\n' => {
                    n += 1;
                    i += 1;
                    continue;
                }
                c if c.is_ascii_whitespace() => {
                    i += 1;
                    continue;
                }
                b'-' if bytes[i..].starts_with(b"--") => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1
                    }
                    continue;
                }
                b'/' if bytes[i..].starts_with(b"/*") => {
                    let Some(end) = source[i + 2..].find("*/") else {
                        out.unknown(file, n, owner, "unclosed SQL comment");
                        return;
                    };
                    if source[i + 2..i + 2 + end].contains("/*") {
                        out.unknown(file, n, owner, "nested SQL comment");
                        return;
                    }
                    n += source[i..i + end + 4].matches('\n').count() as u64;
                    i += end + 4;
                    continue;
                }
                b'\'' | b'"' | b'\x60' => {
                    let quote = bytes[i];
                    if quote != b'"' {
                        unsupported.get_or_insert(n);
                    }
                    i += 1;
                    loop {
                        let Some(&ch) = bytes.get(i) else {
                            out.unknown(file, at, owner, "unclosed SQL literal");
                            return;
                        };
                        if ch == b'\\' {
                            out.unknown(file, n, owner, "SQL escape dialect unresolved");
                            return;
                        }
                        n += u64::from(ch == b'\n');
                        i += 1;
                        if ch == quote {
                            if bytes.get(i) != Some(&quote) {
                                break;
                            }
                            i += 1;
                        }
                    }
                }
                b'$' if !bytes.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                    out.unknown(file, n, owner, "SQL dollar quoting unresolved");
                    return;
                }
                // Bracketed identifiers and platform-specific comments can hide
                // semicolons. Never resume scanning at an untrusted boundary.
                b'[' | b'#' | b'\\' => {
                    out.unknown(file, n, owner, "SQL dialect unresolved");
                    return;
                }
                b',' | b'(' | b')' | b'=' => i += 1,
                ch if ch.is_ascii_alphanumeric() || b"_?:$".contains(&ch) => {
                    i += 1;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_')
                    {
                        i += 1;
                    }
                }
                _ => {
                    unsupported.get_or_insert(n);
                    i += source[i..].chars().next().unwrap().len_utf8();
                }
            }
            if words.len() > 16384 {
                unsupported.get_or_insert(at);
            }
            if unsupported.is_none() {
                words.push((&source[start..i], at))
            }
            continue;
        }
        i += 1;
        if let Some(at) = unsupported.take() {
            out.unknown(
                file,
                at,
                owner,
                "SQL value, expression or statement size unsupported",
            );
            words.clear();
            continue;
        }
        if words.is_empty() {
            continue;
        }
        let first = words[0].1;
        let mut parser = Parser {
            words: std::mem::take(&mut words),
            cursor: 0,
            cols: vec![],
        };
        if let Some(table) = parser.statement() {
            for (kind, name, at) in parser.cols {
                let target = if name.is_empty() {
                    table.to_owned()
                } else {
                    format!("{table}.{name}")
                };
                out.add(file, at, kind, owner, &target, "SQL");
            }
        } else {
            out.unknown(
                file,
                first,
                owner,
                "unsupported SQL statement or nonliteral column",
            )
        }
    }
}
