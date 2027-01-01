use crate::model::{Browse, Cell, Edit, Filter, Kind, ObjRef, Op};
use crate::value::hex_digits;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paging {
    LimitOffset,
    OffsetFetch,
    LimitOnly,
}

#[derive(Clone, Copy, Debug)]
pub struct Dialect {
    pub open: char,
    pub close: char,
    pub paging: Paging,
    pub backslash: bool,
    pub dash_space: bool,
    pub bare_statements: bool,
    pub ilike: bool,
    pub dollar_quotes: bool,
    pub transactions: bool,
    pub server_sort: bool,
    pub text_cast: Option<&'static str>,
    pub bytes: Option<(&'static str, &'static str)>,
}

impl Dialect {
    pub const POSTGRES: Dialect = Dialect { open: '"', close: '"', paging: Paging::LimitOffset, backslash: false, dash_space: false, bare_statements: false, ilike: true, dollar_quotes: true, transactions: true, server_sort: true, text_cast: Some("TEXT"), bytes: None };
    pub const MYSQL: Dialect = Dialect { open: '`', close: '`', paging: Paging::LimitOffset, backslash: true, dash_space: true, bare_statements: false, ilike: false, dollar_quotes: false, transactions: true, server_sort: true, text_cast: None, bytes: Some(("X'", "'")) };
    pub const SQLITE: Dialect = Dialect { open: '"', close: '"', paging: Paging::LimitOffset, backslash: false, dash_space: false, bare_statements: false, ilike: false, dollar_quotes: false, transactions: true, server_sort: true, text_cast: None, bytes: Some(("X'", "'")) };
    pub const DUCKDB: Dialect = Dialect { open: '"', close: '"', paging: Paging::LimitOffset, backslash: false, dash_space: false, bare_statements: false, ilike: true, dollar_quotes: true, transactions: true, server_sort: true, text_cast: Some("VARCHAR"), bytes: Some(("unhex('", "')")) };
    pub const MSSQL: Dialect = Dialect { open: '[', close: ']', paging: Paging::OffsetFetch, backslash: false, dash_space: false, bare_statements: true, ilike: false, dollar_quotes: false, transactions: true, server_sort: true, text_cast: None, bytes: Some(("0x", "")) };
    pub const CLICKHOUSE: Dialect = Dialect { open: '`', close: '`', paging: Paging::LimitOffset, backslash: true, dash_space: false, bare_statements: false, ilike: true, dollar_quotes: false, transactions: false, server_sort: true, text_cast: Some("String"), bytes: None };
    pub const CQL: Dialect = Dialect { open: '"', close: '"', paging: Paging::LimitOnly, backslash: false, dash_space: false, bare_statements: false, ilike: false, dollar_quotes: false, transactions: false, server_sort: false, text_cast: None, bytes: Some(("0x", "")) };
    pub const PARTIQL: Dialect = Dialect { open: '"', close: '"', paging: Paging::LimitOnly, backslash: false, dash_space: false, bare_statements: false, ilike: false, dollar_quotes: false, transactions: false, server_sort: false, text_cast: None, bytes: None };
    pub const ELASTIC: Dialect = Dialect { open: '"', close: '"', paging: Paging::LimitOnly, backslash: false, dash_space: false, bare_statements: false, ilike: false, dollar_quotes: false, transactions: false, server_sort: true, text_cast: None, bytes: None };

    pub fn ident(&self, name: &str) -> String {
        let doubled = format!("{}{}", self.close, self.close);
        let body = name.replace(self.close, &doubled);

        format!("{}{body}{}", self.open, self.close)
    }

    pub fn table(&self, obj: &ObjRef) -> String {
        match &obj.schema {
            Some(s) if !s.is_empty() => format!("{}.{}", self.ident(s), self.ident(&obj.name)),
            _ => self.ident(&obj.name),
        }
    }

