//! 任务导出为 Excel（.xlsx）。
//!
//! - `GET  /api/projects/{id}/export`：按与任务列表相同的过滤参数导出整个项目（CLI / 脚本用）；
//! - `POST /api/workspaces/{slug}/export`：按给定的任务 id 导出（Web 端「导出当前视图」，
//!   筛选与排序在前端完成，服务端照单生成，顺序保持一致）。
//!
//! 自定义字段按字段名合并成列：复制出来的方案字段名相同，导出时自然落在同一列。

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{FixedOffset, Utc};
use rust_xlsxwriter::{ExcelDateTime, Format, FormatAlign, Url, Workbook, Worksheet, XlsxError};
use serde::Deserialize;
use serde_json::Value;

use super::{access, fields, issues};
use crate::{
    error::{AppError, AppResult, internal},
    models::{CustomField, Issue},
    session::AuthUser,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/projects/{id}/export", get(export_project))
        .route("/workspaces/{slug}/export", post(export_selected))
}

/// 单次导出的任务上限，防止误操作生成巨型文件。
const MAX_ROWS: usize = 20_000;

async fn export_project(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Query(f): Query<issues::ListQuery>,
) -> AppResult<Response> {
    let ws = access::project(&s.db, &id, &user.id).await?;
    let (name,): (String,) = sqlx::query_as("SELECT name FROM projects WHERE id = ?")
        .bind(&id)
        .fetch_one(&s.db)
        .await?;
    let rows = issues::query_project(&s.db, id, &f).await?;
    render(&s.db, &ws, &name, &rows).await
}

#[derive(Deserialize)]
struct ExportReq {
    issue_ids: Vec<String>,
    /// 文件名主体，如「核心项目 - 进行中」；缺省用工作区名。
    title: Option<String>,
}

async fn export_selected(
    State(s): State<AppState>,
    user: AuthUser,
    Path(slug): Path<String>,
    Json(req): Json<ExportReq>,
) -> AppResult<Response> {
    let ws = access::workspace_by_slug(&s.db, &slug, &user.id).await?;
    if req.issue_ids.len() > MAX_ROWS {
        return Err(AppError::BadRequest(format!(
            "单次最多导出 {MAX_ROWS} 条任务"
        )));
    }
    let rows = issues::fetch_many(&s.db, &req.issue_ids).await?;
    // 只能导出本工作区的任务：逐个核对项目归属。
    let projects: Vec<(String,)> = sqlx::query_as("SELECT id FROM projects WHERE workspace_id = ?")
        .bind(&ws)
        .fetch_all(&s.db)
        .await?;
    if rows
        .iter()
        .any(|i| !projects.iter().any(|(p,)| p == &i.project_id))
    {
        return Err(AppError::Forbidden);
    }
    let given = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    let title = if let Some(t) = given {
        t
    } else {
        let (n,): (String,) = sqlx::query_as("SELECT name FROM workspaces WHERE id = ?")
            .bind(&ws)
            .fetch_one(&s.db)
            .await?;
        n
    };

    render(&s.db, &ws, &title, &rows).await
}

/// 导出所需的名称字典。
struct Lookup {
    projects: HashMap<String, (String, String)>,
    states: HashMap<String, String>,
    labels: HashMap<String, String>,
    members: HashMap<String, String>,
    /// 项目 id → 当前方案的字段。
    fields: HashMap<String, Vec<CustomField>>,
}

