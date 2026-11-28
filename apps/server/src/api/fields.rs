//! 自定义字段：工作区级的「字段方案」（模板）+ 方案里的字段定义 + 任务上的字段值。
//!
//! - 方案由所有者/管理员维护，可复制出一套新方案再改；
//! - 项目通过 `projects.field_scheme_id` 选用一套方案（`PATCH /api/projects/{id}`）；
//! - 任务的值存在 `issue_field_values`，以 JSON 存储，格式由字段 `kind` 决定。

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post},
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::Value;

use super::access;
use crate::{
    error::{AppError, AppResult},
    models::{CustomField, FIELD_KINDS, FieldOption, FieldScheme, Issue, new_id},
    session::AuthUser,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/workspaces/{slug}/field-schemes",
            get(list_schemes).post(create_scheme),
        )
        .route(
            "/field-schemes/{id}",
            get(scheme_detail)
                .patch(update_scheme)
                .delete(remove_scheme),
        )
        .route("/field-schemes/{id}/duplicate", post(duplicate_scheme))
        .route("/field-schemes/{id}/fields", post(create_field))
        .route(
            "/custom-fields/{id}",
            patch(update_field).delete(remove_field),
        )
        .route("/projects/{id}/fields", get(project_fields))
}

const OPTION_COLORS: [&str; 8] = [
    "#64748b", "#ef4444", "#f59e0b", "#16a34a", "#0ea5e9", "#6366f1", "#a855f7", "#ec4899",
];

// ───────────────────────── 查询 ─────────────────────────

/// 方案所属工作区；不存在返回 404，非成员 403。
async fn scheme_workspace(
    db: &sqlx::SqlitePool,
    scheme_id: &str,
    user_id: &str,
) -> AppResult<String> {
    let row: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT s.workspace_id, m.user_id FROM field_schemes s
         LEFT JOIN workspace_members m ON m.workspace_id = s.workspace_id AND m.user_id = ?
         WHERE s.id = ?",
    )
    .bind(user_id)
    .bind(scheme_id)
    .fetch_optional(db)
    .await?;
    match row {
        None => Err(AppError::NotFound("字段方案")),
        Some((_, None)) => Err(AppError::Forbidden),
        Some((ws, Some(_))) => Ok(ws),
    }
}

pub async fn scheme_fields(db: &sqlx::SqlitePool, scheme_id: &str) -> AppResult<Vec<CustomField>> {
    Ok(sqlx::query_as::<_, CustomField>(
        "SELECT * FROM custom_fields WHERE scheme_id = ? ORDER BY position",
    )
    .bind(scheme_id)
    .fetch_all(db)
    .await?)
}

