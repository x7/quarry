use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Engine {
    Postgres,
    CockroachDb,
    Redshift,
    Greenplum,
    Yugabyte,
    MySql,
    MariaDb,
    TiDb,
    SingleStore,
    Sqlite,
    DuckDb,
    LibSql,
    CloudflareD1,
    SqlServer,
    ClickHouse,
    Cassandra,
    Redis,
    MongoDb,
    Elasticsearch,
    DynamoDb,
    InfluxDb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Postgres,
    MySql,
    Sqlite,
    DuckDb,
    SqlServer,
    ClickHouse,
    Cassandra,
    Redis,
    Mongo,
    Elastic,
    Dynamo,
    Influx,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Host,
    User,
    Password,
    Database,
    File,
    Url,
    Token,
    Org,
    Region,
    Account,
}

pub struct EngineInfo {
    pub label: &'static str,
    pub short: &'static str,
    pub family: Family,
    pub port: u16,
    pub user: &'static str,
    pub fields: &'static [Field],
    pub schemes: &'static [&'static str],
}

const NET: &[Field] = &[Field::Host, Field::User, Field::Password, Field::Database];
const FILE: &[Field] = &[Field::File];

impl Engine {
    pub const ALL: [Engine; 21] = [
        Engine::Postgres,
        Engine::MySql,
        Engine::MariaDb,
        Engine::Sqlite,
        Engine::SqlServer,
        Engine::Redis,
        Engine::MongoDb,
        Engine::DuckDb,
        Engine::ClickHouse,
        Engine::CockroachDb,
        Engine::Cassandra,
        Engine::Elasticsearch,
        Engine::DynamoDb,
        Engine::InfluxDb,
        Engine::LibSql,
        Engine::CloudflareD1,
        Engine::Redshift,
        Engine::Greenplum,
        Engine::Yugabyte,
        Engine::TiDb,
        Engine::SingleStore,
    ];

    pub fn info(self) -> EngineInfo {
        let net = |label, short, family, port, user, schemes| EngineInfo { label, short, family, port, user, fields: NET, schemes };

        match self {
            Engine::Postgres => net("PostgreSQL", "PG", Family::Postgres, 5432, "postgres", &["postgres", "postgresql"]),
            Engine::CockroachDb => net("CockroachDB", "CR", Family::Postgres, 26257, "root", &["cockroachdb", "cockroach"]),
            Engine::Redshift => net("Amazon Redshift", "RS", Family::Postgres, 5439, "awsuser", &["redshift"]),
            Engine::Greenplum => net("Greenplum", "GP", Family::Postgres, 5432, "gpadmin", &["greenplum"]),
            Engine::Yugabyte => net("YugabyteDB", "YB", Family::Postgres, 5433, "yugabyte", &["yugabyte", "yugabytedb"]),
            Engine::MySql => net("MySQL", "MY", Family::MySql, 3306, "root", &["mysql"]),
            Engine::MariaDb => net("MariaDB", "MA", Family::MySql, 3306, "root", &["mariadb"]),
            Engine::TiDb => net("TiDB", "TI", Family::MySql, 4000, "root", &["tidb"]),
            Engine::SingleStore => net("SingleStore", "SS", Family::MySql, 3306, "root", &["singlestore", "memsql"]),
            Engine::SqlServer => net("SQL Server", "MS", Family::SqlServer, 1433, "sa", &["sqlserver", "mssql"]),
            Engine::Cassandra => EngineInfo {
                label: "Cassandra",
                short: "CA",
                family: Family::Cassandra,
                port: 9042,
                user: "",
                fields: &[Field::Host, Field::User, Field::Password, Field::Database],
                schemes: &["cassandra", "scylla"],
            },
            Engine::ClickHouse => EngineInfo {
                label: "ClickHouse",
                short: "CH",
                family: Family::ClickHouse,
                port: 8123,
                user: "default",
                fields: NET,
                schemes: &["clickhouse"],
            },
            Engine::Redis => EngineInfo {
                label: "Redis",
                short: "RE",
                family: Family::Redis,
                port: 6379,
                user: "",
                fields: &[Field::Host, Field::User, Field::Password, Field::Database],
                schemes: &["redis", "rediss", "valkey"],
            },
            Engine::MongoDb => EngineInfo {
                label: "MongoDB",
                short: "MO",
                family: Family::Mongo,
                port: 27017,
                user: "",
                fields: &[Field::Host, Field::User, Field::Password, Field::Database, Field::Url],
                schemes: &["mongodb", "mongodb+srv"],
            },
            Engine::Sqlite => EngineInfo { label: "SQLite", short: "SL", family: Family::Sqlite, port: 0, user: "", fields: FILE, schemes: &["sqlite", "file"] },
            Engine::DuckDb => EngineInfo { label: "DuckDB", short: "DK", family: Family::DuckDb, port: 0, user: "", fields: FILE, schemes: &["duckdb"] },
            Engine::LibSql => EngineInfo {
                label: "libSQL / Turso",
                short: "LS",
                family: Family::Sqlite,
                port: 8080,
                user: "",
                fields: &[Field::Url, Field::Token],
                schemes: &["libsql", "turso"],
            },
            Engine::CloudflareD1 => EngineInfo {
                label: "Cloudflare D1",
                short: "D1",
                family: Family::Sqlite,
                port: 443,
                user: "",
                fields: &[Field::Account, Field::Database, Field::Token],
                schemes: &["d1"],
            },
            Engine::Elasticsearch => EngineInfo {
                label: "Elasticsearch",
                short: "ES",
                family: Family::Elastic,
                port: 9200,
                user: "elastic",
                fields: &[Field::Url, Field::User, Field::Password, Field::Token],
                schemes: &["elasticsearch", "opensearch"],
            },
            Engine::DynamoDb => EngineInfo {
                label: "DynamoDB",
                short: "DY",
                family: Family::Dynamo,
                port: 8000,
                user: "",
                fields: &[Field::Region, Field::User, Field::Password, Field::Url],
                schemes: &["dynamodb"],
            },
            Engine::InfluxDb => EngineInfo {
                label: "InfluxDB",
                short: "IX",
                family: Family::Influx,
                port: 8086,
                user: "",
                fields: &[Field::Url, Field::Org, Field::Token],
                schemes: &["influxdb"],
            },
        }
    }

