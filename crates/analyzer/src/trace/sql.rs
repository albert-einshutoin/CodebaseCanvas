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
    // Statement boundaries are unsafe inside strings, comments or quoted bodies.
    if source.contains(['\'', '\\', '#', '\x60'])
        || ["--", "/*", "*/", "$$"].iter().any(|s| source.contains(s))
        || source
            .split('"')
            .enumerate()
            .any(|(i, s)| i % 2 == 1 && !ident(s))
        || !source.matches('"').count().is_multiple_of(2)
        || source
            .split('$')
            .skip(1)
            .any(|s| !s.starts_with(|c: char| c.is_ascii_digit()))
    {
        out.unknown(file, line, owner, "SQL literal, comment or complex quoting");
        return;
    }
    let mut n = line;
    for statement in source.split(';') {
        let mut words = Vec::new();
        for row in statement.split_inclusive('\n') {
            let mut start = 0;
            for (i, ch) in row.char_indices() {
                if ch.is_whitespace() || ",()=".contains(ch) {
                    if start < i {
                        words.push((&row[start..i], n));
                    }
                    if !ch.is_whitespace() {
                        words.push((&row[i..i + 1], n));
                    }
                    start = i + ch.len_utf8();
                }
            }
            if start < row.len() {
                words.push((&row[start..], n));
            }
            n += u64::from(row.ends_with('\n'));
        }
        if words.is_empty() {
            continue;
        }
        let first = words[0].1;
        let mut parser = Parser {
            words,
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
