//! Collects and persists check-ins, focus events, and screen time.

use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use core_shared::{Event, EventKind, TaskContext};
use rusqlite::{params, Connection};

mod screen_time;
pub use screen_time::screen_is_active;
mod window;
pub use window::{FocusEvent, WindowTracker};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExportPrivacyLevel {
    RawData,
    WindowNamesRedacted,
    TaskNamesObfuscated,
}

impl ExportPrivacyLevel {
    pub fn from_step(step: u8) -> Option<Self> {
        match step {
            1 => Some(Self::RawData),
            2 => Some(Self::WindowNamesRedacted),
            3 => Some(Self::TaskNamesObfuscated),
            _ => None,
        }
    }

    pub fn file_suffix(self) -> &'static str {
        match self {
            Self::RawData => "raw",
            Self::WindowNamesRedacted => "window-redacted",
            Self::TaskNamesObfuscated => "task-obfuscated",
        }
    }
}

/// 수집 파이프라인 핸들. tauri-main이 생성해 tauri state로 관리한다.
pub struct Collector {
    conn: Connection,
    active_usage: Option<screen_time::ActiveUsage>,
}

impl Collector {
    /// SQLite를 열고 events 테이블을 준비한다.
    pub fn open(db_path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(db_path)?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS events (
                id   INTEGER PRIMARY KEY AUTOINCREMENT,
                ts   INTEGER NOT NULL,
                kind TEXT    NOT NULL,
                text TEXT    NOT NULL
            )",
            [],
        )?;
        if !table_columns(&conn, "events")?
            .iter()
            .any(|column| column.name == "task_context")
        {
            conn.execute("ALTER TABLE events ADD COLUMN task_context TEXT", [])?;
        }
        conn.execute_batch(screen_time::SCHEMA)?;
        Ok(Self {
            conn,
            active_usage: None,
        })
    }

    /// 체크인 응답을 즉시 이벤트로 기록한다.
    pub fn record_checkin(&mut self, task: &str, memo: Option<&str>) -> Option<Event> {
        self.record_checkin_with_context(task, memo, None)
    }

    pub fn record_checkin_with_context(
        &mut self,
        task: &str,
        memo: Option<&str>,
        context: Option<TaskContext>,
    ) -> Option<Event> {
        let mut text = format!("체크인 — '{}' 작업 중", task);
        if let Some(memo) = memo.map(str::trim).filter(|m| !m.is_empty()) {
            text.push_str("\n\n");
            text.push_str(memo);
        }
        self.insert_with_context(EventKind::Checkin, &text, context)
            .ok()
    }

    /// 포커스된 최상위 윈도우(앱) 변화를 업무 이벤트로 기록한다.
    pub fn record_focus_event(&mut self, event: &FocusEvent) -> Option<Event> {
        self.insert(EventKind::Window, &event.text()).ok()
    }

    /// 저장된 모든 이벤트를 최신순으로 반환한다 (right sidebar 초기 로드용).
    pub fn all_events(&self) -> Vec<Event> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, ts, kind, text, task_context FROM events ORDER BY ts DESC, id DESC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map([], |row| {
            let kind: String = row.get(2)?;
            Ok(Event {
                id: row.get(0)?,
                ts: row.get(1)?,
                kind: kind_from_str(&kind),
                text: row.get(3)?,
                task_context: row
                    .get::<_, Option<String>>(4)?
                    .and_then(|json| serde_json::from_str(&json).ok()),
            })
        });
        match rows {
            Ok(iter) => iter.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// 저장된 이벤트를 최신순으로 페이지 단위 반환한다 (right sidebar 무한스크롤용).
    pub fn events_page(&self, limit: i64, offset: i64) -> Vec<Event> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, ts, kind, text, task_context FROM events
             ORDER BY ts DESC, id DESC
             LIMIT ?1 OFFSET ?2",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map(params![limit, offset], |row| {
            let kind: String = row.get(2)?;
            Ok(Event {
                id: row.get(0)?,
                ts: row.get(1)?,
                kind: kind_from_str(&kind),
                text: row.get(3)?,
                task_context: row
                    .get::<_, Option<String>>(4)?
                    .and_then(|json| serde_json::from_str(&json).ok()),
            })
        });
        match rows {
            Ok(iter) => iter.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// 열린 DB에서 일관된 SQLite 스냅샷 파일을 만든 뒤, 요청 단계에 따라
    /// 내보낸 파일에만 비식별화를 적용한다.
    pub fn export_to(
        &self,
        dest: &Path,
        privacy_level: ExportPrivacyLevel,
    ) -> rusqlite::Result<()> {
        let sql = format!(
            "VACUUM INTO {}",
            sql_string_literal(&dest.to_string_lossy())
        );
        self.conn.execute_batch(&sql)?;

        if privacy_level > ExportPrivacyLevel::RawData {
            let mut exported = Connection::open(dest)?;
            apply_export_privacy(&mut exported, privacy_level)?;
        }
        Ok(())
    }

    fn insert(&self, kind: EventKind, text: &str) -> rusqlite::Result<Event> {
        self.insert_with_context(kind, text, None)
    }

    fn insert_with_context(
        &self,
        kind: EventKind,
        text: &str,
        context: Option<TaskContext>,
    ) -> rusqlite::Result<Event> {
        let ts = now_millis();
        let context_json = context
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        self.conn.execute(
            "INSERT INTO events (ts, kind, text, task_context) VALUES (?1, ?2, ?3, ?4)",
            params![ts, kind_to_str(kind), text, context_json],
        )?;
        Ok(Event {
            id: self.conn.last_insert_rowid(),
            ts,
            kind,
            text: text.to_string(),
            task_context: context,
        })
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn kind_to_str(k: EventKind) -> &'static str {
    match k {
        EventKind::Note => "note",
        EventKind::Checkin => "checkin",
        EventKind::Process => "process",
        EventKind::Window => "window",
    }
}

fn kind_from_str(s: &str) -> EventKind {
    match s {
        "checkin" => EventKind::Checkin,
        "process" => EventKind::Process,
        "window" => EventKind::Window,
        _ => EventKind::Note,
    }
}

fn sql_string_literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn sql_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[derive(Debug)]
struct DbColumn {
    name: String,
    data_type: String,
}

fn apply_export_privacy(
    conn: &mut Connection,
    privacy_level: ExportPrivacyLevel,
) -> rusqlite::Result<()> {
    let tables = user_table_names(conn)?;
    if privacy_level >= ExportPrivacyLevel::WindowNamesRedacted {
        let mut window_aliases = HashMap::new();
        redact_named_columns(
            conn,
            &tables,
            is_window_name_column,
            "window",
            &mut window_aliases,
        )?;
        redact_named_columns(
            conn,
            &tables,
            |name| name == "app_name",
            "window",
            &mut window_aliases,
        )?;
        redact_window_references_in_event_texts(conn, &tables, &mut window_aliases)?;
    }

    if privacy_level >= ExportPrivacyLevel::TaskNamesObfuscated {
        // Column and parent names are identifying too. Do not retain their
        // snapshot in an export whose task names have been obfuscated.
        for table in &tables {
            if table == "events"
                && table_columns(conn, table)?
                    .iter()
                    .any(|column| column.name == "task_context")
            {
                conn.execute("UPDATE events SET task_context = NULL", [])?;
            }
        }
        let mut task_aliases = HashMap::new();
        redact_named_columns(
            conn,
            &tables,
            is_task_name_column,
            "task",
            &mut task_aliases,
        )?;
        obfuscate_task_references_in_event_texts(conn, &tables, &mut task_aliases)?;
    }
    Ok(())
}

fn user_table_names(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    rows.collect()
}

fn table_columns(conn: &Connection, table: &str) -> rusqlite::Result<Vec<DbColumn>> {
    let sql = format!("PRAGMA table_info({})", sql_identifier(table));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| {
        Ok(DbColumn {
            name: row.get(1)?,
            data_type: row.get(2)?,
        })
    })?;
    rows.collect()
}

