use egui::{Align2, Rect, Sense, Stroke, Ui, pos2, vec2};
use quarry_core::{ConnConfig, Engine, Field, Tag};

use crate::app::Cmd;
use crate::theme::{Face, SMALL, Theme, UI, clipped, paint, rich};
use crate::widgets::{Btn, Icon, button, button_icon, icon, input};

#[derive(Clone, PartialEq)]
pub enum Probe {
    Idle,
    Testing,
    Ok(String),
    Failed(String),
}

pub struct Home {
    pub search: String,
    pub draft: Option<ConnConfig>,
    pub editing_saved: bool,
    pub probe: Probe,
    pub url: String,
    pub url_err: Option<String>,
    pub picking: bool,
    pub connecting: Option<String>,
}

impl Default for Home {
    fn default() -> Self {
        Home { search: String::new(), draft: None, editing_saved: false, probe: Probe::Idle, url: String::new(), url_err: None, picking: false, connecting: None }
    }
}

pub fn ui(ui: &mut Ui, th: &Theme, home: &mut Home, conns: &[ConnConfig], open: &[String], cmds: &mut Vec<Cmd>) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, th.bg);
    let list_w = 340.0_f32.min(full.width() * 0.4);
    let list = Rect::from_min_size(full.min, vec2(list_w, full.height()));
    let form = Rect::from_min_max(pos2(list.right(), full.top()), full.max);
    ui.painter().rect_filled(list, 0.0, th.panel);
    ui.painter().line_segment([pos2(list.right() - 0.5, list.top()), pos2(list.right() - 0.5, list.bottom())], Stroke::new(1.0, th.line));

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
    connection_list(&mut child, th, home, conns, open, cmds);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(form));
    match home.draft.is_some() {
        true => form_ui(&mut child, th, home, cmds),
        false => empty(&mut child, th, home),
    }
}

fn connection_list(ui: &mut Ui, th: &Theme, home: &mut Home, conns: &[ConnConfig], open: &[String], cmds: &mut Vec<Cmd>) {
    let full = ui.max_rect();
    let mut top = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(full.min + vec2(16.0, 16.0), vec2(full.width() - 32.0, 70.0))));
    top.horizontal(|ui| {
        crate::widgets::label(ui, th, "Connections", 15.0, 650.0, None);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button_icon(ui, th, Some(Icon::Plus), "New", Btn::Primary).clicked() {
                home.draft = None;
                home.url.clear();
                home.url_err = None;
            }
        });
    });

    top.add_space(8.0);
    let r = top.add(
        egui::TextEdit::singleline(&mut home.search)
            .hint_text(rich("Search", UI, 400.0, th.faint))
            .desired_width(f32::INFINITY)
            .margin(vec2(26.0, 5.0)),
    );
    icon(top.painter(), Rect::from_center_size(pos2(r.rect.left() + 13.0, r.rect.center().y), vec2(13.0, 13.0)), Icon::Search, th.faint);

    let body = Rect::from_min_max(pos2(full.left(), full.top() + 92.0), full.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    let q = home.search.to_lowercase();
    let mut groups: Vec<String> = conns.iter().map(|c| c.group.clone()).collect();
    groups.sort();
    groups.dedup();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
        if conns.is_empty() {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                crate::widgets::label(ui, th, "No saved connections", UI, 450.0, Some(th.faint));
            });
        }

        for g in &groups {
            let items: Vec<&ConnConfig> = conns.iter().filter(|c| &c.group == g && matches(c, &q)).collect();
            if items.is_empty() {
                continue;
            }

            if !g.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    crate::widgets::label(ui, th, &g.to_uppercase(), SMALL - 0.5, 620.0, Some(th.faint));
                });
            }

            for c in items {
                conn_row(ui, th, home, c, open.contains(&c.id), cmds);
            }
        }
    });
}

fn matches(c: &ConnConfig, q: &str) -> bool {
    q.is_empty() || c.title().to_lowercase().contains(q) || c.subtitle().to_lowercase().contains(q) || c.engine.info().label.to_lowercase().contains(q)
}