    pub fn family(self) -> Family {
        self.info().family
    }

    pub fn is_sql(self) -> bool {
        !matches!(self.family(), Family::Redis | Family::Mongo | Family::Influx)
    }

    pub fn has_databases(self) -> bool {
        matches!(self.family(), Family::Postgres | Family::MySql | Family::SqlServer | Family::ClickHouse | Family::Mongo | Family::Redis)
    }

    pub fn from_scheme(scheme: &str) -> Option<Engine> {
        Engine::ALL.into_iter().find(|e| e.info().schemes.contains(&scheme))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Tag {
    #[default]
    None,
    Local,
    Dev,
    Staging,
    Production,
}

impl Tag {
    pub const ALL: [Tag; 5] = [Tag::None, Tag::Local, Tag::Dev, Tag::Staging, Tag::Production];

    pub fn label(self) -> &'static str {
        match self {
            Tag::None => "None",
            Tag::Local => "Local",
            Tag::Dev => "Development",
            Tag::Staging => "Staging",
            Tag::Production => "Production",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnConfig {
    pub id: String,
    pub name: String,
    pub engine: Engine,
    pub tag: Tag,
    pub group: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub database: String,
    pub file: String,
    pub url: String,
    pub token: String,
    pub org: String,
    pub region: String,
    pub account: String,
    pub tls: bool,
    pub read_only: bool,
    pub ssh: Option<SshConfig>,
    pub options: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub key_file: String,
}

impl Default for ConnConfig {
    fn default() -> Self {
        let mut c = ConnConfig::new(Engine::Postgres);
        c.host.clear();
        c.port = 0;
        c.user.clear();

        c
    }
}

impl ConnConfig {
    pub fn new(engine: Engine) -> Self {
        let info = engine.info();

        ConnConfig {
            id: uuid::Uuid::new_v4().to_string(),
            name: String::new(),
            engine,
            tag: Tag::None,
            group: String::new(),
            host: "127.0.0.1".into(),
            port: info.port,
            user: info.user.into(),
            password: String::new(),
            database: String::new(),
            file: String::new(),
            url: String::new(),
            token: String::new(),
            org: String::new(),
            region: String::new(),
            account: String::new(),
            tls: false,
            read_only: false,
            ssh: None,
            options: BTreeMap::new(),
        }
    }

    pub fn resolved(&self) -> ConnConfig {
        let info = self.engine.info();
        let mut c = self.clone();
        if c.port == 0 {
            c.port = info.port;
        }

        if c.host.trim().is_empty() {
            c.host = "127.0.0.1".into();
        }

        if c.user.is_empty() {
            c.user = info.user.into();
        }

        c
    }

    pub fn switch_engine(&mut self, engine: Engine) {
        let old = self.engine.info();
        let info = engine.info();
        if self.port == old.port || self.port == 0 {
            self.port = info.port;
        }

        if self.user == old.user || self.user.is_empty() {
            self.user = info.user.into();
        }

        self.engine = engine;
    }

    pub fn title(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }

        self.subtitle()
    }

    pub fn subtitle(&self) -> String {
        let fields = self.engine.info().fields;
        if fields.contains(&Field::File) {
            return self.file.rsplit('/').next().unwrap_or("").to_string();
        }

        if fields.contains(&Field::Host) {
            let db = match self.database.is_empty() {
                true => String::new(),
                false => format!("/{}", self.database),
            };

            let c = self.resolved();

            return format!("{}:{}{db}", c.host, c.port);
        }

        if !self.url.is_empty() {
            return self.url.clone();
        }

        match self.engine {
            Engine::DynamoDb => format!("aws {}", self.region),
            Engine::CloudflareD1 => format!("d1 {}", self.database),
            _ => self.engine.info().label.to_string(),
        }
    }

    pub fn http_base(&self, default_port: u16) -> String {
        if !self.url.is_empty() {
            return self.url.trim_end_matches('/').to_string();
        }

        let scheme = match self.tls {
            true => "https",
            false => "http",
        };
        let port = match self.port {
            0 => default_port,
            p => p,
        };

        format!("{scheme}://{}:{port}", self.host)
    }
}
