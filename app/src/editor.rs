use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{Align2, Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use quarry_core::Engine;

use crate::theme::{Face, MONO, SMALL, Theme, fmt, paint};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Sql,
    Redis,
    Mongo,
    Flux,
    Console,
}

impl Lang {
    pub fn of(engine: Engine) -> Lang {
        match engine {
            Engine::Redis => Lang::Redis,
            Engine::MongoDb => Lang::Mongo,
            Engine::InfluxDb => Lang::Flux,
            _ => Lang::Sql,
        }
    }
}

const SQL_KW: &[&str] = &[
    "ADD", "ALL", "ALTER", "AND", "ANY", "AS", "ASC", "BEGIN", "BETWEEN", "BY", "CASCADE", "CASE", "CAST", "CHECK", "COLLATE", "COLUMN", "COMMIT", "CONSTRAINT", "CREATE", "CROSS",
    "CURRENT_DATE", "CURRENT_TIMESTAMP", "DATABASE", "DEFAULT", "DELETE", "DESC", "DESCRIBE", "DISTINCT", "DROP", "ELSE", "END", "EXCEPT", "EXEC", "EXISTS", "EXPLAIN", "FALSE",
    "FETCH", "FILTER", "FOREIGN", "FROM", "FULL", "FUNCTION", "GRANT", "GROUP", "HAVING", "IF", "ILIKE", "IN", "INDEX", "INNER", "INSERT", "INTERSECT", "INTERVAL", "INTO", "IS",
    "JOIN", "KEY", "LATERAL", "LEFT", "LIKE", "LIMIT", "MATERIALIZED", "NATURAL", "NOT", "NULL", "NULLS", "OFFSET", "ON", "OR", "ORDER", "OUTER", "OVER", "PARTITION",
    "PRIMARY", "PROCEDURE", "RECURSIVE", "REFERENCES", "RENAME", "REPLACE", "RETURNING", "RIGHT", "ROLLBACK", "ROW", "ROWS", "SCHEMA", "SELECT", "SET", "SHOW", "TABLE", "THEN",
    "TO", "TOP", "TRANSACTION", "TRUE", "TRUNCATE", "UNION", "UNIQUE", "UPDATE", "USE", "USING", "VALUES", "VIEW", "WHEN", "WHERE", "WINDOW", "WITH", "ALLOW", "FILTERING",
    "PRAGMA", "VACUUM", "ANALYZE", "TEMP", "TEMPORARY", "SEQUENCE", "TRIGGER", "EXTENSION", "OWNER", "ONLY", "IGNORE", "DUPLICATE", "CONFLICT", "DO", "NOTHING", "ENGINE",
    "FORMAT", "SETTINGS", "FINAL", "SAMPLE", "PREWHERE", "ARRAY", "KEYSPACE", "VALUE", "MISSING",
];

const SQL_TYPES: &[&str] = &[
    "INT", "INTEGER", "BIGINT", "SMALLINT", "TINYINT", "SERIAL", "BIGSERIAL", "TEXT", "VARCHAR", "CHAR", "BOOLEAN", "BOOL", "DATE", "TIME", "TIMESTAMP", "TIMESTAMPTZ", "NUMERIC",
    "DECIMAL", "REAL", "FLOAT", "DOUBLE", "PRECISION", "JSON", "JSONB", "UUID", "BYTEA", "BLOB", "NVARCHAR", "DATETIME", "DATETIME2", "MONEY", "STRING", "UINT32", "UINT64",
];

const SQL_FUNCS: &[&str] = &[
    "COUNT", "SUM", "AVG", "MIN", "MAX", "COALESCE", "NULLIF", "NOW", "LOWER", "UPPER", "LENGTH", "SUBSTRING", "TRIM", "ROUND", "ABS", "ROW_NUMBER", "RANK", "DENSE_RANK",
    "LAG", "LEAD", "DATE_TRUNC", "EXTRACT", "TO_CHAR", "STRING_AGG", "ARRAY_AGG", "JSON_AGG", "CONCAT", "GROUP_CONCAT", "IFNULL", "ISNULL", "GETDATE", "DATEADD", "DATEDIFF",
];