    pub fn string(&self, value: &str) -> String {
        let mut body = value.replace('\'', "''");
        if self.backslash {
            body = body.replace('\\', "\\\\");
        }

        format!("'{body}'")
    }

    pub fn literal(&self, value: &Cell, kind: Kind) -> String {
        let v = match value {
            Some(v) => v,
            None => return "NULL".into(),
        };

        if let (Kind::Binary, Some((pre, post)), Some(digits)) = (kind, self.bytes, hex_digits(v)) {
            return format!("{pre}{digits}{post}");
        }

        if kind.numeric() && v.trim().parse::<f64>().is_ok_and(f64::is_finite) {
            return v.trim().to_string();
        }

        if kind.numeric() {
            if let Some(b) = bool_literal(v) {
                return pick_bit(&b);
            }
        }

        if kind == Kind::Bool {
            return bool_literal(v).unwrap_or_else(|| self.string(v));
        }

        self.string(v)
    }

    fn condition(&self, f: &Filter, kind: Kind) -> String {
        let col = self.ident(&f.column);
        let val = Some(f.value.clone());
        let lit = self.literal(&val, kind);
        let like = match self.ilike {
            true => "ILIKE",
            false => "LIKE",
        };
        let pattern = |pre: &str, post: &str| self.string(&format!("{pre}{}{post}", f.value));
        let as_text = match self.text_cast {
            Some(t) if kind != Kind::Text => format!("CAST({col} AS {t})"),
            _ => col.clone(),
        };

        match f.op {
            Op::Eq => format!("{col} = {lit}"),
            Op::Ne => format!("{col} <> {lit}"),
            Op::Lt => format!("{col} < {lit}"),
            Op::Gt => format!("{col} > {lit}"),
            Op::Le => format!("{col} <= {lit}"),
            Op::Ge => format!("{col} >= {lit}"),
            Op::Contains => format!("{as_text} {like} {}", pattern("%", "%")),
            Op::NotContains => format!("{as_text} NOT {like} {}", pattern("%", "%")),
            Op::StartsWith => format!("{as_text} {like} {}", pattern("", "%")),
            Op::In => {
                let items: Vec<String> = f.value.split(',').map(|p| self.literal(&Some(p.trim().to_string()), kind)).collect();

                format!("{col} IN ({})", items.join(", "))
            }
            Op::IsNull => format!("{col} IS NULL"),
            Op::NotNull => format!("{col} IS NOT NULL"),
        }
    }

    pub fn where_clause(&self, req: &Browse, kinds: &dyn Fn(&str) -> Kind) -> String {
        let mut parts: Vec<String> = req.filters.iter().map(|f| self.condition(f, kinds(&f.column))).collect();
        if !req.raw.trim().is_empty() {
            parts.push(format!("({})", req.raw.trim()));
        }

        if parts.is_empty() {
            return String::new();
        }

        format!(" WHERE {}", parts.join(" AND "))
    }

    pub fn select(&self, obj: &ObjRef, req: &Browse, kinds: &dyn Fn(&str) -> Kind) -> String {
        let mut sql = format!("SELECT * FROM {}", self.table(obj));
        sql.push_str(&self.where_clause(req, kinds));

        let order: Vec<String> = req
            .sort
            .iter()
            .map(|(c, asc)| {
                let dir = match asc {
                    true => "ASC",
                    false => "DESC",
                };

                format!("{} {dir}", self.ident(c))
            })
            .collect();
        if !order.is_empty() && self.server_sort {
            sql.push_str(&format!(" ORDER BY {}", order.join(", ")));
        }

        let paging = match self.paging {
            Paging::LimitOffset => format!(" LIMIT {} OFFSET {}", req.limit, req.offset),
            Paging::OffsetFetch if order.is_empty() => format!(" ORDER BY (SELECT NULL) OFFSET {} ROWS FETCH NEXT {} ROWS ONLY", req.offset, req.limit),
            Paging::OffsetFetch => format!(" OFFSET {} ROWS FETCH NEXT {} ROWS ONLY", req.offset, req.limit),
            Paging::LimitOnly => format!(" LIMIT {}", req.limit + req.offset),
        };
        sql.push_str(&paging);

        sql
    }

