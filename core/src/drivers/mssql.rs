use anyhow::Result;
use async_trait::async_trait;
use futures::StreamExt;
use tiberius::{AuthMethod, Client, ColumnData, ColumnType, Config, EncryptionLevel, FromSql};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

use crate::engine::ConnConfig;
use crate::model::{Column, Output};
use crate::sql::{first_word, returns_rows};
use crate::value::hex;
use crate::{SqlConn, catalog, sql::Dialect};

use super::ROW_CAP;

pub struct Ms {
    client: Client<Compat<TcpStream>>,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    let mut config = Config::new();
    config.host(&cfg.host);
    config.port(cfg.port);
    config.authentication(AuthMethod::sql_server(&cfg.user, &cfg.password));
    config.application_name("Quarry");
    config.trust_cert();
    if !cfg.database.is_empty() {
        config.database(&cfg.database);
    }

    let level = match cfg.tls {
        true => EncryptionLevel::Required,
        false => EncryptionLevel::Off,
    };
    config.encryption(level);

    let tcp = TcpStream::connect(config.get_addr()).await?;
    tcp.set_nodelay(true)?;
    let client = Client::connect(config, tcp.compat_write()).await?;

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::MSSQL, Ms { client }, &catalog::MSSQL)))
}

fn type_name(t: ColumnType) -> &'static str {
    match t {
        ColumnType::Bit | ColumnType::Bitn => "bit",
        ColumnType::Int1 => "tinyint",
        ColumnType::Int2 => "smallint",
        ColumnType::Int4 | ColumnType::Intn => "int",
        ColumnType::Int8 => "bigint",
        ColumnType::Float4 => "real",
        ColumnType::Float8 | ColumnType::Floatn => "float",
        ColumnType::Money | ColumnType::Money4 => "money",
        ColumnType::Decimaln | ColumnType::Numericn => "decimal",
        ColumnType::Guid => "uniqueidentifier",
        ColumnType::Datetime | ColumnType::Datetimen | ColumnType::Datetime4 => "datetime",
        ColumnType::Daten => "date",
        ColumnType::Timen => "time",
        ColumnType::Datetime2 => "datetime2",
        ColumnType::DatetimeOffsetn => "datetimeoffset",
        ColumnType::BigVarBin | ColumnType::BigBinary | ColumnType::Image => "varbinary",
        ColumnType::Xml => "xml",
        ColumnType::Udt | ColumnType::SSVariant => "sql_variant",
        _ => "nvarchar",
    }
}

fn chrono_text<'a, T: FromSql<'a> + ToString>(data: &'a ColumnData<'static>) -> Option<String> {
    T::from_sql(data).ok().flatten().map(|v| v.to_string())
}

fn cell(data: &ColumnData<'static>) -> Option<String> {
    match data {
        ColumnData::U8(v) => v.map(|x| x.to_string()),
        ColumnData::I16(v) => v.map(|x| x.to_string()),
        ColumnData::I32(v) => v.map(|x| x.to_string()),
        ColumnData::I64(v) => v.map(|x| x.to_string()),
        ColumnData::F32(v) => v.map(|x| x.to_string()),
        ColumnData::F64(v) => v.map(|x| x.to_string()),
        ColumnData::Bit(v) => v.map(|x| x.to_string()),
        ColumnData::String(v) => v.as_ref().map(|s| s.to_string()),
        ColumnData::Guid(v) => v.map(|g| g.to_string().to_uppercase()),
        ColumnData::Binary(v) => v.as_ref().map(|b| hex(b)),
        ColumnData::Numeric(v) => v.map(|n| n.to_string()),
        ColumnData::Xml(v) => v.as_ref().map(|x| x.to_string()),
        ColumnData::DateTime(_) | ColumnData::SmallDateTime(_) | ColumnData::DateTime2(_) => chrono_text::<chrono::NaiveDateTime>(data),
        ColumnData::Date(_) => chrono_text::<chrono::NaiveDate>(data),
        ColumnData::Time(_) => chrono_text::<chrono::NaiveTime>(data),
        ColumnData::DateTimeOffset(_) => chrono_text::<chrono::DateTime<chrono::FixedOffset>>(data),
    }
}

impl Ms {
    async fn rows(&mut self, sql: &str) -> Result<Output> {
        let mut stream = self.client.simple_query(sql).await?;
        let mut out = Output::default();
        let cols = stream.columns().await?.map(|c| c.to_vec()).unwrap_or_default();
        out.columns = cols.iter().map(|c| Column::new(c.name(), type_name(c.column_type()))).collect();

        let mut rows = stream.into_row_stream();
        while let Some(row) = rows.next().await {
            let row = row?;
            if out.rows.len() >= ROW_CAP {
                out.truncated = true;
                continue;
            }

            out.rows.push(row.cells().map(|(_, d)| cell(d)).collect());
        }

        Ok(out)
    }

    async fn command(&mut self, sql: &str) -> Result<Output> {
        let batch = format!("{sql}\n;SELECT CAST(@@ROWCOUNT AS bigint) AS affected");
        let results = self.client.simple_query(batch).await?.into_results().await?;
        let mut out = Output::default();
        out.affected = results.last().and_then(|r| r.first()).and_then(|row| row.get::<i64, _>(0)).map(|n| n as u64);

        Ok(out)
    }
}

#[async_trait]
impl SqlConn for Ms {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        let word = first_word(sql);
        if returns_rows(sql) || word == "EXEC" || word == "EXECUTE" || word == "SP" {
            return self.rows(sql).await;
        }

        self.command(sql).await
    }
}
