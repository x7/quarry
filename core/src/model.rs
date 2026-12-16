use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Text,
    Int,
    Float,
    Bool,
    Time,
    Json,
    Binary,
    Uuid,
    Other,
}

impl Kind {
    pub fn numeric(self) -> bool {
        matches!(self, Kind::Int | Kind::Float)
    }

    pub fn from_type(name: &str) -> Kind {
        let mut t = name.to_ascii_lowercase();
        for wrapper in ["nullable(", "lowcardinality("] {
            if let Some(inner) = t.strip_prefix(wrapper) {
                t = inner.trim_end_matches(')').to_string();
            }
        }

        let base = t.split(['(', ' ', '[']).next().unwrap_or("").trim_start_matches('_');
        let table: &[(&[&str], Kind)] = &[
            (&["int", "int2", "int4", "int8", "integer", "smallint", "bigint", "tinyint", "mediumint", "serial", "bigserial", "smallserial", "oid", "long", "short", "byte", "counter", "varint", "hugeint", "uhugeint", "ubigint", "uinteger", "usmallint", "utinyint", "int16", "int32", "int64", "int128", "int256", "uint8", "uint16", "uint32", "uint64", "uint128", "uint256", "int8_t", "year", "bit"], Kind::Int),
            (&["float", "float4", "float8", "double", "real", "numeric", "decimal", "money", "smallmoney", "number", "float32", "float64", "decimal32", "decimal64", "decimal128", "decimal256", "half_float", "scaled_float", "unsigned_long", "n"], Kind::Float),
            (&["bool", "boolean"], Kind::Bool),
            (&["date", "time", "timetz", "timestamp", "timestamptz", "datetime", "datetime2", "datetimeoffset", "smalldatetime", "interval", "date32", "datetime64", "timeuuid", "duration", "date_nanos"], Kind::Time),
            (&["json", "jsonb", "map", "object", "nested", "flattened", "m", "l", "array", "list", "struct", "tuple", "set", "frozen", "variant", "ss", "ns", "bs"], Kind::Json),
            (&["bytea", "blob", "binary", "varbinary", "longblob", "mediumblob", "tinyblob", "image", "bytes", "b", "geometry", "geography", "point"], Kind::Binary),
            (&["uuid", "uniqueidentifier"], Kind::Uuid),
            (&["text", "varchar", "char", "character", "nvarchar", "nchar", "ntext", "string", "s", "keyword", "name", "citext", "bpchar", "enum", "inet", "cidr", "macaddr", "xml", "fixedstring", "lowcardinality", "ascii", "clob", "nclob", "varchar2", "nvarchar2", "tinytext", "mediumtext", "longtext", "wildcard", "match_only_text", "ip", "utf8", "largeutf8", "utf8view"], Kind::Text),
        ];

        for (names, kind) in table {
            if names.contains(&base) {
                return *kind;
            }
        }

        if t.contains("int") {
            return Kind::Int;
        }

        if t.contains("char") || t.contains("text") || t.contains("string") {
            return Kind::Text;
        }

        if t.contains("time") || t.contains("date") {
            return Kind::Time;
        }

        if t.ends_with("[]") || t.starts_with("array") || t.starts_with("map") {
            return Kind::Json;
        }

        Kind::Other
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub type_name: String,
    pub kind: Kind,
}

impl Column {
    pub fn new(name: impl Into<String>, type_name: impl Into<String>) -> Self {
        let type_name = type_name.into();
        let kind = Kind::from_type(&type_name);

        Column { name: name.into(), type_name, kind }
    }
}

pub type Cell = Option<String>;
pub type Row = Vec<Cell>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Output {
    pub statement: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    pub affected: Option<u64>,
    pub message: Option<String>,
    pub elapsed_ms: f64,
    pub truncated: bool,
}

impl Output {
    pub fn rows_only(columns: Vec<Column>, rows: Vec<Row>) -> Self {
        Output { columns, rows, ..Default::default() }
    }

    pub fn message(msg: impl Into<String>) -> Self {
        Output { message: Some(msg.into()), ..Default::default() }
    }

    pub fn has_grid(&self) -> bool {
        !self.columns.is_empty()
    }