    pub fn count(&self, obj: &ObjRef, req: &Browse, kinds: &dyn Fn(&str) -> Kind) -> String {
        format!("SELECT COUNT(*) FROM {}{}", self.table(obj), self.where_clause(req, kinds))
    }

    fn pairs(&self, items: &[(String, Cell)], kinds: &dyn Fn(&str) -> Kind, sep: &str) -> String {
        let parts: Vec<String> = items
            .iter()
            .map(|(c, v)| {
                let col = self.ident(c);
                match v {
                    None if sep == " AND " => format!("{col} IS NULL"),
                    _ => format!("{col} = {}", self.literal(v, kinds(c))),
                }
            })
            .collect();

        parts.join(sep)
    }

    pub fn edit(&self, obj: &ObjRef, edit: &Edit, kinds: &dyn Fn(&str) -> Kind) -> String {
        let table = self.table(obj);

        match edit {
            Edit::Update { key, set } => format!("UPDATE {table} SET {} WHERE {}", self.pairs(set, kinds, ", "), self.pairs(key, kinds, " AND ")),
            Edit::Delete { key } => format!("DELETE FROM {table} WHERE {}", self.pairs(key, kinds, " AND ")),
            Edit::Insert { values } => {
                let cols: Vec<String> = values.iter().map(|(c, _)| self.ident(c)).collect();
                let vals: Vec<String> = values.iter().map(|(c, v)| self.literal(v, kinds(c))).collect();
                if cols.is_empty() {
                    return format!("INSERT INTO {table} DEFAULT VALUES");
                }

                format!("INSERT INTO {table} ({}) VALUES ({})", cols.join(", "), vals.join(", "))
            }
        }
    }

    pub fn split(&self, src: &str) -> Vec<(usize, usize)> {
        split_with(src, self.dollar_quotes, self.backslash, self.dash_space)
    }
}

fn pick_bit(b: &str) -> String {
    match b {
        "TRUE" => "1".into(),
        _ => "0".into(),
    }
}

fn bool_literal(v: &str) -> Option<String> {
    match v.trim().to_ascii_lowercase().as_str() {
        "true" | "t" | "1" | "yes" => Some("TRUE".into()),
        "false" | "f" | "0" | "no" => Some("FALSE".into()),
        _ => None,
    }
}

struct Scanner<'a> {
    b: &'a [u8],
    pos: usize,
    backslash: bool,
}

impl Scanner<'_> {
    fn skip_quoted(&mut self, q: u8) {
        self.pos += 1;
        while self.pos < self.b.len() {
            let c = self.b[self.pos];
            if self.backslash && c == b'\\' {
                self.pos += 2;
                continue;
            }

            self.pos += 1;
            if c == q && self.b.get(self.pos) != Some(&q) {
                return;
            }

            if c == q {
                self.pos += 1;
            }
        }
    }

    fn skip_until(&mut self, end: &[u8]) {
        while self.pos < self.b.len() && !self.b[self.pos..].starts_with(end) {
            self.pos += 1;
        }

        self.pos = (self.pos + end.len()).min(self.b.len());
    }

    fn dollar_tag(&self) -> Option<Vec<u8>> {
        let rest = &self.b[self.pos + 1..];
        let end = rest.iter().position(|c| !(c.is_ascii_alphanumeric() || *c == b'_'))?;
        if rest[end] != b'$' || rest.first().is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }

        Some(self.b[self.pos..self.pos + end + 2].to_vec())
    }
}

pub fn split_statements(src: &str, dollar: bool, backslash: bool) -> Vec<(usize, usize)> {
    split_with(src, dollar, backslash, false)
}

fn dash_comment(next: Option<u8>, dash_space: bool) -> bool {
    !dash_space || next.is_none_or(|c| c <= b' ')
}