const REDIS_CMDS: &[&str] = &[
    "GET", "SET", "DEL", "EXISTS", "EXPIRE", "TTL", "PTTL", "PERSIST", "KEYS", "SCAN", "TYPE", "RENAME", "INCR", "DECR", "INCRBY", "MGET", "MSET", "APPEND", "STRLEN", "HGET",
    "HSET", "HGETALL", "HDEL", "HKEYS", "HVALS", "HLEN", "HSCAN", "LPUSH", "RPUSH", "LPOP", "RPOP", "LRANGE", "LLEN", "LREM", "SADD", "SREM", "SMEMBERS", "SCARD", "SISMEMBER",
    "SSCAN", "ZADD", "ZREM", "ZRANGE", "ZREVRANGE", "ZSCORE", "ZCARD", "ZRANGEBYSCORE", "ZSCAN", "XADD", "XRANGE", "XREVRANGE", "XLEN", "INFO", "DBSIZE", "FLUSHDB", "PING",
    "SELECT", "CONFIG", "CLIENT", "MEMORY", "OBJECT", "PUBLISH", "SUBSCRIBE", "EVAL", "JSON.GET", "JSON.SET", "UNLINK", "SETEX", "SETNX", "GETDEL", "COPY",
];

const MONGO_WORDS: &[&str] = &[
    "db", "find", "findOne", "aggregate", "countDocuments", "estimatedDocumentCount", "distinct", "insertOne", "insertMany", "updateOne", "updateMany", "replaceOne", "deleteOne",
    "deleteMany", "drop", "createIndex", "getIndexes", "sort", "limit", "skip", "runCommand", "getCollection", "createCollection", "stats", "show", "collections", "dbs",
    "$match", "$group", "$sort", "$limit", "$project", "$lookup", "$unwind", "$set", "$inc", "$push", "$pull", "$in", "$nin", "$gt", "$gte", "$lt", "$lte", "$ne", "$eq",
    "$exists", "$regex", "$and", "$or", "$not", "$sum", "$avg", "$count", "$addFields",
];

const FLUX_WORDS: &[&str] = &[
    "from", "range", "filter", "map", "yield", "group", "sort", "limit", "pivot", "aggregateWindow", "mean", "sum", "count", "last", "first", "keep", "drop", "rename", "import",
    "fn", "and", "or", "not", "exists", "if", "then", "else", "return", "bucket", "start", "stop", "columns", "every", "true", "false",
];

pub fn keywords(lang: Lang) -> Vec<&'static str> {
    match lang {
        Lang::Sql => SQL_KW.iter().chain(SQL_TYPES).chain(SQL_FUNCS).copied().collect(),
        Lang::Redis => REDIS_CMDS.to_vec(),
        Lang::Mongo => MONGO_WORDS.to_vec(),
        Lang::Flux => FLUX_WORDS.to_vec(),
        Lang::Console => vec!["GET", "POST", "PUT", "DELETE", "_search", "_count", "_mapping", "_cat", "indices", "query", "match", "term", "bool", "size", "from", "sort", "aggs"],
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tok {
    Plain,
    Keyword,
    Type,
    Func,
    Str,
    Num,
    Comment,
    Punct,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$' || c == '.'
}

fn classify(word: &str, next: Option<char>, lang: Lang, first: bool) -> Tok {
    let up = word.to_ascii_uppercase();
    match lang {
        Lang::Sql if SQL_KW.contains(&up.as_str()) => Tok::Keyword,
        Lang::Sql if SQL_TYPES.contains(&up.as_str()) => Tok::Type,
        Lang::Sql | Lang::Flux if next == Some('(') => Tok::Func,
        Lang::Redis if first && REDIS_CMDS.contains(&up.as_str()) => Tok::Keyword,
        Lang::Console if first && ["GET", "POST", "PUT", "DELETE", "HEAD"].contains(&up.as_str()) => Tok::Keyword,
        Lang::Mongo if word.starts_with('$') || word == "db" => Tok::Keyword,
        Lang::Mongo if next == Some('(') => Tok::Func,
        Lang::Flux if FLUX_WORDS.contains(&word) => Tok::Keyword,
        _ if word.chars().next().is_some_and(|c| c.is_ascii_digit()) => Tok::Num,
        _ => Tok::Plain,
    }
}

fn comment_start(chars: &[char], i: usize, lang: Lang) -> Option<&'static str> {
    let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
    match (lang, two.as_str()) {
        (Lang::Sql, "--") => Some("\n"),
        (_, "/*") if lang != Lang::Redis => Some("*/"),
        (Lang::Mongo | Lang::Flux | Lang::Console, "//") => Some("\n"),
        (Lang::Redis | Lang::Console, _) if chars[i] == '#' => Some("\n"),
        _ => None,
    }
}

fn scan_until(chars: &[char], i: usize, end: &str) -> usize {
    let e: Vec<char> = end.chars().collect();
    let mut j = i + 1;
    while j < chars.len() {
        if chars[j..].starts_with(&e) {
            return match end {
                "\n" => j,
                _ => j + e.len(),
            };
        }

        j += 1;
    }

    chars.len()
}