fn redact_named_columns(
    conn: &mut Connection,
    tables: &[String],
    is_target: fn(&str) -> bool,
    alias_prefix: &str,
    aliases: &mut HashMap<String, String>,
) -> rusqlite::Result<()> {
    for table in tables {
        for col in table_columns(conn, table)? {
            if !is_text_column(&col.data_type) || !is_target(&col.name) {
                continue;
            }
            redact_column_values(conn, table, &col.name, alias_prefix, aliases)?;
        }
    }
    Ok(())
}

fn redact_column_values(
    conn: &mut Connection,
    table: &str,
    column: &str,
    alias_prefix: &str,
    aliases: &mut HashMap<String, String>,
) -> rusqlite::Result<()> {
    let table_id = sql_identifier(table);
    let col_id = sql_identifier(column);
    let select = format!(
        "SELECT DISTINCT {col_id} FROM {table_id}
         WHERE {col_id} IS NOT NULL AND TRIM(CAST({col_id} AS TEXT)) <> ''
         ORDER BY CAST({col_id} AS TEXT)"
    );
    let values: Vec<String> = {
        let mut stmt = conn.prepare(&select)?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };

    let update = format!("UPDATE {table_id} SET {col_id} = ?1 WHERE {col_id} = ?2");
    for value in values {
        let alias = alias_for(aliases, &value, alias_prefix);
        conn.execute(&update, params![alias, value])?;
    }
    Ok(())
}