impl Lookup {
    async fn load(db: &sqlx::SqlitePool, ws: &str) -> AppResult<Self> {
        let projects = sqlx::query_as::<_, (String, String, String)>(
            "SELECT id, identifier, name FROM projects WHERE workspace_id = ?",
        )
        .bind(ws)
        .fetch_all(db)
        .await?;
        let states = sqlx::query_as::<_, (String, String)>(
            "SELECT s.id, s.name FROM states s JOIN projects p ON p.id = s.project_id WHERE p.workspace_id = ?",
        )
        .bind(ws)
        .fetch_all(db)
        .await?;
        let labels = sqlx::query_as::<_, (String, String)>(
            "SELECT l.id, l.name FROM labels l JOIN projects p ON p.id = l.project_id WHERE p.workspace_id = ?",
        )
        .bind(ws)
        .fetch_all(db)
        .await?;
        // 创建者可能已离开工作区，名字仍要能显示，所以查 users 而不是成员表。
        let members = sqlx::query_as::<_, (String, String)>(
            "SELECT DISTINCT u.id, u.name FROM users u
             WHERE u.id IN (SELECT user_id FROM workspace_members WHERE workspace_id = ?)
                OR u.id IN (SELECT i.created_by FROM issues i JOIN projects p ON p.id = i.project_id WHERE p.workspace_id = ?)",
        )
        .bind(ws)
        .bind(ws)
        .fetch_all(db)
        .await?;
        let mut fields = HashMap::new();
        for (id, ..) in &projects {
            fields.insert(id.clone(), fields::fields_of_project(db, id).await?);
        }
        Ok(Self {
            projects: projects
                .into_iter()
                .map(|(id, ident, name)| (id, (ident, name)))
                .collect(),
            states: states.into_iter().collect(),
            labels: labels.into_iter().collect(),
            members: members.into_iter().collect(),
            fields,
        })
    }

    fn member(&self, id: &str) -> String {
        self.members.get(id).cloned().unwrap_or_default()
    }
}

fn priority_label(p: &str) -> &'static str {
    match p {
        "urgent" => "紧急",
        "high" => "高",
        "medium" => "中",
        "low" => "低",
        _ => "无",
    }
}

async fn render(
    db: &sqlx::SqlitePool,
    ws: &str,
    title: &str,
    rows: &[Issue],
) -> AppResult<Response> {
    if rows.len() > MAX_ROWS {
        return Err(AppError::BadRequest(format!(
            "单次最多导出 {MAX_ROWS} 条任务，请先缩小筛选范围"
        )));
    }
    let lookup = Lookup::load(db, ws).await?;
    let bytes = build_workbook(&lookup, rows).map_err(internal)?;
    let stamp = Utc::now()
        .with_timezone(&FixedOffset::east_opt(8 * 3600).expect("固定时区"))
        .format("%Y%m%d-%H%M");
    let filename = format!("{} - 任务导出 {stamp}.xlsx", sanitize(title));
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_owned(),
            ),
            (header::CONTENT_DISPOSITION, content_disposition(&filename)),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        bytes,
    )
        .into_response())
}

/// 去掉文件名里在各平台非法的字符。
fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take(80)
        .collect();
    let s = s.trim();
    if s.is_empty() {
        "zhizhi".into()
    } else {
        s.into()
    }
}

/// RFC 6266：ASCII 回退名 + UTF-8 `filename*`，中文文件名在各浏览器都能正确保存。
fn content_disposition(filename: &str) -> String {
    let ascii: String = filename
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .filter(|c| *c != '"' && *c != '\\')
        .collect();
    let mut encoded = String::new();
    for b in filename.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            encoded.push(char::from(b));
        } else {
            let _ = write!(encoded, "%{b:02X}");
        }
    }
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// 一个自定义字段列：同名字段合并，类型以第一个出现的为准决定单元格格式。
struct FieldColumn {
    name: String,
    kind: String,
}

fn field_columns(lookup: &Lookup, rows: &[Issue]) -> Vec<FieldColumn> {
    let mut cols: Vec<FieldColumn> = Vec::new();
    let mut seen_projects: Vec<&str> = Vec::new();
    for i in rows {
        if seen_projects.contains(&i.project_id.as_str()) {
            continue;
        }
        seen_projects.push(&i.project_id);
        for f in lookup.fields.get(&i.project_id).into_iter().flatten() {
            if !cols.iter().any(|c| c.name == f.name) {
                cols.push(FieldColumn {
                    name: f.name.clone(),
                    kind: f.kind.clone(),
                });
            }
        }
    }
    cols
}

