use anyhow::{Result, anyhow};

use crate::engine::{ConnConfig, Engine, Field};

pub fn parse(text: &str) -> Result<ConnConfig> {
    let text = text.trim();
    let (scheme, _) = text.split_once(':').ok_or_else(|| anyhow!("not a connection URL"))?;
    let scheme = scheme.to_ascii_lowercase();
    let engine = Engine::from_scheme(&scheme).ok_or_else(|| anyhow!("unknown scheme {scheme}"))?;
    let mut cfg = ConnConfig::new(engine);
    let fields = engine.info().fields;

    if fields.contains(&Field::File) {
        cfg.file = text.split_once(':').map(|(_, p)| p.trim_start_matches("//").to_string()).unwrap_or_default();

        return Ok(cfg);
    }

    if engine == Engine::MongoDb || (fields.contains(&Field::Url) && !fields.contains(&Field::Host)) {
        cfg.url = text.to_string();
        if engine == Engine::LibSql {
            cfg.url = text.replacen("libsql://", "https://", 1);
        }

        return Ok(cfg);
    }

    let parsed = url::Url::parse(text)?;
    cfg.host = parsed.host_str().unwrap_or("127.0.0.1").to_string();
    cfg.port = parsed.port().unwrap_or(engine.info().port);
    cfg.user = decode(parsed.username());
    cfg.password = decode(parsed.password().unwrap_or(""));
    cfg.database = decode(parsed.path().trim_start_matches('/'));
    cfg.tls = scheme == "rediss";

    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "sslmode" | "ssl" | "tls" | "encrypt" => cfg.tls = !matches!(v.as_ref(), "disable" | "false" | "0" | "off"),
            _ => {
                cfg.options.insert(k.to_string(), v.to_string());
            }
        }
    }

    Ok(cfg)
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hexpair = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hexpair) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postgres_url() {
        let c = parse("postgres://bob:p%40ss@db.example.com:6543/shop?sslmode=require").unwrap();
        assert_eq!(c.engine, Engine::Postgres);
        assert_eq!((c.host.as_str(), c.port, c.user.as_str(), c.password.as_str(), c.database.as_str(), c.tls), ("db.example.com", 6543, "bob", "p@ss", "shop", true));
    }

    #[test]
    fn sqlite_url() {
        let c = parse("sqlite:///tmp/a.db").unwrap();
        assert_eq!(c.file, "/tmp/a.db");
    }
}