fn conn_row(ui: &mut Ui, th: &Theme, home: &mut Home, c: &ConnConfig, is_open: bool, cmds: &mut Vec<Cmd>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let bg = rect.shrink2(vec2(8.0, 1.0));
    let selected = home.draft.as_ref().is_some_and(|d| d.id == c.id);
    if selected {
        ui.painter().rect_filled(bg, 4.0, th.sel());
    }

    if resp.hovered() && !selected {
        ui.painter().rect_filled(bg, 4.0, th.hover);
    }

    let x = bg.left() + 10.0;
    let right = bg.right() - 10.0;
    let mut name_w = right - x;
    if c.tag != Tag::None {
        let r = paint(ui.painter(), pos2(right, bg.top() + 14.0), Align2::RIGHT_CENTER, c.tag.label(), SMALL - 0.5, 560.0, th.tag_color(c.tag), Face::Ui);
        name_w = r.left() - x - 8.0;
    }

    let name = clipped(ui.painter(), &c.title(), UI + 0.5, 600.0, th.text, Face::Ui, name_w);
    ui.painter().galley(pos2(x, bg.top() + 14.0 - name.size().y / 2.0), name, th.text);

    let y = bg.top() + 32.0;
    let mut sub_right = right;
    if is_open {
        let r = paint(ui.painter(), pos2(right, y), Align2::RIGHT_CENTER, "connected", SMALL - 0.5, 520.0, th.ok, Face::Ui);
        sub_right = r.left() - 8.0;
    }

    let eng = paint(ui.painter(), pos2(x, y), Align2::LEFT_CENTER, c.engine.info().label, SMALL, 450.0, th.dim, Face::Ui);
    let sub = clipped(ui.painter(), &c.subtitle(), SMALL - 0.5, 400.0, th.faint, Face::Mono, sub_right - eng.right() - 8.0);
    ui.painter().galley(pos2(eng.right() + 8.0, y - sub.size().y / 2.0), sub, th.faint);

    if resp.double_clicked() {
        cmds.push(Cmd::Connect(c.clone()));
    }

    if resp.clicked() {
        home.draft = Some(c.clone());
        home.editing_saved = true;
        home.picking = false;
        home.probe = Probe::Idle;
        home.url_err = None;
    }

    let conn = c.clone();
    resp.context_menu(|ui| {
        if ui.button("Connect").clicked() {
            cmds.push(Cmd::Connect(conn.clone()));
            ui.close();
        }

        if ui.button("Duplicate").clicked() {
            let mut dup = conn.clone();
            dup.id = uuid_like();
            dup.name = format!("{} copy", conn.title());
            cmds.push(Cmd::SaveConn(dup));
            ui.close();
        }

        ui.separator();
        if ui.button(rich("Delete", UI, 450.0, th.danger)).clicked() {
            cmds.push(Cmd::DeleteConn(conn.id.clone()));
            ui.close();
        }
    });
}

pub fn uuid_like() -> String {
    format!("{:x}{:x}", crate::store::now(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0))
}

fn empty(ui: &mut Ui, th: &Theme, home: &mut Home) {
    let r = ui.max_rect();
    let w = (r.width() - 64.0).min(760.0);
    let area = Rect::from_min_size(pos2(r.left() + 32.0, r.top() + 22.0), vec2(w, r.height() - 22.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    crate::widgets::label(&mut child, th, "New connection", 15.0, 650.0, None);
    child.add_space(14.0);
    url_import(&mut child, th, home, w);
    child.add_space(22.0);
    if let Some(e) = engine_picker(&mut child, th, None) {
        home.draft = Some(ConnConfig::new(e));
        home.editing_saved = false;
        home.picking = false;
        home.probe = Probe::Idle;
    }
}

fn url_import(ui: &mut Ui, th: &Theme, home: &mut Home, w: f32) {
    crate::widgets::label(ui, th, "Connection URL", SMALL, 600.0, Some(th.faint));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let r = crate::widgets::mono_input(ui, th, &mut home.url, "postgres://user:pass@host:5432/db", w - 90.0);
        let go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if !(button(ui, th, "Import", Btn::Normal).clicked() || go) {
            return;
        }

        match quarry_core::url::parse(&home.url) {
            Ok(parsed) => {
                let prev = home.draft.take();
                home.draft = Some(merge_url(parsed, prev));
                home.url_err = None;
            }
            Err(e) => home.url_err = Some(e.to_string()),
        }
    });

    if let Some(e) = &home.url_err {
        crate::widgets::label(ui, th, e, SMALL, 450.0, Some(th.danger));
    }
}