async fn fetch_scheme(db: &sqlx::SqlitePool, id: &str) -> AppResult<FieldScheme> {
    let mut s = sqlx::query_as::<_, FieldScheme>("SELECT * FROM field_schemes WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound("字段方案"))?;
    s.fields = scheme_fields(db, id).await?;
    Ok(s)
}

/// 项目当前方案的字段；未选方案时为空。
pub async fn fields_of_project(
    db: &sqlx::SqlitePool,
    project_id: &str,
) -> AppResult<Vec<CustomField>> {
    let (scheme,): (Option<String>,) =
        sqlx::query_as("SELECT field_scheme_id FROM projects WHERE id = ?")
            .bind(project_id)
            .fetch_one(db)
            .await?;
    match scheme {
        Some(id) => scheme_fields(db, &id).await,
        None => Ok(Vec::new()),
    }
}

/// 给任务挂上自定义字段值。只返回项目当前方案里的字段，切换方案后旧值不外露。
pub async fn attach_values(db: &sqlx::SqlitePool, issues: &mut [Issue]) -> AppResult<()> {
    if issues.is_empty() {
        return Ok(());
    }
    let placeholders = vec!["?"; issues.len()].join(",");
    let sql = format!(
        "SELECT v.issue_id, v.field_id, v.value FROM issue_field_values v
         JOIN issues i ON i.id = v.issue_id
         JOIN projects p ON p.id = i.project_id
         JOIN custom_fields f ON f.id = v.field_id AND f.scheme_id = p.field_scheme_id
         WHERE v.issue_id IN ({placeholders})"
    );
    let mut q = sqlx::query_as::<_, (String, String, String)>(&sql);
    for i in issues.iter() {
        q = q.bind(&i.id);
    }
    let mut map: HashMap<String, BTreeMap<String, Value>> = HashMap::new();
    for (issue_id, field_id, raw) in q.fetch_all(db).await? {
        if let Ok(v) = serde_json::from_str(&raw) {
            map.entry(issue_id).or_default().insert(field_id, v);
        }
    }
    for i in issues.iter_mut() {
        i.custom_fields = map.remove(&i.id).unwrap_or_default();
    }
    Ok(())
}

async fn list_schemes(
    State(s): State<AppState>,
    user: AuthUser,
    Path(slug): Path<String>,
) -> AppResult<Json<Vec<FieldScheme>>> {
    let ws = access::workspace_by_slug(&s.db, &slug, &user.id).await?;
    let mut schemes = sqlx::query_as::<_, FieldScheme>(
        "SELECT * FROM field_schemes WHERE workspace_id = ? ORDER BY created_at",
    )
    .bind(&ws)
    .fetch_all(&s.db)
    .await?;
    let fields = sqlx::query_as::<_, CustomField>(
        "SELECT f.* FROM custom_fields f JOIN field_schemes s ON s.id = f.scheme_id
         WHERE s.workspace_id = ? ORDER BY f.position",
    )
    .bind(&ws)
    .fetch_all(&s.db)
    .await?;
    let mut by_scheme: HashMap<String, Vec<CustomField>> = HashMap::new();
    for f in fields {
        by_scheme.entry(f.scheme_id.clone()).or_default().push(f);
    }
    for sc in &mut schemes {
        sc.fields = by_scheme.remove(&sc.id).unwrap_or_default();
    }
    Ok(Json(schemes))
}

async fn scheme_detail(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<FieldScheme>> {
    scheme_workspace(&s.db, &id, &user.id).await?;
    Ok(Json(fetch_scheme(&s.db, &id).await?))
}

async fn project_fields(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<Vec<CustomField>>> {
    access::project(&s.db, &id, &user.id).await?;
    Ok(Json(fields_of_project(&s.db, &id).await?))
}

// ───────────────────────── 方案 ─────────────────────────

fn validate_scheme_name(name: &str) -> AppResult<String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 40 {
        return Err(AppError::BadRequest(
            "方案名称长度需在 1-40 个字符之间".into(),
        ));
    }
    Ok(n.to_owned())
}

fn scheme_conflict(e: sqlx::Error) -> AppError {
    match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("同名方案已存在".into()),
        other => other,
    }
}

#[derive(Deserialize)]
struct SchemeReq {
    name: String,
    #[serde(default)]
    description: String,
    /// 创建时一并定义的字段，便于一次性导入一整套模板。
    #[serde(default)]
    fields: Vec<FieldReq>,
}

async fn create_scheme(
    State(s): State<AppState>,
    user: AuthUser,
    Path(slug): Path<String>,
    Json(req): Json<SchemeReq>,
) -> AppResult<Json<FieldScheme>> {
    let ws = access::workspace_by_slug(&s.db, &slug, &user.id).await?;
    access::ensure_admin(&s.db, &ws, &user.id).await?;
    let name = validate_scheme_name(&req.name)?;
    let fields = req
        .fields
        .into_iter()
        .map(FieldDraft::try_from)
        .collect::<AppResult<Vec<_>>>()?;
    ensure_unique_names(fields.iter().map(|f| f.name.as_str()))?;

    let id = new_id();
    let mut tx = s.db.begin().await?;
    sqlx::query(
        "INSERT INTO field_schemes (id, workspace_id, name, description, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&ws)
    .bind(&name)
    .bind(req.description.trim())
    .bind(Utc::now())
    .execute(&mut *tx)
    .await
    .map_err(scheme_conflict)?;
    for (i, f) in fields.iter().enumerate() {
        f.insert(&mut tx, &id, position_of(i)).await?;
    }
    tx.commit().await?;
    Ok(Json(fetch_scheme(&s.db, &id).await?))
}

fn position_of(i: usize) -> f64 {
    f64::from(u32::try_from(i).unwrap_or(u32::MAX)).mul_add(1000.0, 1000.0)
}

fn ensure_unique_names<'a>(names: impl Iterator<Item = &'a str>) -> AppResult<()> {
    let mut seen = HashSet::new();
    for n in names {
        if !seen.insert(n) {
            return Err(AppError::BadRequest(format!("字段名「{n}」重复")));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct UpdateSchemeReq {
    name: Option<String>,
    description: Option<String>,
    /// 按给定顺序重排字段；必须恰好是方案里全部字段的 id。
    field_order: Option<Vec<String>>,
}

async fn update_scheme(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(req): Json<UpdateSchemeReq>,
) -> AppResult<Json<FieldScheme>> {
    let ws = scheme_workspace(&s.db, &id, &user.id).await?;
    access::ensure_admin(&s.db, &ws, &user.id).await?;
    let mut tx = s.db.begin().await?;
    if let Some(name) = req.name.as_deref() {
        sqlx::query("UPDATE field_schemes SET name = ? WHERE id = ?")
            .bind(validate_scheme_name(name)?)
            .bind(&id)
            .execute(&mut *tx)
            .await
            .map_err(scheme_conflict)?;
    }
    if let Some(d) = req.description.as_deref() {
        sqlx::query("UPDATE field_schemes SET description = ? WHERE id = ?")
            .bind(d.trim())
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(order) = req.field_order {
        let current: HashSet<String> = scheme_fields(&s.db, &id)
            .await?
            .into_iter()
            .map(|f| f.id)
            .collect();
        let given: HashSet<String> = order.iter().cloned().collect();
        if given != current || order.len() != current.len() {
            return Err(AppError::BadRequest("字段顺序需包含方案的全部字段".into()));
        }
        for (i, fid) in order.iter().enumerate() {
            sqlx::query("UPDATE custom_fields SET position = ? WHERE id = ?")
                .bind(position_of(i))
                .bind(fid)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(Json(fetch_scheme(&s.db, &id).await?))
}

async fn remove_scheme(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let ws = scheme_workspace(&s.db, &id, &user.id).await?;
    access::ensure_admin(&s.db, &ws, &user.id).await?;
    // 外键会把使用它的项目置回「无方案」，并级联删掉字段与值。
    sqlx::query("DELETE FROM field_schemes WHERE id = ?")
        .bind(&id)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct DuplicateReq {
    name: String,
}

/// 以现有方案为模板复制出一套新方案（字段与选项都复制，选项 id 保持不变）。
async fn duplicate_scheme(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(req): Json<DuplicateReq>,
) -> AppResult<Json<FieldScheme>> {
    let ws = scheme_workspace(&s.db, &id, &user.id).await?;
    access::ensure_admin(&s.db, &ws, &user.id).await?;
    let src = fetch_scheme(&s.db, &id).await?;
    let new = new_id();
    let mut tx = s.db.begin().await?;
    sqlx::query(
        "INSERT INTO field_schemes (id, workspace_id, name, description, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&new)
    .bind(&ws)
    .bind(validate_scheme_name(&req.name)?)
    .bind(&src.description)
    .bind(Utc::now())
    .execute(&mut *tx)
    .await
    .map_err(scheme_conflict)?;
    for f in &src.fields {
        FieldDraft {
            name: f.name.clone(),
            kind: f.kind.clone(),
            options: f.options.clone(),
            required: f.required,
            description: f.description.clone(),
        }
        .insert(&mut tx, &new, f.position)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(fetch_scheme(&s.db, &new).await?))
}

// ───────────────────────── 字段定义 ─────────────────────────

#[derive(Deserialize)]
struct OptionReq {
    /// 已有选项带 id，新选项省略。
    id: Option<String>,
    name: String,
    color: Option<String>,
}

#[derive(Deserialize)]
struct FieldReq {
    name: String,
    kind: String,
    #[serde(default)]
    options: Vec<OptionReq>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    description: String,
}

struct FieldDraft {
    name: String,
    kind: String,
    options: Vec<FieldOption>,
    required: bool,
    description: String,
}

fn validate_field_name(name: &str) -> AppResult<String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 30 {
        return Err(AppError::BadRequest(
            "字段名称长度需在 1-30 个字符之间".into(),
        ));
    }
    Ok(n.to_owned())
}

fn has_options(kind: &str) -> bool {
    kind == "select" || kind == "multi_select"
}

fn normalize_options(kind: &str, opts: Vec<OptionReq>) -> AppResult<Vec<FieldOption>> {
    if !has_options(kind) {
        return Ok(Vec::new());
    }
    let mut out: Vec<FieldOption> = Vec::with_capacity(opts.len());
    for (i, o) in opts.into_iter().enumerate() {
        let name = o.name.trim().to_owned();
        if name.is_empty() || name.chars().count() > 30 {
            return Err(AppError::BadRequest(
                "选项名称长度需在 1-30 个字符之间".into(),
            ));
        }
        if out.iter().any(|x| x.name == name) {
            return Err(AppError::BadRequest(format!("选项「{name}」重复")));
        }
        out.push(FieldOption {
            id: o.id.filter(|x| !x.is_empty()).unwrap_or_else(new_id),
            name,
            color: o
                .color
                .filter(|c| c.starts_with('#') && c.len() <= 9)
                .unwrap_or_else(|| OPTION_COLORS[i % OPTION_COLORS.len()].to_owned()),
        });
    }
    if out.is_empty() {
        return Err(AppError::BadRequest("单选/多选字段至少需要一个选项".into()));
    }
    if out.len() > 100 {
        return Err(AppError::BadRequest("选项不能超过 100 个".into()));
    }
    Ok(out)
}

impl TryFrom<FieldReq> for FieldDraft {
    type Error = AppError;
    fn try_from(r: FieldReq) -> AppResult<Self> {
        if !FIELD_KINDS.contains(&r.kind.as_str()) {
            return Err(AppError::BadRequest("无效的字段类型".into()));
        }
        Ok(Self {
            name: validate_field_name(&r.name)?,
            options: normalize_options(&r.kind, r.options)?,
            kind: r.kind,
            required: r.required,
            description: r.description.trim().to_owned(),
        })
    }
}

impl FieldDraft {
    async fn insert(
        &self,
        tx: &mut sqlx::SqliteConnection,
        scheme_id: &str,
        position: f64,
    ) -> AppResult<String> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO custom_fields (id, scheme_id, name, kind, options, required, description, position)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(scheme_id)
        .bind(&self.name)
        .bind(&self.kind)
        .bind(serde_json::to_string(&self.options).map_err(crate::error::internal)?)
        .bind(self.required)
        .bind(&self.description)
        .bind(position)
        .execute(&mut *tx)
        .await
        .map_err(field_conflict)?;
        Ok(id)
    }
}

fn field_conflict(e: sqlx::Error) -> AppError {
    match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("方案中已有同名字段".into()),
        other => other,
    }
}

async fn create_field(
    State(s): State<AppState>,
    user: AuthUser,
    Path(scheme_id): Path<String>,
    Json(req): Json<FieldReq>,
) -> AppResult<Json<CustomField>> {
    let ws = scheme_workspace(&s.db, &scheme_id, &user.id).await?;
    access::ensure_admin(&s.db, &ws, &user.id).await?;
    let draft = FieldDraft::try_from(req)?;
    let (max,): (Option<f64>,) =
        sqlx::query_as("SELECT MAX(position) FROM custom_fields WHERE scheme_id = ?")
            .bind(&scheme_id)
            .fetch_one(&s.db)
            .await?;
    let mut conn = s.db.acquire().await?;
    let id = draft
        .insert(&mut conn, &scheme_id, max.unwrap_or(0.0) + 1000.0)
        .await?;
    drop(conn);
    Ok(Json(fetch_field(&s.db, &id).await?))
}

async fn fetch_field(db: &sqlx::SqlitePool, id: &str) -> AppResult<CustomField> {
    sqlx::query_as::<_, CustomField>("SELECT * FROM custom_fields WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound("自定义字段"))
}

/// 字段的类型创建后不可修改：改类型会让已有值全部失效。
#[derive(Deserialize)]
struct UpdateFieldReq {
    name: Option<String>,
    options: Option<Vec<OptionReq>>,
    required: Option<bool>,
    description: Option<String>,
}

async fn update_field(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(req): Json<UpdateFieldReq>,
) -> AppResult<Json<CustomField>> {
    let cur = fetch_field(&s.db, &id).await?;
    let ws = scheme_workspace(&s.db, &cur.scheme_id, &user.id).await?;
    access::ensure_admin(&s.db, &ws, &user.id).await?;
    let mut tx = s.db.begin().await?;
    if let Some(n) = req.name.as_deref() {
        sqlx::query("UPDATE custom_fields SET name = ? WHERE id = ?")
            .bind(validate_field_name(n)?)
            .bind(&id)
            .execute(&mut *tx)
            .await
            .map_err(field_conflict)?;
    }
    if let Some(opts) = req.options {
        let opts = normalize_options(&cur.kind, opts)?;
        sqlx::query("UPDATE custom_fields SET options = ? WHERE id = ?")
            .bind(serde_json::to_string(&opts).map_err(crate::error::internal)?)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        // 删掉的选项从任务值里剔除，避免残留指向不存在选项的值。
        let keep: HashSet<&str> = opts.iter().map(|o| o.id.as_str()).collect();
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT issue_id, value FROM issue_field_values WHERE field_id = ?")
                .bind(&id)
                .fetch_all(&mut *tx)
                .await?;
        for (issue_id, raw) in rows {
            let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            let next = match v {
                Value::String(ref o) if keep.contains(o.as_str()) => continue,
                Value::Array(xs) => {
                    let kept: Vec<Value> = xs
                        .iter()
                        .filter(|x| x.as_str().is_some_and(|o| keep.contains(o)))
                        .cloned()
                        .collect();
                    if kept.len() == xs.len() {
                        continue;
                    }
                    (!kept.is_empty()).then_some(Value::Array(kept))
                }
                _ => None,
            };
            match next {
                Some(v) => {
                    sqlx::query(
                        "UPDATE issue_field_values SET value = ? WHERE issue_id = ? AND field_id = ?",
                    )
                    .bind(v.to_string())
                    .bind(&issue_id)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
                }
                None => {
                    sqlx::query(
                        "DELETE FROM issue_field_values WHERE issue_id = ? AND field_id = ?",
                    )
                    .bind(&issue_id)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }
    }
    if let Some(r) = req.required {
        sqlx::query("UPDATE custom_fields SET required = ? WHERE id = ?")
            .bind(r)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(d) = req.description.as_deref() {
        sqlx::query("UPDATE custom_fields SET description = ? WHERE id = ?")
            .bind(d.trim())
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(fetch_field(&s.db, &id).await?))
}

async fn remove_field(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let cur = fetch_field(&s.db, &id).await?;
    let ws = scheme_workspace(&s.db, &cur.scheme_id, &user.id).await?;
    access::ensure_admin(&s.db, &ws, &user.id).await?;
    sqlx::query("DELETE FROM custom_fields WHERE id = ?")
        .bind(&id)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ───────────────────────── 任务上的值 ─────────────────────────

/// 把客户端给的值校验并规范化；`None` 表示清空。
fn normalize_value(
    f: &CustomField,
    v: &Value,
    members: &HashSet<String>,
) -> AppResult<Option<Value>> {
    let bad = |what: &str| AppError::BadRequest(format!("字段「{}」{what}", f.name));
    if v.is_null() {
        return Ok(None);
    }
    let out = match f.kind.as_str() {
        "text" | "url" => {
            let s = v.as_str().ok_or_else(|| bad("应为文本"))?.trim();
            if s.is_empty() {
                return Ok(None);
            }
            if s.chars().count() > 2000 {
                return Err(bad("内容过长（上限 2000 字）"));
            }
            if f.kind == "url" && !(s.starts_with("http://") || s.starts_with("https://")) {
                return Err(bad("应为 http(s) 链接"));
            }
            Value::String(s.to_owned())
        }
        "number" => {
            let n = match v {
                Value::Number(n) => n.as_f64(),
                Value::String(s) if s.trim().is_empty() => return Ok(None),
                Value::String(s) => s.trim().parse::<f64>().ok(),
                _ => None,
            }
            .filter(|n| n.is_finite())
            .ok_or_else(|| bad("应为数字"))?;
            serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
        }
        "date" => {
            let s = v.as_str().ok_or_else(|| bad("应为日期"))?.trim();
            if s.is_empty() {
                return Ok(None);
            }
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map_err(|_| bad("日期格式应为 YYYY-MM-DD"))?;
            Value::String(s.to_owned())
        }
        "checkbox" => {
            let b = v.as_bool().ok_or_else(|| bad("应为布尔值"))?;
            if !b {
                // 未勾选与未填写等价，不占存储。
                return Ok(None);
            }
            Value::Bool(true)
        }
        "member" => {
            let s = v.as_str().ok_or_else(|| bad("应为成员 id"))?;
            if s.is_empty() {
                return Ok(None);
            }
            if !members.contains(s) {
                return Err(bad("不是工作区成员"));
            }
            Value::String(s.to_owned())
        }
        "select" => {
            let s = v.as_str().ok_or_else(|| bad("应为选项"))?;
            if s.is_empty() {
                return Ok(None);
            }
            Value::String(resolve_option(f, s).ok_or_else(|| bad("选项无效"))?)
        }
        "multi_select" => {
            let xs = v.as_array().ok_or_else(|| bad("应为选项数组"))?;
            let mut ids: Vec<String> = Vec::new();
            for x in xs {
                let s = x.as_str().ok_or_else(|| bad("选项无效"))?;
                let id = resolve_option(f, s).ok_or_else(|| bad("选项无效"))?;
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            if ids.is_empty() {
                return Ok(None);
            }
            Value::Array(ids.into_iter().map(Value::String).collect())
        }
        _ => return Err(bad("类型未知")),
    };
    Ok(Some(out))
}

/// 选项可以用 id 或名称指定（CLI 与 Agent 只知道名称）。
fn resolve_option(f: &CustomField, s: &str) -> Option<String> {
    f.options
        .iter()
        .find(|o| o.id == s)
        .or_else(|| f.options.iter().find(|o| o.name == s))
        .map(|o| o.id.clone())
}

/// 已校验、待写入的字段值变更。
#[derive(Default)]
pub struct ValueChanges {
    /// `(字段, 新值)`；新值为 None 表示清空。
    changes: Vec<(CustomField, Option<Value>)>,
}

/// 校验一组字段值。键可以是字段 id 或字段名称。
///
/// `existing` 为任务当前值（新建时为空）；`creating` 时检查必填字段。
pub async fn validate_values(
    db: &sqlx::SqlitePool,
    project_id: &str,
    workspace_id: &str,
    input: &BTreeMap<String, Value>,
    existing: &BTreeMap<String, Value>,
    creating: bool,
) -> AppResult<ValueChanges> {
    let fields = fields_of_project(db, project_id).await?;
    let members: HashSet<String> = sqlx::query_as::<_, (String,)>(
        "SELECT user_id FROM workspace_members WHERE workspace_id = ?",
    )
    .bind(workspace_id)
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|(id,)| id)
    .collect();
    let mut changes = Vec::new();
    for (key, v) in input {
        let f = fields
            .iter()
            .find(|f| &f.id == key)
            .or_else(|| fields.iter().find(|f| &f.name == key))
            .ok_or_else(|| {
                AppError::BadRequest(format!("项目当前的字段方案中没有字段「{key}」"))
            })?;
        let nv = normalize_value(f, v, &members)?;
        if nv.as_ref() != existing.get(&f.id) {
            changes.push((f.clone(), nv));
        }
    }
    for f in fields.iter().filter(|f| f.required) {
        let after = changes
            .iter()
            .find(|(c, _)| c.id == f.id)
            .map_or_else(|| existing.get(&f.id).cloned(), |(_, v)| v.clone());
        let touched = changes.iter().any(|(c, _)| c.id == f.id);
        if after.is_none() && (creating || touched) {
            return Err(AppError::BadRequest(format!("字段「{}」为必填", f.name)));
        }
    }
    Ok(ValueChanges { changes })
}

impl ValueChanges {
    /// 写入并返回改动过的字段名，用于记录动态。
    pub async fn apply(
        self,
        tx: &mut sqlx::SqliteConnection,
        issue_id: &str,
    ) -> AppResult<Vec<String>> {
        let mut names = Vec::with_capacity(self.changes.len());
        for (f, v) in self.changes {
            match v {
                Some(v) => {
                    sqlx::query(
                        "INSERT INTO issue_field_values (issue_id, field_id, value) VALUES (?, ?, ?)
                         ON CONFLICT (issue_id, field_id) DO UPDATE SET value = excluded.value",
                    )
                    .bind(issue_id)
                    .bind(&f.id)
                    .bind(v.to_string())
                    .execute(&mut *tx)
                    .await?;
                }
                None => {
                    sqlx::query(
                        "DELETE FROM issue_field_values WHERE issue_id = ? AND field_id = ?",
                    )
                    .bind(issue_id)
                    .bind(&f.id)
                    .execute(&mut *tx)
                    .await?;
                }
            }
            names.push(f.name);
        }
        Ok(names)
    }
}

/// 把字段值渲染成人能读的文本（导出、CLI 展示用）。
pub fn display_value(f: &CustomField, v: &Value, member_name: impl Fn(&str) -> String) -> String {
    let opt = |id: &str| {
        f.options
            .iter()
            .find(|o| o.id == id)
            .map_or_else(String::new, |o| o.name.clone())
    };
    match (f.kind.as_str(), v) {
        ("checkbox", Value::Bool(b)) => if *b { "是" } else { "否" }.to_owned(),
        ("select", Value::String(s)) => opt(s),
        ("multi_select", Value::Array(xs)) => xs
            .iter()
            .filter_map(Value::as_str)
            .map(opt)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("、"),
        ("member", Value::String(s)) => member_name(s),
        (_, Value::String(s)) => s.clone(),
        (_, Value::Number(n)) => n.to_string(),
        (_, other) => other.to_string(),
    }
}
