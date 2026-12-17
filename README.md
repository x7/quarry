# Quarry

A fast, native database client written in Rust. One window for SQL, key-value, document, search and time-series databases.

![Quarry browsing a Postgres table](docs/screenshot.png)

## Supported databases

| Family | Engines |
| --- | --- |
| PostgreSQL wire | PostgreSQL, CockroachDB, Redshift, Greenplum, YugabyteDB |
| MySQL wire | MySQL, MariaDB, TiDB, SingleStore |
| SQLite | SQLite, libSQL / Turso, Cloudflare D1 |
| Analytics | DuckDB, ClickHouse |
| Microsoft | SQL Server, Azure SQL |
| Wide column | Cassandra, ScyllaDB |
| Key-value | Redis, Valkey, DynamoDB |
| Document | MongoDB |
| Search | Elasticsearch, OpenSearch |
| Time series | InfluxDB 2.x |

## Features

- Browse tables with server-side paging, sorting and filters
- Edit cells inline, insert, duplicate and delete rows, then commit them in one transaction
- SQL editor with highlighting, autocomplete for tables and columns, and run-at-cursor
- Native query languages for Redis commands, the Mongo shell, Flux and the Elasticsearch console
- Structure view with columns, indexes and foreign keys, plus generated DDL
- Jump from a foreign key cell straight to the row it references
- Copy as TSV, CSV, JSON or INSERT statements, and export results to files
- Command palette (Ctrl+K), saved connections with environment tags, and query history

## Testing

`core/examples/smoke.rs` runs every driver against a live server: tree, structure, browsing, paging, filters, counts, edits and a query batch. It passes against PostgreSQL, CockroachDB, MySQL, MariaDB, SQLite, DuckDB, libSQL (sqld), ClickHouse, Cassandra, Redis, MongoDB, Elasticsearch, DynamoDB Local and InfluxDB.

SQL Server and Cloudflare D1 are implemented but haven't been run against a real server yet. Redshift, Greenplum, YugabyteDB, TiDB and SingleStore go through the PostgreSQL and MySQL drivers.

```
cargo test -p quarry-core
cargo run -p quarry-core --example smoke -- <scratch dir> [engine names...]
```

## Install

Download the [latest build](https://github.com/x7/quarry/releases/latest).

- **Windows:** unpack `quarry-windows.zip` and run `quarry.exe`.
- **macOS:** unpack `quarry-macos.zip` and move `Quarry.app` to Applications. It runs on Apple silicon and Intel. The app isn't notarized, so macOS will ask you to allow it in Privacy & Security the first time.
- **Linux (x86-64):** unpack `quarry-linux.tar.gz` and run `quarry`, or `install.sh` to add it to your app menu.

## Building

```
cargo run --release -p quarry
```

Connections are stored in `~/.config/quarry/quarry.json` on Linux, `%AppData%\quarry` on Windows and `~/Library/Application Support/quarry` on macOS (override with `QUARRY_HOME`).

## Shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+K | Command palette |
| Ctrl+T | New query tab |
| Ctrl+Enter | Run the statement at the cursor |
| Ctrl+Shift+Enter | Run everything |
| Ctrl+S | Commit pending edits |
| Ctrl+R / F5 | Reload |
| Ctrl+W | Close tab |