fn merge_url(mut parsed: ConnConfig, prev: Option<ConnConfig>) -> ConnConfig {
    let d = match prev {
        Some(d) => d,
        None => return parsed,
    };
    parsed.id = d.id;
    parsed.name = d.name;
    parsed.tag = d.tag;
    parsed.group = d.group;

    parsed
}

const GROUPS: [(&str, &[Engine]); 4] = [
    ("Relational", &[Engine::Postgres, Engine::MySql, Engine::MariaDb, Engine::Sqlite, Engine::SqlServer, Engine::CockroachDb]),
    ("Wire compatible", &[Engine::Redshift, Engine::Greenplum, Engine::Yugabyte, Engine::TiDb, Engine::SingleStore]),
    ("Analytics & edge", &[Engine::DuckDb, Engine::ClickHouse, Engine::LibSql, Engine::CloudflareD1]),
    ("Document & key-value", &[Engine::Redis, Engine::MongoDb, Engine::Cassandra, Engine::Elasticsearch, Engine::DynamoDb, Engine::InfluxDb]),
];

fn engine_picker(ui: &mut Ui, th: &Theme, current: Option<Engine>) -> Option<Engine> {
    let mut picked = None;
    let gap = 20.0;
    let w = ((ui.available_width() - gap * 3.0) / 4.0).min(180.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, 0.0);
        for (name, engines) in GROUPS {
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    crate::widgets::label(ui, th, name, SMALL, 600.0, Some(th.faint));
                });

                ui.add_space(6.0);
                for e in engines {
                    if engine_row(ui, th, *e, current == Some(*e), w) {
                        picked = Some(*e);
                    }
                }
            });
        }
    });

    picked
}

fn engine_row(ui: &mut Ui, th: &Theme, e: Engine, on: bool, w: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let fill = match (on, resp.hovered()) {
        (true, _) => th.sel(),
        (false, true) => th.hover,
        (false, false) => egui::Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    let info = e.info();
    let hint = match (info.port, info.fields.contains(&Field::File)) {
        (_, true) => "file".to_string(),
        (0, false) => String::new(),
        (p, false) => p.to_string(),
    };
    let h = paint(ui.painter(), pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, &hint, SMALL - 0.5, 400.0, th.faint, Face::Mono);
    let g = clipped(ui.painter(), info.label, UI, 480.0, th.text, Face::Ui, h.left() - rect.left() - 16.0);
    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), g, th.text);

    resp.clicked()
}

fn field_row(ui: &mut Ui, th: &Theme, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(110.0, 28.0), Sense::hover());
        paint(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, label, UI, 450.0, th.dim, Face::Ui);
        add(ui);
    });

    ui.add_space(2.0);
}

fn form_ui(ui: &mut Ui, th: &Theme, home: &mut Home, cmds: &mut Vec<Cmd>) {
    let full = ui.max_rect();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let w = (full.width() - 64.0).min(640.0);
        let left = 32.0;
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.add_space(left);
            ui.vertical(|ui| {
                ui.set_width(w);
                form_body(ui, th, home, cmds, w);
            });
        });

        ui.add_space(30.0);
    });
}

