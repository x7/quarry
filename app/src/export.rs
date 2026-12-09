use quarry_core::{Column, Dialect, Kind};

use crate::grid::{Sel, Source};

pub struct Block {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Option<String>>>,
}

pub fn block(src: &dyn Source, sel: Option<Sel>) -> Block {
    let ncols = src.columns().len();
    let (r0, r1, c0, c1) = match sel {
        Some(s) => {
            let (a, b) = s.row_range();
            let (c, d) = s.col_range(ncols);
            (a, b, c, d)
        }
        None => (0, src.len().saturating_sub(1), 0, ncols.saturating_sub(1)),
    };
    let columns = src.columns()[c0..=c1.min(ncols.saturating_sub(1))].to_vec();
    let rows = (r0..=r1.min(src.len().saturating_sub(1))).filter(|_| src.len() > 0).map(|r| (c0..=c1).map(|c| src.value(r, c).map(str::to_string)).collect()).collect();

    Block { columns, rows }
}

fn tsv_field(v: &Option<String>) -> String {
    match v {
        None => "NULL".into(),
        Some(s) => s.replace(['\t', '\n'], " "),
    }
}

pub fn tsv(b: &Block, headers: bool) -> String {
    let mut lines: Vec<String> = Vec::new();
    if headers {
        lines.push(b.columns.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join("\t"));
    }

    lines.extend(b.rows.iter().map(|r| r.iter().map(tsv_field).collect::<Vec<_>>().join("\t")));

    lines.join("\n")
}

fn csv_field(v: &Option<String>) -> String {
    let s = match v {
        None => return String::new(),
        Some(s) => s,
    };
    if s.contains([',', '"', '\n', '\r']) {
        return format!("\"{}\"", s.replace('"', "\"\""));
    }

    s.clone()
}

pub fn csv(b: &Block) -> String {
    let mut out = b.columns.iter().map(|c| csv_field(&Some(c.name.clone()))).collect::<Vec<_>>().join(",");
    out.push('\n');
    for r in &b.rows {
        out.push_str(&r.iter().map(csv_field).collect::<Vec<_>>().join(","));
        out.push('\n');
    }

    out
}

fn json_value(v: &Option<String>, kind: Kind) -> serde_json::Value {
    let s = match v {
        None => return serde_json::Value::Null,
        Some(s) => s,
    };
    let parsed = match kind {
        Kind::Int | Kind::Float => s.parse::<serde_json::Number>().ok().map(serde_json::Value::Number),
        Kind::Bool => s.parse::<bool>().ok().map(serde_json::Value::Bool),
        Kind::Json => serde_json::from_str(s).ok(),
        _ => None,
    };

    parsed.unwrap_or_else(|| serde_json::Value::String(s.clone()))
}

pub fn json(b: &Block) -> String {
    let items: Vec<serde_json::Value> = b
        .rows
        .iter()
        .map(|r| {
            let map: serde_json::Map<String, serde_json::Value> = b.columns.iter().zip(r).map(|(c, v)| (c.name.clone(), json_value(v, c.kind))).collect();
            serde_json::Value::Object(map)
        })
        .collect();

    serde_json::to_string_pretty(&items).unwrap_or_default()
}

pub fn inserts(b: &Block, d: &Dialect, table: &str) -> String {
    let cols: Vec<String> = b.columns.iter().map(|c| d.ident(&c.name)).collect();
    let mut out = String::new();
    for r in &b.rows {
        let vals: Vec<String> = b.columns.iter().zip(r).map(|(c, v)| d.literal(v, c.kind)).collect();
        out.push_str(&format!("INSERT INTO {table} ({}) VALUES ({});\n", cols.join(", "), vals.join(", ")));
    }

    out
}

pub fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    text.trim_end_matches(['\n', '\r']).lines().map(|l| l.split('\t').map(|s| s.to_string()).collect()).collect()
}