fn redact_window_references_in_event_texts(
    conn: &mut Connection,
    tables: &[String],
    window_aliases: &mut HashMap<String, String>,
) -> rusqlite::Result<()> {
    for table in tables {
        if !normalized_identifier(table).contains("event") {
            continue;
        }
        let columns = table_columns(conn, table)?;
        let has_kind = columns
            .iter()
            .any(|col| normalized_identifier(&col.name) == "kind");
        let text_col = columns.iter().find(|col| {
            is_text_column(&col.data_type) && normalized_identifier(&col.name) == "text"
        });
        let Some(text_col) = text_col else {
            continue;
        };
        if !has_kind {
            continue;
        }

        let table_id = sql_identifier(table);
        let text_id = sql_identifier(&text_col.name);
        let select = format!(
            "SELECT rowid, kind, {text_id} FROM {table_id}
             WHERE kind IN ('window', 'process') AND {text_id} IS NOT NULL
             ORDER BY rowid"
        );
        let rows: Vec<(i64, String, String)> = {
            let mut stmt = conn.prepare(&select)?;
            let mapped = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            mapped.collect::<Result<_, _>>()?
        };

        let update = format!("UPDATE {table_id} SET {text_id} = ?1 WHERE rowid = ?2");
        for (rowid, kind, text) in rows {
            let redacted = redact_window_event_text(&kind, &text, window_aliases);
            if redacted != text {
                conn.execute(&update, params![redacted, rowid])?;
            }
        }
    }
    Ok(())
}

fn obfuscate_task_references_in_event_texts(
    conn: &mut Connection,
    tables: &[String],
    task_aliases: &mut HashMap<String, String>,
) -> rusqlite::Result<()> {
    for table in tables {
        for col in table_columns(conn, table)? {
            if !is_text_column(&col.data_type) || !is_event_text_column(table, &col.name) {
                continue;
            }
            let table_id = sql_identifier(table);
            let col_id = sql_identifier(&col.name);
            let select = format!(
                "SELECT rowid, {col_id} FROM {table_id}
                 WHERE {col_id} IS NOT NULL
                 ORDER BY rowid"
            );
            let rows: Vec<(i64, String)> = {
                let mut stmt = conn.prepare(&select)?;
                let mapped = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
                mapped.collect::<Result<_, _>>()?
            };

            let update = format!("UPDATE {table_id} SET {col_id} = ?1 WHERE rowid = ?2");
            for (rowid, text) in rows {
                let redacted = obfuscate_task_event_text(&text, task_aliases);
                if redacted != text {
                    conn.execute(&update, params![redacted, rowid])?;
                }
            }
        }
    }
    Ok(())
}