fn split_with(src: &str, dollar: bool, backslash: bool, dash_space: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut sc = Scanner { b: src.as_bytes(), pos: 0, backslash };
    let mut start = 0;

    while sc.pos < sc.b.len() {
        let c = sc.b[sc.pos];
        let next = sc.b.get(sc.pos + 1).copied();
        match (c, next) {
            (b'\'', _) | (b'"', _) | (b'`', _) => sc.skip_quoted(c),
            (b'-', Some(b'-')) if dash_comment(sc.b.get(sc.pos + 2).copied(), dash_space) => sc.skip_until(b"\n"),
            (b'#', _) if backslash => sc.skip_until(b"\n"),
            (b'/', Some(b'*')) => sc.skip_until(b"*/"),
            (b'$', _) if dollar => skip_dollar(&mut sc),
            (b';', _) => {
                push_range(src, start, sc.pos, &mut out);
                sc.pos += 1;
                start = sc.pos;
            }
            _ => sc.pos += 1,
        }
    }

    push_range(src, start, src.len(), &mut out);

    out
}

fn skip_dollar(sc: &mut Scanner) {
    match sc.dollar_tag() {
        Some(tag) => {
            sc.pos += tag.len();
            sc.skip_until(&tag);
        }
        None => sc.pos += 1,
    }
}

fn push_range(src: &str, start: usize, end: usize, out: &mut Vec<(usize, usize)>) {
    let text = &src[start..end];
    if strip_comments(text).trim().is_empty() {
        return;
    }

    let lead = text.len() - text.trim_start().len();
    let trail = text.len() - text.trim_end().len();
    out.push((start + lead, end - trail));
}

pub fn strip_comments(text: &str) -> String {
    let mut ret = String::new();
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("--") || t.starts_with('#') {
            continue;
        }

        ret.push_str(line);
        ret.push('\n');
    }

    ret
}

pub fn statement_at(src: &str, ranges: &[(usize, usize)], cursor: usize) -> Option<(usize, usize)> {
    let mut best = None;
    for (s, e) in ranges {
        if cursor >= *s && cursor <= *e + 1 {
            return Some((*s, *e));
        }

        if *e < cursor {
            best = Some((*s, *e));
        }
    }

    best.or_else(|| ranges.first().copied()).filter(|(s, e)| s < e && *e <= src.len())
}

pub fn first_word(sql: &str) -> String {
    let stripped = strip_comments(sql);
    let mut text = stripped.trim_start();
    while text.starts_with("/*") {
        text = text.find("*/").map(|i| text[i + 2..].trim_start()).unwrap_or("");
    }

    text.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("").to_ascii_uppercase()
}

pub fn returns_rows(sql: &str) -> bool {
    matches!(
        first_word(sql).as_str(),
        "SELECT" | "WITH" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "PRAGMA" | "VALUES" | "TABLE" | "EXISTS" | "SUMMARIZE" | "FROM" | "CALL"
    )
}

pub fn is_write(sql: &str) -> bool {
    let words = strip_comments(sql).split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    if words.contains("READ WRITE") {
        return true;
    }

    matches!(
        first_word(sql).as_str(),
        "INSERT" | "UPDATE" | "DELETE" | "DROP" | "ALTER" | "CREATE" | "TRUNCATE" | "REPLACE" | "MERGE" | "GRANT" | "REVOKE" | "RENAME" | "UPSERT" | "COPY" | "VACUUM" | "SET" | "RESET"
    )
}

pub fn has_write(src: &str, dialect: Option<Dialect>) -> bool {
    match dialect {
        Some(d) => d.split(src).into_iter().any(|(s, e)| is_write(&src[s..e]) || (d.bare_statements && has_write_word(&src[s..e]))),
        None => is_write(src),
    }
}