fn scan_string(chars: &[char], i: usize) -> usize {
    let q = chars[i];
    let mut j = i + 1;
    while j < chars.len() {
        if chars[j] == '\\' && q != '`' {
            j += 2;
            continue;
        }

        if chars[j] == q {
            return j + 1;
        }

        j += 1;
    }

    chars.len()
}

pub fn tokens(text: &str, lang: Lang) -> Vec<(usize, usize, u8)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < chars.len() {
        let c = chars[i];
        let (end, tok) = match comment_start(&chars, i, lang) {
            Some(close) => (scan_until(&chars, i, close), Tok::Comment),
            None if c == '\'' || c == '"' || c == '`' => (scan_string(&chars, i), Tok::Str),
            None if is_word(c) => {
                let mut j = i;
                while j < chars.len() && is_word(chars[j]) {
                    j += 1;
                }

                let word: String = chars[i..j].iter().collect();
                (j, classify(&word, chars.get(j).copied(), lang, line_start))
            }
            None if "(),;[]{}=<>+-*/%:!|".contains(c) => (i + 1, Tok::Punct),
            None => (i + 1, Tok::Plain),
        };
        if c == '\n' {
            line_start = true;
        }

        if !c.is_whitespace() {
            line_start = false;
        }

        out.push((i, end, tok as u8));
        i = end;
    }

    out
}

fn tok_color(th: &Theme, t: u8) -> (egui::Color32, Face) {
    match t {
        x if x == Tok::Keyword as u8 => (th.keyword, Face::MonoBold),
        x if x == Tok::Type as u8 => (th.json, Face::Mono),
        x if x == Tok::Func as u8 => (th.func, Face::Mono),
        x if x == Tok::Str as u8 => (th.string, Face::Mono),
        x if x == Tok::Num as u8 => (th.num, Face::Mono),
        x if x == Tok::Comment as u8 => (th.comment, Face::MonoItalic),
        x if x == Tok::Punct as u8 => (th.dim, Face::Mono),
        _ => (th.text, Face::Mono),
    }
}

pub fn highlight(th: &Theme, text: &str, lang: Lang, size: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let byte_idx: Vec<usize> = text.char_indices().map(|(b, _)| b).chain(std::iter::once(text.len())).collect();
    for (s, e, t) in tokens(text, lang) {
        let (color, face) = tok_color(th, t);
        job.append(&text[byte_idx[s]..byte_idx[e]], 0.0, fmt(size, 400.0, color, face));
    }

    job
}

#[derive(Default, Clone)]
pub struct Words {
    pub keywords: Vec<String>,
    pub tables: Vec<String>,
    pub columns: Vec<(String, String)>,
}