fn redact_window_event_text(
    kind: &str,
    text: &str,
    window_aliases: &mut HashMap<String, String>,
) -> String {
    match kind {
        "window" => redact_focus_window_text(text, window_aliases),
        "process" => redact_process_window_text(text, window_aliases),
        _ => text.to_string(),
    }
}

fn redact_focus_window_text(text: &str, window_aliases: &mut HashMap<String, String>) -> String {
    const PREFIX: &str = "포커스 전환 - ";
    let Some(window) = text.strip_prefix(PREFIX) else {
        return text.to_string();
    };
    let alias = alias_for(window_aliases, window, "window");
    format!("{PREFIX}{alias}")
}

fn redact_process_window_text(text: &str, window_aliases: &mut HashMap<String, String>) -> String {
    const STARTED_PREFIX: &str = "화면에 표시 - ";
    const STOPPED_PREFIX: &str = "화면에서 사라짐 - ";
    const SNAPSHOT_PREFIX: &str = "화면 프로세스 스냅샷 - ";

    if let Some(group) = text.strip_prefix(STARTED_PREFIX) {
        return format!(
            "{STARTED_PREFIX}{}",
            redact_process_group_text(group, window_aliases)
        );
    }
    if let Some(group) = text.strip_prefix(STOPPED_PREFIX) {
        return format!(
            "{STOPPED_PREFIX}{}",
            redact_process_group_text(group, window_aliases)
        );
    }
    if text.starts_with(SNAPSHOT_PREFIX) {
        if let Some((summary, groups)) = text.split_once(": ") {
            let redacted = groups
                .split(", ")
                .map(|group| redact_process_group_text(group, window_aliases))
                .collect::<Vec<_>>()
                .join(", ");
            return format!("{summary}: {redacted}");
        }
    }
    text.to_string()
}

fn redact_process_group_text(group: &str, window_aliases: &mut HashMap<String, String>) -> String {
    let (name, suffix) = split_process_group_suffix(group);
    if name.trim().is_empty() {
        return group.to_string();
    }
    format!(
        "{}{}",
        alias_for(window_aliases, name.trim(), "window"),
        suffix
    )
}

fn split_process_group_suffix(group: &str) -> (&str, &str) {
    if let Some(start) = group.rfind(" (PID ") {
        if group.ends_with(')') {
            return (&group[..start], &group[start..]);
        }
    }
    if let Some(start) = group.rfind(" x") {
        if group[start + 2..].chars().all(|c| c.is_ascii_digit()) {
            return (&group[..start], &group[start..]);
        }
    }
    (group, "")
}

fn is_text_column(data_type: &str) -> bool {
    let t = data_type.trim().to_ascii_uppercase();
    t.is_empty() || t.contains("CHAR") || t.contains("CLOB") || t.contains("TEXT")
}

fn is_window_name_column(name: &str) -> bool {
    let n = normalized_identifier(name);
    n.contains("window") && (n.contains("name") || n.contains("title"))
}

fn is_task_name_column(name: &str) -> bool {
    let n = normalized_identifier(name);
    n == "task" || (n.contains("task") && (n.contains("name") || n.contains("title")))
}

fn is_event_text_column(table: &str, column: &str) -> bool {
    let table = normalized_identifier(table);
    let column = normalized_identifier(column);
    table.contains("event") && (column == "text" || column == "eventtext")
}