const TSQL_STARTS: [&str; 27] = [
    "SELECT", "WITH", "DECLARE", "EXEC", "EXECUTE", "IF", "ELSE", "WHILE", "BEGIN", "END", "BREAK", "CONTINUE", "RETURN", "GOTO", "GO", "PRINT", "RAISERROR", "THROW", "WAITFOR",
    "USE", "OPEN", "FETCH", "CLOSE", "DEALLOCATE", "COMMIT", "ROLLBACK", "DBCC",
];

const TSQL_READ_PROCS: [&str; 24] = [
    "SP_HELP", "SP_HELPTEXT", "SP_HELPINDEX", "SP_HELPCONSTRAINT", "SP_HELPTRIGGER", "SP_HELPSTATS", "SP_HELPDB", "SP_HELPFILE", "SP_HELPROLE", "SP_HELPROLEMEMBER", "SP_HELPUSER",
    "SP_COLUMNS", "SP_TABLES", "SP_DATABASES", "SP_STORED_PROCEDURES", "SP_PKEYS", "SP_FKEYS", "SP_STATISTICS", "SP_DEPENDS", "SP_SPACEUSED", "SP_WHO", "SP_WHO2", "SP_LOCK",
    "SP_DESCRIBE_FIRST_RESULT_SET",
];

fn tsql_tokens(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut sc = Scanner { b: sql.as_bytes(), pos: 0, backslash: false };
    while let Some(c) = sql[sc.pos..].chars().next() {
        let start = sc.pos;
        match (c, sc.b.get(sc.pos + 1).copied()) {
            ('\'', _) | ('"', _) => sc.skip_quoted(c as u8),
            ('[', _) => sc.skip_quoted(b']'),
            ('-', Some(b'-')) => {
                sc.skip_until(b"\n");
                continue;
            }
            ('/', Some(b'*')) => {
                sc.skip_until(b"*/");
                continue;
            }
            _ if c.is_alphabetic() || matches!(c, '_' | '@' | '#') => {
                let rest = &sql[start..];
                sc.pos += rest.find(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '@' | '#' | '$')).unwrap_or(rest.len());
            }
            _ => sc.pos += c.len_utf8(),
        }

        let token = sql[start..sc.pos].trim();
        if !token.is_empty() {
            out.push(token.to_uppercase());
        }
    }

    out
}