/// 内置列。自定义字段列紧跟其后，「描述」放在最后一列：描述很宽，
/// 放中间会把自定义字段挤到屏幕外，打开文件时看起来像没导出。
const BASE_HEADERS: [(&str, f64); 13] = [
    ("编号", 10.0),
    ("标题", 40.0),
    ("项目", 14.0),
    ("状态", 10.0),
    ("优先级", 8.0),
    ("负责人", 10.0),
    ("标签", 18.0),
    ("开始日期", 12.0),
    ("截止日期", 12.0),
    ("创建者", 10.0),
    ("创建时间", 17.0),
    ("更新时间", 17.0),
    ("评论数", 8.0),
];
const DESC_HEADER: (&str, f64) = ("描述", 60.0);

fn excel_date(s: &str) -> Option<ExcelDateTime> {
    let d = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
    let y = u16::try_from(chrono::Datelike::year(&d)).ok()?;
    let m = u8::try_from(chrono::Datelike::month(&d)).ok()?;
    let day = u8::try_from(chrono::Datelike::day(&d)).ok()?;
    ExcelDateTime::from_ymd(y, m, day).ok()
}

fn excel_datetime(t: chrono::DateTime<Utc>) -> Option<ExcelDateTime> {
    // 导出给人看，统一按东八区呈现。
    let local = t.with_timezone(&FixedOffset::east_opt(8 * 3600)?);
    ExcelDateTime::parse_from_str(&local.format("%Y-%m-%dT%H:%M:%S").to_string()).ok()
}

struct Formats {
    header: Format,
    field_header: Format,
    date: Format,
    datetime: Format,
    wrap: Format,
}

impl Formats {
    fn new() -> Self {
        Self {
            header: Format::new()
                .set_bold()
                .set_background_color("#F4F4F5")
                .set_align(FormatAlign::VerticalCenter),
            // 自定义字段表头用浅蓝底，和内置列区分开。
            field_header: Format::new()
                .set_bold()
                .set_background_color("#DBEAFE")
                .set_align(FormatAlign::VerticalCenter),
            date: Format::new().set_num_format("yyyy-mm-dd"),
            datetime: Format::new().set_num_format("yyyy-mm-dd hh:mm"),
            wrap: Format::new().set_text_wrap().set_align(FormatAlign::Top),
        }
    }
}

fn write_date(
    ws: &mut Worksheet,
    row: u32,
    col: u16,
    v: Option<&str>,
    fmt: &Format,
) -> Result<(), XlsxError> {
    if let Some(s) = v {
        match excel_date(s) {
            Some(d) => ws.write_datetime_with_format(row, col, &d, fmt)?,
            None => ws.write_string(row, col, s)?,
        };
    }
    Ok(())
}