pub struct Completion {
    items: Vec<(String, &'static str)>,
    sel: usize,
    start: usize,
    moved: bool,
}

#[derive(Default)]
pub struct EditorState {
    pub cursor: usize,
    pub selection: Option<(usize, usize)>,
    pub completion: Option<Completion>,
    pub focus: bool,
    pub insert: Option<String>,
}

#[derive(Default)]
pub struct EditorOut {
    pub changed: bool,
    pub run_current: bool,
    pub run_all: bool,
}

fn candidates(words: &Words, text: &[char], start: usize, prefix: &str) -> Vec<(String, &'static str)> {
    let lower = prefix.to_lowercase();
    let qualifier: Option<String> = match start > 0 && text[start - 1] == '.' {
        true => {
            let mut j = start - 1;
            while j > 0 && (text[j - 1].is_alphanumeric() || text[j - 1] == '_') {
                j -= 1;
            }

            Some(text[j..start - 1].iter().collect::<String>().to_lowercase())
        }
        false => None,
    };
    let mut out: Vec<(String, &'static str)> = Vec::new();
    let mut push = |w: &str, kind: &'static str| {
        if w.to_lowercase().starts_with(&lower) && !w.eq_ignore_ascii_case(prefix) && !out.iter().any(|(x, _)| x == w) {
            out.push((w.to_string(), kind));
        }
    };
    for (t, c) in &words.columns {
        if qualifier.as_ref().is_none_or(|q| t.to_lowercase() == *q || t.to_lowercase().ends_with(&format!(".{q}"))) {
            push(c, "column");
        }
    }

    if qualifier.is_none() {
        for t in &words.tables {
            push(t, "table");
        }

        for k in &words.keywords {
            push(k, "keyword");
        }
    }

    out.sort_by_key(|(w, kind)| (*kind == "keyword", !w.to_lowercase().starts_with(&lower), w.len()));
    out.truncate(40);

    out
}

pub fn show(ui: &mut Ui, th: &Theme, id: Id, text: &mut String, lang: Lang, words: &Words, st: &mut EditorState) -> EditorOut {
    let mut out = EditorOut::default();
    let edit_id = id.with("text");
    let has_focus = ui.memory(|m| m.has_focus(edit_id));

    if has_focus {
        out.run_all = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter));
        out.run_current = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
    }

    let accepted = handle_completion_keys(ui, st, has_focus);
    if let Some((start, word)) = accepted.clone() {
        replace_range(text, start, st.cursor, &word);
        st.cursor = start + word.chars().count();
        set_cursor(ui, edit_id, st.cursor);
        out.changed = true;
    }

    if let Some(ins) = st.insert.take() {
        let at = st.cursor.min(text.chars().count());
        replace_range(text, at, at, &ins);
        st.cursor = at + ins.chars().count();
        set_cursor(ui, edit_id, st.cursor);
        st.focus = true;
        out.changed = true;
    }

    let row_h = ui.fonts_mut(|f| f.row_height(&egui::FontId::monospace(MONO + 0.5)));
    let gutter = 46.0;
    let frame_rect = ui.available_rect_before_wrap();
    ui.painter().rect_filled(frame_rect, 0.0, th.surface);

    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let mut job = highlight(th, buf.as_str(), lang, MONO + 0.5);
        job.wrap.max_width = wrap;
        ui.fonts_mut(|f| f.layout_job(job))
    };

    let scroll = egui::ScrollArea::both().id_salt(id.with("scroll")).auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let lines = text.split('\n').count().max(1);
            let (grect, _) = ui.allocate_exact_size(vec2(gutter, (lines as f32 * row_h + 16.0).max(ui.available_height())), Sense::hover());
            let edit = egui::TextEdit::multiline(text)
                .id(edit_id)
                .frame(egui::Frame::NONE)
                .code_editor()
                .font(egui::FontId::monospace(MONO + 0.5))
                .desired_width(f32::INFINITY)
                .desired_rows(8)
                .lock_focus(true)
                .margin(vec2(6.0, 8.0))
                .layouter(&mut layouter);
            let res = edit.show(ui);
            paint_gutter(ui, th, grect, &res.galley, res.galley_pos.y, st.cursor, text);

            res
        })
        .inner
    });

    let res = scroll.inner;

    if st.focus {
        res.response.request_focus();
        st.focus = false;
    }

    if res.response.changed() {
        out.changed = true;
    }

    if let Some(range) = res.cursor_range {
        let (p, s) = (range.primary.index.0, range.secondary.index.0);
        st.cursor = p;
        let (a, b) = (p.min(s), p.max(s));
        st.selection = Some((a, b)).filter(|(a, b)| a != b);
    }

    update_completion(st, text, words, res.response.changed() && accepted.is_none());
    if res.response.has_focus() {
        draw_completion(ui, th, st, &res);
    }

    if !res.response.has_focus() {
        st.completion = None;
    }

    out
}

fn paint_gutter(ui: &Ui, th: &Theme, rect: Rect, galley: &egui::Galley, top: f32, cursor: usize, text: &str) {
    let p = ui.painter();
    p.rect_filled(rect, 0.0, th.surface);
    p.line_segment([pos2(rect.right() - 0.5, rect.top()), pos2(rect.right() - 0.5, rect.bottom())], Stroke::new(1.0, th.line_soft));
    let current = text.chars().take(cursor).filter(|c| *c == '\n').count();
    let clip = ui.clip_rect();
    let mut line = 0;
    let mut fresh = true;
    for row in &galley.rows {
        let y = top + row.rect().center().y;
        let visible = y > clip.top() - 20.0 && y < clip.bottom() + 20.0;
        if fresh && visible {
            let col = match line == current {
                true => th.dim,
                false => th.faint.gamma_multiply(0.8),
            };
            paint(p, pos2(rect.right() - 10.0, y), Align2::RIGHT_CENTER, &(line + 1).to_string(), SMALL, 400.0, col, Face::Mono);
        }

        fresh = row.ends_with_newline;
        if fresh {
            line += 1;
        }
    }
}