fn has_write_word(sql: &str) -> bool {
    let tokens = tsql_tokens(sql);
    let at = |i: usize| tokens.get(i).map(String::as_str).unwrap_or("");
    let reads = |i: usize| {
        let i = if at(i) == "SYS" && at(i + 1) == "." { i + 2 } else { i };

        TSQL_READ_PROCS.contains(&at(i)) && at(i + 1) != "."
    };

    let named = at(0).starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '#' | '[' | '"'));
    if named && !TSQL_STARTS.contains(&at(0)) && !reads(0) {
        return true;
    }

    tokens.iter().enumerate().any(|(i, word)| match word.as_str() {
        "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "DROP" | "ALTER" | "CREATE" | "TRUNCATE" | "GRANT" | "REVOKE" | "DENY" => true,
        "INTO" => !at(i + 1).starts_with(['#', '@']),
        "EXEC" | "EXECUTE" => {
            let target = if at(i + 2) == "=" { i + 3 } else { i + 1 };

            at(target) != "AS" && !reads(target)
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(src: &str, d: Dialect) -> Vec<&str> {
        d.split(src).into_iter().map(|(s, e)| &src[s..e]).collect()
    }

    #[test]
    fn splits_basic() {
        let src = "select 1; select ';' ;\n-- only comment;\nselect $$a;b$$; select $x$ ; $x$";
        assert_eq!(parts(src, Dialect::POSTGRES), vec!["select 1", "select ';'", "-- only comment;\nselect $$a;b$$", "select $x$ ; $x$"]);
    }

    #[test]
    fn splits_mysql_backslash() {
        let src = "select 'a\\';b'; select 2";
        assert_eq!(parts(src, Dialect::MYSQL), vec!["select 'a\\';b'", "select 2"]);
    }

    #[test]
    fn quoting() {
        let d = Dialect::MSSQL;
        assert_eq!(d.ident("a]b"), "[a]]b]");
        assert_eq!(Dialect::MYSQL.string("it's \\"), "'it''s \\\\'");
        assert_eq!(Dialect::POSTGRES.literal(&Some("12".into()), Kind::Int), "12");
        assert_eq!(Dialect::POSTGRES.literal(&Some("x1".into()), Kind::Int), "'x1'");
        assert_eq!(Dialect::POSTGRES.literal(&None, Kind::Text), "NULL");
        assert_eq!(Dialect::POSTGRES.literal(&Some("NaN".into()), Kind::Float), "'NaN'");
        assert_eq!(Dialect::POSTGRES.literal(&Some("-Infinity".into()), Kind::Float), "'-Infinity'");
    }

    #[test]
    fn binary_literals() {
        let lit = |d: Dialect, v: &str, kind: Kind| d.literal(&Some(v.into()), kind);
        assert_eq!(lit(Dialect::MYSQL, "0x00ff", Kind::Binary), "X'00ff'");
        assert_eq!(lit(Dialect::SQLITE, "0x", Kind::Binary), "X''");
        assert_eq!(lit(Dialect::DUCKDB, "0x00ff", Kind::Binary), "unhex('00ff')");
        assert_eq!(lit(Dialect::MSSQL, "0x00ff", Kind::Binary), "0x00ff");
        assert_eq!(lit(Dialect::POSTGRES, "\\x00ff", Kind::Binary), "'\\x00ff'");
        assert_eq!(lit(Dialect::MYSQL, "0xhello", Kind::Binary), "'0xhello'");
        assert_eq!(lit(Dialect::MYSQL, "0x00ff", Kind::Text), "'0x00ff'");
    }

    #[test]
    fn select_builder() {
        let obj = ObjRef::new(Some("public"), "users", crate::model::ObjKind::Table);
        let req = Browse {
            limit: 50,
            offset: 100,
            sort: vec![("id".into(), false)],
            filters: vec![Filter { column: "name".into(), op: Op::Contains, value: "jo".into() }],
            raw: String::new(),
        };
        let sql = Dialect::POSTGRES.select(&obj, &req, &|_| Kind::Text);
        assert_eq!(sql, "SELECT * FROM \"public\".\"users\" WHERE \"name\" ILIKE '%jo%' ORDER BY \"id\" DESC LIMIT 50 OFFSET 100");
        let num = Browse { filters: vec![Filter { column: "id".into(), op: Op::StartsWith, value: "4".into() }], ..Default::default() };
        let cast = Dialect::POSTGRES.where_clause(&num, &|_| Kind::Int);
        assert_eq!(cast, " WHERE CAST(\"id\" AS TEXT) ILIKE '4%'");
        assert_eq!(Dialect::MYSQL.where_clause(&num, &|_| Kind::Int), " WHERE `id` LIKE '4%'");
        let ms = Dialect::MSSQL.select(&obj, &Browse { limit: 10, ..Default::default() }, &|_| Kind::Text);
        assert_eq!(ms, "SELECT * FROM [public].[users] ORDER BY (SELECT NULL) OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY");
    }

    #[test]
    fn edits() {
        let obj = ObjRef::new(None, "t", crate::model::ObjKind::Table);
        let kinds = |c: &str| match c {
            "id" => Kind::Int,
            _ => Kind::Text,
        };
        let up = Edit::Update { key: vec![("id".into(), Some("3".into()))], set: vec![("name".into(), None)] };
        assert_eq!(Dialect::SQLITE.edit(&obj, &up, &kinds), "UPDATE \"t\" SET \"name\" = NULL WHERE \"id\" = 3");
        let ins = Edit::Insert { values: vec![("id".into(), Some("4".into())), ("name".into(), Some("o'k".into()))] };
        assert_eq!(Dialect::SQLITE.edit(&obj, &ins, &kinds), "INSERT INTO \"t\" (\"id\", \"name\") VALUES (4, 'o''k')");
    }

    #[test]
    fn words() {
        assert_eq!(first_word("  -- hi\n /* x */ select 1"), "SELECT");
        assert!(returns_rows("with a as (select 1) select * from a"));
        assert!(is_write("update t set a=1"));
    }

    #[test]
    fn writes_later_in_script() {
        assert!(has_write("select 1;\ndrop table users", Some(Dialect::POSTGRES)));
        assert!(has_write("-- hi\nselect 1; delete from t", Some(Dialect::MYSQL)));
        assert!(!has_write("select ';drop'; select 2", Some(Dialect::POSTGRES)));
        assert!(has_write("SET k v", None));
        assert!(has_write("select 1; begin read  write; select 2", Some(Dialect::POSTGRES)));
        assert!(has_write("START TRANSACTION READ WRITE", Some(Dialect::MYSQL)));
        assert!(has_write("reset all", Some(Dialect::POSTGRES)));
        assert!(!has_write("begin read only; select 1", Some(Dialect::POSTGRES)));
    }

    #[test]
    fn mysql_dash_needs_space() {
        assert_eq!(parts("select 1--1; drop table t", Dialect::MYSQL), vec!["select 1--1", "drop table t"]);
        assert!(has_write("select 1--1; drop table t", Some(Dialect::MYSQL)));
        assert_eq!(parts("select 1 -- a; b\nselect 2;--\tc;\nselect 3", Dialect::MYSQL), vec!["select 1 -- a; b\nselect 2", "--\tc;\nselect 3"]);
        assert_eq!(parts("select 1--x; y\nselect 2", Dialect::POSTGRES), vec!["select 1--x; y\nselect 2"]);
    }

    #[test]
    fn sql_server_writes_without_semicolons() {
        let d = Some(Dialect::MSSQL);
        assert!(has_write("select 1\ndelete from t", d));
        assert!(has_write("select * from a update t set x = 1", d));
        assert!(has_write("with c as (select * from t) delete from c", d));
        assert!(!has_write("select 'delete' as [update ]]x], \"insert\" from #delete where @drop = 1 -- alter\n/* create */", d));
        assert!(!has_write("select 1\ndelete from t", Some(Dialect::POSTGRES)));
    }

    #[test]
    fn sql_server_procedures_and_select_into() {
        let d = Some(Dialect::MSSQL);
        for sql in [
            "EXEC dbo.purge_users",
            "select 1\nexecute ('drop table t')",
            "declare @rc int; exec @rc = sp_rename 'a', 'b'",
            "exec @name",
            "exec sp_help.purge",
            "purge_users 30",
            "select 1; dbo.purge_users",
            "/* nightly */ [dbo].[purge_users]",
            "sp_rename 'a', 'b'",
            "sp_who exec purge_users",
            "select * into backup from users",
            "select * into /* #t */ [dbo].[backup] from users",
        ] {
            assert!(has_write(sql, d), "{sql}");
        }

        for sql in [
            "exec sp_help 'users'",
            "exec @rc = sys.sp_columns @table_name = 'users'",
            "sp_helptext 'dbo.purge_users'",
            "sp_who2",
            "execute as user = 'sam'",
            "select * into #recent from users select * from #recent",
            "fetch next from c into @id",
            "declare @n int = 1 select @n",
            "if exists (select 1 from [exec]) print 'into'",
            "(select 1) union (select 2)",
            "with c as (select 1 as a) select * from c",
            "select 1;\nGO",
            "select\u{a0}[into], \"exec\" from caf\u{e9} -- exec x",
        ] {
            assert!(!has_write(sql, d), "{sql}");
        }

        assert!(!has_write("purge_users 30", Some(Dialect::POSTGRES)));
    }
}