fn form_body(ui: &mut Ui, th: &Theme, home: &mut Home, cmds: &mut Vec<Cmd>, w: f32) {
    let title = match home.editing_saved {
        true => "Edit connection",
        false => "New connection",
    };
    crate::widgets::label(ui, th, title, 15.0, 650.0, None);
    ui.add_space(14.0);

    let draft = match home.draft.as_mut() {
        Some(d) => d,
        None => return,
    };
    ui.horizontal(|ui| {
        crate::widgets::label(ui, th, draft.engine.info().label, UI + 1.0, 600.0, None);
        let label = match home.picking {
            true => "Done",
            false => "Change",
        };
        if button(ui, th, label, Btn::Ghost).clicked() {
            home.picking = !home.picking;
        }
    });

    ui.add_space(8.0);
    if home.picking {
        if let Some(e) = engine_picker(ui, th, Some(draft.engine)) {
            draft.switch_engine(e);
            home.picking = false;
        }

        ui.add_space(14.0);
    }

    url_import(ui, th, home, w);
    let draft = match home.draft.as_mut() {
        Some(d) => d,
        None => return,
    };

    ui.add_space(18.0);
    section(ui, th, "General");
    let sub = draft.subtitle();
    field_row(ui, th, "Name", |ui| {
        input(ui, th, &mut draft.name, &sub, w - 120.0);
    });

    field_row(ui, th, "Group", |ui| {
        input(ui, th, &mut draft.group, "optional", w - 120.0);
    });

    field_row(ui, th, "Tag", |ui| {
        let labels: Vec<&str> = Tag::ALL.iter().map(|t| t.label()).collect();
        let mut idx = Tag::ALL.iter().position(|t| *t == draft.tag).unwrap_or(0);
        if crate::widgets::segmented(ui, th, &mut idx, &labels) {
            draft.tag = Tag::ALL[idx];
        }
    });

    ui.add_space(10.0);
    section(ui, th, "Connection");
    connection_fields(ui, th, draft, w);

    ui.add_space(10.0);
    section(ui, th, "Options");
    field_row(ui, th, "", |ui| {
        ui.checkbox(&mut draft.tls, rich("Use TLS / SSL", UI, 450.0, th.text));
        ui.add_space(14.0);
        ui.checkbox(&mut draft.read_only, rich("Read-only", UI, 450.0, th.text));
    });

    ui.add_space(14.0);
    probe_line(ui, th, &home.probe);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let cfg = draft.clone();
        if button_icon(ui, th, Some(Icon::Plug), "Connect", Btn::Primary).clicked() {
            cmds.push(Cmd::SaveConn(cfg.clone()));
            cmds.push(Cmd::Connect(cfg.clone()));
        }

        if button(ui, th, "Save", Btn::Normal).clicked() {
            cmds.push(Cmd::SaveConn(cfg.clone()));
            home.editing_saved = true;
        }

        if button(ui, th, "Test", Btn::Normal).clicked() {
            cmds.push(Cmd::Test(cfg.clone()));
        }

        if button(ui, th, "Cancel", Btn::Ghost).clicked() {
            cmds.push(Cmd::CloseForm);
        }

        if home.editing_saved {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, th, "Delete", Btn::Ghost).clicked() {
                    cmds.push(Cmd::DeleteConn(cfg.id.clone()));
                }
            });
        }
    });
}

fn section(ui: &mut Ui, th: &Theme, label: &str) {
    crate::widgets::label(ui, th, &label.to_uppercase(), SMALL - 0.5, 650.0, Some(th.faint));
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment([pos2(r.left(), r.top() + 2.0), pos2(r.right(), r.top() + 2.0)], Stroke::new(1.0, th.line_soft));
    ui.add_space(10.0);
}