fn build_workbook(lookup: &Lookup, rows: &[Issue]) -> Result<Vec<u8>, XlsxError> {
    let mut wb = Workbook::new();
    let fm = Formats::new();
    let fcols = field_columns(lookup, rows);
    let ws = wb.add_worksheet();
    ws.set_name("任务")?;

    let mut col: u16 = 0;
    for (h, w) in BASE_HEADERS {
        ws.write_string_with_format(0, col, h, &fm.header)?;
        ws.set_column_width(col, w)?;
        col += 1;
    }
    for f in &fcols {
        ws.write_string_with_format(0, col, &f.name, &fm.field_header)?;
        ws.set_column_width(col, if f.kind == "text" { 24.0 } else { 14.0 })?;
        col += 1;
    }
    let desc_col = col;
    ws.write_string_with_format(0, desc_col, DESC_HEADER.0, &fm.header)?;
    ws.set_column_width(desc_col, DESC_HEADER.1)?;
    let last_col = desc_col;

    for (idx, i) in rows.iter().enumerate() {
        let r = u32::try_from(idx + 1).unwrap_or(u32::MAX);
        let (ident, pname) = lookup
            .projects
            .get(&i.project_id)
            .cloned()
            .unwrap_or_default();
        ws.write_string(r, 0, format!("{ident}-{}", i.seq))?;
        ws.write_string(r, 1, &i.title)?;
        ws.write_string(r, 2, &pname)?;
        ws.write_string(
            r,
            3,
            lookup.states.get(&i.state_id).map_or("", String::as_str),
        )?;
        ws.write_string(r, 4, priority_label(&i.priority))?;
        ws.write_string(
            r,
            5,
            i.assignee_id
                .as_deref()
                .map(|a| lookup.member(a))
                .unwrap_or_default(),
        )?;
        let labels: Vec<&str> = i
            .label_ids
            .iter()
            .filter_map(|l| lookup.labels.get(l).map(String::as_str))
            .collect();
        ws.write_string(r, 6, labels.join("、"))?;
        write_date(ws, r, 7, i.start_date.as_deref(), &fm.date)?;
        write_date(ws, r, 8, i.due_date.as_deref(), &fm.date)?;
        ws.write_string(r, 9, lookup.member(&i.created_by))?;
        if let Some(d) = excel_datetime(i.created_at) {
            ws.write_datetime_with_format(r, 10, &d, &fm.datetime)?;
        }
        if let Some(d) = excel_datetime(i.updated_at) {
            ws.write_datetime_with_format(r, 11, &d, &fm.datetime)?;
        }
        ws.write_number(
            r,
            12,
            f64::from(u32::try_from(i.comment_count).unwrap_or(0)),
        )?;
        // Excel 单元格上限 32767 字符。
        let desc: String = i.description.chars().take(32_000).collect();
        ws.write_string_with_format(r, desc_col, desc, &fm.wrap)?;

        let defs: BTreeMap<&str, &CustomField> = lookup
            .fields
            .get(&i.project_id)
            .into_iter()
            .flatten()
            .map(|f| (f.name.as_str(), f))
            .collect();
        for (k, fc) in fcols.iter().enumerate() {
            let c = BASE_HEADERS.len() + k;
            let c = u16::try_from(c).unwrap_or(u16::MAX);
            let Some(def) = defs.get(fc.name.as_str()) else {
                continue;
            };
            let Some(v) = i.custom_fields.get(&def.id) else {
                continue;
            };
            write_field(ws, r, c, def, v, lookup, &fm)?;
        }
    }

    ws.set_freeze_panes(1, 2)?;
    if !rows.is_empty() {
        ws.autofilter(
            0,
            0,
            u32::try_from(rows.len()).unwrap_or(u32::MAX),
            last_col,
        )?;
    }
    wb.save_to_buffer()
}

fn write_field(
    ws: &mut Worksheet,
    r: u32,
    c: u16,
    def: &CustomField,
    v: &Value,
    lookup: &Lookup,
    fm: &Formats,
) -> Result<(), XlsxError> {
    match (def.kind.as_str(), v) {
        ("number", Value::Number(n)) => {
            ws.write_number(r, c, n.as_f64().unwrap_or_default())?;
        }
        ("date", Value::String(s)) => write_date(ws, r, c, Some(s), &fm.date)?,
        ("url", Value::String(s)) => {
            ws.write_url(r, c, Url::new(s.as_str()))?;
        }
        _ => {
            let text = fields::display_value(def, v, |id| lookup.member(id));
            ws.write_string(r, c, text)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{content_disposition, sanitize};

    #[test]
    fn filename_is_safe_and_encoded() {
        assert_eq!(sanitize("a/b:c"), "a_b_c");
        assert_eq!(sanitize("  "), "zhizhi");
        let h = content_disposition("核心 a.xlsx");
        assert!(h.starts_with("attachment; filename=\"__ a.xlsx\""));
        assert!(h.contains("filename*=UTF-8''%E6%A0%B8%E5%BF%83%20a.xlsx"));
    }
}