fn handle_completion_keys(ui: &mut Ui, st: &mut EditorState, focus: bool) -> Option<(usize, String)> {
    let comp = st.completion.as_mut().filter(|_| focus)?;
    if comp.items.is_empty() {
        return None;
    }

    let n = comp.items.len();
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
        comp.sel = (comp.sel + 1) % n;
        comp.moved = true;
    }

    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
        comp.sel = (comp.sel + n - 1) % n;
        comp.moved = true;
    }

    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        st.completion = None;

        return None;
    }

    let moved = comp.moved;
    let accept = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab) || (moved && i.consume_key(Modifiers::NONE, Key::Enter)));
    if !accept {
        return None;
    }

    let picked = (comp.start, comp.items[comp.sel].0.clone());
    st.completion = None;

    Some(picked)
}

fn replace_range(text: &mut String, start: usize, end: usize, with: &str) {
    let b0 = text.char_indices().nth(start).map(|(b, _)| b).unwrap_or(text.len());
    let b1 = text.char_indices().nth(end).map(|(b, _)| b).unwrap_or(text.len());
    text.replace_range(b0..b1.max(b0), with);
}

pub fn set_cursor(ui: &Ui, id: Id, at: usize) {
    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ui.ctx(), id);
}

fn update_completion(st: &mut EditorState, text: &str, words: &Words, typed: bool) {
    if !typed {
        return;
    }

    let chars: Vec<char> = text.chars().collect();
    let cur = st.cursor.min(chars.len());
    let mut start = cur;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_' || chars[start - 1] == '$') {
        start -= 1;
    }

    let prefix: String = chars[start..cur].iter().collect();
    let after_dot = start > 0 && chars[start - 1] == '.';
    if prefix.is_empty() && !after_dot {
        st.completion = None;

        return;
    }

    let items = candidates(words, &chars, start, &prefix);
    st.completion = match items.is_empty() {
        true => None,
        false => Some(Completion { items, sel: 0, start, moved: false }),
    };
}

fn draw_completion(ui: &Ui, th: &Theme, st: &EditorState, res: &egui::text_edit::TextEditOutput) {
    let comp = match &st.completion {
        Some(c) if !c.items.is_empty() => c,
        _ => return,
    };
    let cursor_pos = res.galley.pos_from_cursor(CCursor::new(st.cursor));
    let anchor = res.galley_pos + cursor_pos.left_bottom().to_vec2() + vec2(-4.0, 4.0);
    let shown = comp.items.len().min(9);
    let first = comp.sel.saturating_sub(shown - 1).min(comp.items.len() - shown);
    let row = 24.0;
    let rect = Rect::from_min_size(anchor, vec2(300.0, shown as f32 * row + 8.0));
    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("completion"));
    let p = ui.ctx().layer_painter(layer);
    crate::theme::card(&p, rect, 6.0, th.raised);
    p.rect_stroke(rect, 6.0, Stroke::new(1.0, th.line), StrokeKind::Inside);
    for (i, (word, kind)) in comp.items.iter().enumerate().skip(first).take(shown) {
        let y = rect.top() + 4.0 + (i - first) as f32 * row;
        let r = Rect::from_min_size(pos2(rect.left() + 4.0, y), vec2(rect.width() - 8.0, row));
        if i == comp.sel {
            p.rect_filled(r, 4.0, th.sel());
        }

        let color = match *kind {
            "column" => th.num,
            "table" => th.func,
            _ => th.keyword,
        };
        p.circle_filled(pos2(r.left() + 10.0, r.center().y), 3.0, color);
        paint(&p, pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, word, MONO, 400.0, th.text, Face::Mono);
        paint(&p, pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, kind, SMALL - 0.5, 400.0, th.faint, Face::Ui);
    }
}

pub fn paragraph_at(text: &str, cursor: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let lines: Vec<(usize, usize)> = {
        let mut v = Vec::new();
        let mut s = 0;
        for (i, c) in chars.iter().enumerate() {
            if *c == '\n' {
                v.push((s, i));
                s = i + 1;
            }
        }

        v.push((s, chars.len()));
        v
    };
    let blank = |(a, b): (usize, usize)| chars[a..b].iter().all(|c| c.is_whitespace());
    let idx = lines.iter().position(|(a, b)| cursor >= *a && cursor <= *b).unwrap_or(0);
    let mut lo = idx;
    while lo > 0 && !blank(lines[lo - 1]) {
        lo -= 1;
    }

    let mut hi = idx;
    while hi + 1 < lines.len() && !blank(lines[hi + 1]) {
        hi += 1;
    }

    (lines[lo].0, lines[hi].1)
}

pub fn char_slice(text: &str, a: usize, b: usize) -> String {
    text.chars().skip(a).take(b.saturating_sub(a)).collect()
}