fn connection_fields(ui: &mut Ui, th: &Theme, d: &mut ConnConfig, w: f32) {
    let fields = d.engine.info().fields;
    let fw = w - 120.0;
    if fields.contains(&Field::Host) {
        field_row(ui, th, "Host", |ui| {
            input(ui, th, &mut d.host, "127.0.0.1", fw - 110.0);
            let mut port = match d.port {
                0 => String::new(),
                p => p.to_string(),
            };
            let r = crate::widgets::mono_input(ui, th, &mut port, "port", 90.0);
            if r.changed() {
                d.port = port.trim().parse().unwrap_or(0);
            }
        });
    }

    if fields.contains(&Field::File) {
        field_row(ui, th, "File", |ui| {
            crate::widgets::mono_input(ui, th, &mut d.file, "/path/to/database.db", fw - 90.0);
            if button(ui, th, "Browse…", Btn::Normal).clicked() {
                let picked = rfd::FileDialog::new().set_title("Choose a database file").pick_file();
                if let Some(p) = picked {
                    d.file = p.display().to_string();
                }
            }
        });
    }

    if fields.contains(&Field::Url) {
        let hint = match d.engine {
            Engine::MongoDb => "mongodb+srv://… (overrides host)",
            Engine::LibSql => "https://your-db.turso.io or http://127.0.0.1:8080",
            Engine::DynamoDb => "custom endpoint, e.g. http://localhost:8000",
            Engine::Elasticsearch => "http://localhost:9200",
            Engine::InfluxDb => "http://localhost:8086",
            _ => "URL",
        };
        field_row(ui, th, "URL", |ui| {
            crate::widgets::mono_input(ui, th, &mut d.url, hint, fw);
        });
    }

    let user_label = match d.engine {
        Engine::DynamoDb => "Access key",
        _ => "User",
    };
    let pass_label = match d.engine {
        Engine::DynamoDb => "Secret key",
        _ => "Password",
    };
    if fields.contains(&Field::User) {
        field_row(ui, th, user_label, |ui| {
            input(ui, th, &mut d.user, "", fw);
        });
    }

    if fields.contains(&Field::Password) {
        field_row(ui, th, pass_label, |ui| {
            ui.add(egui::TextEdit::singleline(&mut d.password).password(true).desired_width(fw).margin(vec2(8.0, 5.0)));
        });
    }

    if fields.contains(&Field::Database) {
        let (label, hint) = match d.engine {
            Engine::Cassandra => ("Keyspace", "optional"),
            Engine::Redis => ("Database", "0"),
            Engine::CloudflareD1 => ("Database ID", ""),
            _ => ("Database", "optional"),
        };
        field_row(ui, th, label, |ui| {
            input(ui, th, &mut d.database, hint, fw);
        });
    }

    let extra: [(Field, &str, &str); 4] = [
        (Field::Account, "Account ID", ""),
        (Field::Org, "Organization", "org name"),
        (Field::Region, "Region", "us-east-1"),
        (Field::Token, "Token", "auth token"),
    ];
    for (f, label, hint) in extra {
        if !fields.contains(&f) && !(f == Field::Token && d.engine == Engine::DynamoDb) {
            continue;
        }

        let label = match (f, d.engine) {
            (Field::Token, Engine::DynamoDb) => "Session token",
            (Field::Token, Engine::Elasticsearch) => "API key",
            _ => label,
        };
        let value = match f {
            Field::Account => &mut d.account,
            Field::Org => &mut d.org,
            Field::Region => &mut d.region,
            _ => &mut d.token,
        };
        field_row(ui, th, label, |ui| {
            let edit = egui::TextEdit::singleline(value).hint_text(rich(hint, UI, 400.0, th.faint)).desired_width(fw).margin(vec2(8.0, 5.0)).password(f == Field::Token);
            ui.add(edit);
        });
    }
}

fn probe_line(ui: &mut Ui, th: &Theme, probe: &Probe) {
    let (color, text) = match probe {
        Probe::Idle => return,
        Probe::Testing => (th.dim, "Testing connection…".to_string()),
        Probe::Ok(s) => (th.ok, s.clone()),
        Probe::Failed(e) => (th.danger, e.clone()),
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
        match probe {
            Probe::Testing => crate::widgets::spinner(ui, th, r.center(), 5.0),
            _ => {
                ui.painter().circle_filled(r.center(), 4.0, color);
            }
        }

        ui.add(egui::Label::new(rich(&text, UI, 450.0, color)).wrap());
    });
}