    pub fn col(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn get(&self, row: usize, name: &str) -> Option<&str> {
        let idx = self.col(name)?;

        self.rows.get(row)?.get(idx)?.as_deref()
    }

    pub fn text(&self, row: usize, name: &str) -> String {
        self.get(row, name).unwrap_or("").to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjKind {
    Table,
    View,
    MatView,
    Function,
    Procedure,
    Sequence,
    Collection,
    Index,
    Keyspace,
    Measurement,
    Type,
}

impl ObjKind {
    pub fn label(self) -> &'static str {
        match self {
            ObjKind::Table => "Tables",
            ObjKind::View => "Views",
            ObjKind::MatView => "Materialized views",
            ObjKind::Function => "Functions",
            ObjKind::Procedure => "Procedures",
            ObjKind::Sequence => "Sequences",
            ObjKind::Collection => "Collections",
            ObjKind::Index => "Indices",
            ObjKind::Keyspace => "Keys",
            ObjKind::Measurement => "Measurements",
            ObjKind::Type => "Types",
        }
    }

    pub fn browsable(self) -> bool {
        matches!(self, ObjKind::Table | ObjKind::View | ObjKind::MatView | ObjKind::Collection | ObjKind::Index | ObjKind::Keyspace | ObjKind::Measurement)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ObjRef {
    pub schema: Option<String>,
    pub name: String,
    pub kind: ObjKind,
}

impl ObjRef {
    pub fn new(schema: Option<&str>, name: &str, kind: ObjKind) -> Self {
        ObjRef { schema: schema.map(str::to_string), name: name.to_string(), kind }
    }

    pub fn display(&self) -> String {
        match &self.schema {
            Some(s) => format!("{s}.{}", self.name),
            None => self.name.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Obj {
    pub obj: ObjRef,
    pub rows: Option<u64>,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SchemaNode {
    pub name: String,
    pub objects: Vec<Obj>,
}

#[derive(Clone, Debug, Default)]
pub struct ColumnInfo {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub default: Option<String>,
    pub primary: bool,
    pub comment: Option<String>,
    pub extra: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct IndexInfo {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub primary: bool,
    pub method: Option<String>,
    pub def: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
    pub on_delete: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Structure {
    pub columns: Vec<ColumnInfo>,
    pub indexes: Vec<IndexInfo>,
    pub foreign_keys: Vec<ForeignKey>,
    pub ddl: Option<String>,
}

impl Structure {
    pub fn primary_key(&self) -> Vec<String> {
        let mut pk: Vec<String> = self.columns.iter().filter(|c| c.primary).map(|c| c.name.clone()).collect();
        if !pk.is_empty() {
            return pk;
        }

        if let Some(idx) = self.indexes.iter().find(|i| i.primary) {
            pk = idx.columns.clone();
        }

        pk
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Contains,
    NotContains,
    StartsWith,
    In,
    IsNull,
    NotNull,
}

impl Op {
    pub const ALL: [Op; 12] = [Op::Eq, Op::Ne, Op::Lt, Op::Gt, Op::Le, Op::Ge, Op::Contains, Op::NotContains, Op::StartsWith, Op::In, Op::IsNull, Op::NotNull];

    pub fn label(self) -> &'static str {
        match self {
            Op::Eq => "=",
            Op::Ne => "<>",
            Op::Lt => "<",
            Op::Gt => ">",
            Op::Le => "<=",
            Op::Ge => ">=",
            Op::Contains => "contains",
            Op::NotContains => "not contains",
            Op::StartsWith => "starts with",
            Op::In => "in",
            Op::IsNull => "is null",
            Op::NotNull => "is not null",
        }
    }

    pub fn unary(self) -> bool {
        matches!(self, Op::IsNull | Op::NotNull)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    pub column: String,
    pub op: Op,
    pub value: String,
}

#[derive(Clone, Debug, Default)]
pub struct Browse {
    pub limit: u64,
    pub offset: u64,
    pub sort: Vec<(String, bool)>,
    pub filters: Vec<Filter>,
    pub raw: String,
}

#[derive(Clone, Debug)]
pub enum Edit {
    Update { key: Vec<(String, Cell)>, set: Vec<(String, Cell)> },
    Insert { values: Vec<(String, Cell)> },
    Delete { key: Vec<(String, Cell)> },
}

impl Edit {
    pub fn cells(&self) -> impl Iterator<Item = &(String, Cell)> {
        let (first, second): (&[_], &[_]) = match self {
            Edit::Update { key, set } => (key, set),
            Edit::Insert { values } => (values, &[]),
            Edit::Delete { key } => (key, &[]),
        };

        first.iter().chain(second)
    }
}