fn normalized_identifier(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn obfuscate_task_event_text(text: &str, task_aliases: &mut HashMap<String, String>) -> String {
    const TASK_EVENT_PREFIXES: [&str; 5] =
        ["체크인", "할 일 추가", "할 일 삭제", "완료 취소", "완료"];

    if !TASK_EVENT_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
    {
        return text.to_string();
    }

    let first_line = text.lines().next().unwrap_or(text);
    let Some(start) = first_line.find('\'') else {
        return text.to_string();
    };
    let Some(end) = first_line.rfind('\'') else {
        return text.to_string();
    };
    if start >= end {
        return text.to_string();
    }

    let task = &text[start + 1..end];
    let alias = alias_for(task_aliases, task, "task");
    format!("{}{}{}", &text[..start + 1], alias, &text[end..])
}

fn alias_for(aliases: &mut HashMap<String, String>, value: &str, prefix: &str) -> String {
    if let Some(alias) = aliases.get(value) {
        return alias.clone();
    }
    let alias = format!("{}-{:03}", prefix, aliases.len() + 1);
    aliases.insert(value.to_string(), alias.clone());
    alias
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_to_writes_sqlite_snapshot() {
        let (db_path, export_path) = temp_db_paths("raw");
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&export_path);

        let mut collector = Collector::open(&db_path).unwrap();
        collector.record_checkin("DB export", None);
        collector
            .export_to(&export_path, ExportPrivacyLevel::RawData)
            .unwrap();

        let exported = Collector::open(&export_path).unwrap();
        let events = exported.all_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].text, "체크인 — 'DB export' 작업 중");

        drop(exported);
        drop(collector);
        let _ = std::fs::remove_file(db_path);
        let _ = std::fs::remove_file(export_path);
    }

    #[test]
    fn record_checkin_keeps_markdown_memo() {
        let (db_path, _) = temp_db_paths("checkin-memo");
        let _ = std::fs::remove_file(&db_path);

        let mut collector = Collector::open(&db_path).unwrap();
        collector.record_checkin("Write PR", Some("## 메모\n- [x] context"));

        let events = collector.all_events();
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].text,
            "체크인 — 'Write PR' 작업 중\n\n## 메모\n- [x] context"
        );

        drop(collector);
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn legacy_database_migrates_and_context_survives_reopening_and_pagination() {
        let (db_path, _) = temp_db_paths("task-context-migration");
        let _ = std::fs::remove_file(&db_path);
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL);
            INSERT INTO events (ts, kind, text) VALUES (1, 'checkin', 'legacy');").unwrap();
        drop(conn);
        let context = TaskContext {
            row_title: Some("Product".into()),
            column_title: Some("Doing".into()),
            parent_task: Some("Alpha".into()),
        };
        let mut collector = Collector::open(&db_path).unwrap();
        assert!(collector.all_events()[0].task_context.is_none());
        let event = collector
            .record_checkin_with_context("Alpha › Child", Some("memo"), Some(context.clone()))
            .unwrap();
        assert_eq!(event.task_context, Some(context.clone()));
        drop(collector);
        let reopened = Collector::open(&db_path).unwrap();
        assert_eq!(reopened.all_events().len(), 2);
        assert_eq!(reopened.events_page(1, 0)[0].task_context, Some(context));
        assert!(reopened.events_page(1, 1)[0].task_context.is_none());
        drop(reopened);
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn task_obfuscated_exports_remove_context_without_changing_source() {
        let (db_path, export_path) = temp_db_paths("task-context-privacy");
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&export_path);
        let mut collector = Collector::open(&db_path).unwrap();
        collector.record_checkin_with_context(
            "Secret task",
            None,
            Some(TaskContext {
                row_title: Some("Secret project".into()),
                column_title: Some("Private column".into()),
                parent_task: None,
            }),
        );
        collector
            .export_to(&export_path, ExportPrivacyLevel::TaskNamesObfuscated)
            .unwrap();
        let exported = Collector::open(&export_path).unwrap();
        assert!(exported.all_events()[0].task_context.is_none());
        assert!(collector.all_events()[0].task_context.is_some());
        assert!(!exported.all_events()[0].text.contains("Secret task"));
        drop(exported);
        drop(collector);
        let _ = std::fs::remove_file(db_path);
        let _ = std::fs::remove_file(export_path);
    }

    #[test]
    fn events_page_returns_latest_slice() {
        let (db_path, _) = temp_db_paths("events-page");
        let _ = std::fs::remove_file(&db_path);

        let collector = Collector::open(&db_path).unwrap();
        collector.insert(EventKind::Note, "first").unwrap();
        collector.insert(EventKind::Checkin, "second").unwrap();
        collector.insert(EventKind::Window, "third").unwrap();

        let page = collector.events_page(2, 1);
        assert_eq!(page.len(), 2);
        assert_eq!(
            page.iter()
                .map(|event| event.text.as_str())
                .collect::<Vec<_>>(),
            vec!["second", "first"]
        );

        drop(collector);
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn export_redacts_window_name_columns() {
        let (db_path, export_path) = temp_db_paths("window");
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&export_path);

        let collector = Collector::open(&db_path).unwrap();
        collector
            .conn
            .execute(
                "CREATE TABLE foreground_events (
                    id INTEGER PRIMARY KEY,
                    window_name TEXT NOT NULL,
                    window_title TEXT NOT NULL,
                    task_name TEXT NOT NULL
                )",
                [],
            )
            .unwrap();
        collector
            .conn
            .execute(
                "INSERT INTO foreground_events (window_name, window_title, task_name)
                 VALUES ('Browser', 'Pull Request', 'Review DB export')",
                [],
            )
            .unwrap();
        collector
            .insert(
                EventKind::Window,
                "포커스 전환 - Google Chrome — \"GitHub\"",
            )
            .unwrap();
        collector
            .insert(
                EventKind::Process,
                "화면에 표시 - Google Chrome - OpenAI (PID 123)",
            )
            .unwrap();

        collector
            .export_to(&export_path, ExportPrivacyLevel::WindowNamesRedacted)
            .unwrap();

        let conn = Connection::open(&export_path).unwrap();
        let row: (String, String, String) = conn
            .query_row(
                "SELECT window_name, window_title, task_name FROM foreground_events",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        let event_texts: Vec<String> = {
            let mut stmt = conn.prepare("SELECT text FROM events ORDER BY id").unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            row,
            (
                "window-001".into(),
                "window-002".into(),
                "Review DB export".into()
            )
        );
        assert_eq!(
            event_texts,
            vec![
                "포커스 전환 - window-003",
                "화면에 표시 - window-004 (PID 123)"
            ]
        );

        drop(conn);
        drop(collector);
        let _ = std::fs::remove_file(db_path);
        let _ = std::fs::remove_file(export_path);
    }

    #[test]
    fn export_obfuscates_task_names_cumulatively() {
        let (db_path, export_path) = temp_db_paths("task");
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&export_path);

        let mut collector = Collector::open(&db_path).unwrap();
        collector.record_checkin("Review DB export", None);
        collector
            .insert(EventKind::Note, "할 일 추가 — 'Review DB export'")
            .unwrap();
        collector
            .conn
            .execute(
                "CREATE TABLE foreground_events (
                    id INTEGER PRIMARY KEY,
                    window_name TEXT NOT NULL,
                    task_name TEXT NOT NULL
                )",
                [],
            )
            .unwrap();
        collector
            .conn
            .execute(
                "INSERT INTO foreground_events (window_name, task_name)
                 VALUES ('Browser', 'Review DB export')",
                [],
            )
            .unwrap();

        collector
            .export_to(&export_path, ExportPrivacyLevel::TaskNamesObfuscated)
            .unwrap();

        let conn = Connection::open(&export_path).unwrap();
        let window_name: String = conn
            .query_row("SELECT window_name FROM foreground_events", [], |row| {
                row.get(0)
            })
            .unwrap();
        let task_name: String = conn
            .query_row("SELECT task_name FROM foreground_events", [], |row| {
                row.get(0)
            })
            .unwrap();
        let event_texts: Vec<String> = {
            let mut stmt = conn.prepare("SELECT text FROM events ORDER BY id").unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };

        assert_eq!(window_name, "window-001");
        assert_eq!(task_name, "task-001");
        assert_eq!(
            event_texts,
            vec!["체크인 — 'task-001' 작업 중", "할 일 추가 — 'task-001'"]
        );

        drop(conn);
        drop(collector);
        let _ = std::fs::remove_file(db_path);
        let _ = std::fs::remove_file(export_path);
    }

    fn temp_db_paths(label: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let stamp = now_millis();
        (
            std::env::temp_dir().join(format!(
                "whatchadoin-test-{}-{}-{label}.db",
                std::process::id(),
                stamp
            )),
            std::env::temp_dir().join(format!(
                "whatchadoin-export-{}-{}-{label}-'copy'.db",
                std::process::id(),
                stamp
            )),
        )
    }
}
