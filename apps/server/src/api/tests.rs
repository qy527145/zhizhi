//! 附件、令牌、过滤与保存视图的端到端测试（进程内驱动 Router）。

use axum::http::StatusCode;
use serde_json::json;

use crate::test_support::{Client, PNG};

#[tokio::test]
async fn upload_attach_download_roundtrip() {
    let c = Client::new().await;
    let (tok, proj) = c.seed("a@x.com", "ws-a").await;

    let (status, att) = c.upload("ws-a", &tok, "shot.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(att["mime"], "image/png");
    let att_id = att["id"].as_str().unwrap();

    let (status, issue) = c
        .json(
            "POST",
            &format!("/api/projects/{proj}/issues"),
            Some(&tok),
            Some(json!({
                "title": "带图的任务",
                "description": format!("看这里 ![截图]({att_id})"),
                "attachment_ids": [att_id],
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{issue}");
    assert_eq!(issue["attachments"][0]["id"], att_id);

    let (status, bytes) = c.raw(&format!("/api/files/{att_id}"), &tok).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);
}

#[tokio::test]
async fn rejects_disallowed_mime() {
    let c = Client::new().await;
    let (tok, _) = c.seed("a@x.com", "ws-a").await;
    // 二进制但不在白名单里（这里用 PDF 文件头）。
    let (status, _) = c
        .upload("ws-a", &tok, "a.pdf", b"%PDF-1.4\n\xff\xfe\x00\x01binary")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn outsiders_cannot_download_or_reference() {
    let c = Client::new().await;
    let (ta, _) = c.seed("a@x.com", "ws-a").await;
    let (tb, pb) = c.seed("b@x.com", "ws-b").await;
    let (_, att) = c.upload("ws-a", &ta, "a.png", PNG).await;
    let att_id = att["id"].as_str().unwrap();

    // 非工作区成员不能下载。
    let (status, _) = c.raw(&format!("/api/files/{att_id}"), &tb).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 也不能在自己的任务里绑定或引用别的工作区的附件。
    let (status, _) = c
        .json(
            "POST",
            &format!("/api/projects/{pb}/issues"),
            Some(&tb),
            Some(json!({ "title": "盗图", "attachment_ids": [att_id] })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = c
        .json(
            "POST",
            &format!("/api/projects/{pb}/issues"),
            Some(&tb),
            Some(json!({ "title": "盗图", "description": format!("![x]({att_id})") })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn token_auth_and_revocation() {
    let c = Client::new().await;
    let (jwt, proj) = c.seed("a@x.com", "ws-a").await;

    let (status, created) = c
        .json(
            "POST",
            "/api/tokens",
            Some(&jwt),
            Some(json!({ "name": "agent" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let pat = created["token"].as_str().unwrap().to_owned();
    assert!(pat.starts_with("zhz_"));

    // 令牌可以访问业务接口……
    let (status, _) = c
        .json(
            "GET",
            &format!("/api/projects/{proj}/issues"),
            Some(&pat),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // ……但不能管理令牌。
    let (status, _) = c.json("GET", "/api/tokens", Some(&pat), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 列表不含明文；吊销后立即失效。
    let (_, list) = c.json("GET", "/api/tokens", Some(&jwt), None).await;
    assert!(list[0].get("token").is_none());
    let id = created["id"].as_str().unwrap();
    let (status, _) = c
        .json("DELETE", &format!("/api/tokens/{id}"), Some(&jwt), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = c.json("GET", "/api/auth/me", Some(&pat), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn list_filters_and_date_range() {
    let c = Client::new().await;
    let (tok, proj) = c.seed("a@x.com", "ws-a").await;
    let create = |title: &'static str, priority: &'static str| {
        let c = &c;
        let tok = tok.clone();
        let proj = proj.clone();
        async move {
            c.json(
                "POST",
                &format!("/api/projects/{proj}/issues"),
                Some(&tok),
                Some(json!({ "title": title, "priority": priority })),
            )
            .await
        }
    };
    create("修复登录", "urgent").await;
    create("写文档", "low").await;

    let (_, rows) = c
        .json(
            "GET",
            &format!("/api/projects/{proj}/issues?priority=urgent,high"),
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(rows.as_array().unwrap().len(), 1);
    let (_, rows) = c
        .json(
            "GET",
            &format!("/api/projects/{proj}/issues?q=%E6%96%87%E6%A1%A3"),
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(rows[0]["title"], "写文档");

    let (status, _) = c
        .json(
            "POST",
            &format!("/api/projects/{proj}/issues"),
            Some(&tok),
            Some(json!({ "title": "倒序", "start_date": "2026-05-02", "due_date": "2026-05-01" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn comment_binds_images_and_project_delete_cleans_up() {
    let c = Client::new().await;
    let (tok, proj) = c.seed("a@x.com", "ws-a").await;
    let (_, issue) = c
        .json(
            "POST",
            &format!("/api/projects/{proj}/issues"),
            Some(&tok),
            Some(json!({ "title": "任务" })),
        )
        .await;
    let issue_id = issue["id"].as_str().unwrap();
    let (_, att) = c.upload("ws-a", &tok, "a.png", PNG).await;
    let att_id = att["id"].as_str().unwrap();

    // 引用了但没绑定：拒绝，且不留下评论。
    let path = format!("/api/issues/{issue_id}/comments");
    let body = format!("![图]({att_id})");
    let (status, _) = c
        .json("POST", &path, Some(&tok), Some(json!({ "body": body })))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, list) = c.json("GET", &path, Some(&tok), None).await;
    assert_eq!(list.as_array().unwrap().len(), 0);

    let (status, _) = c
        .json(
            "POST",
            &path,
            Some(&tok),
            Some(json!({ "body": body, "attachment_ids": [att_id] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, fresh) = c
        .json("GET", &format!("/api/issues/{issue_id}"), Some(&tok), None)
        .await;
    assert_eq!(fresh["attachments"][0]["id"], att_id);

    // 删除项目后附件记录一并清除，不能再下载。
    let (status, _) = c
        .json("DELETE", &format!("/api/projects/{proj}"), Some(&tok), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = c.raw(&format!("/api/files/{att_id}"), &tok).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn saved_views_are_private() {
    let c = Client::new().await;
    let (tok, proj) = c.seed("a@x.com", "ws-a").await;
    let (status, v) = c
        .json(
            "POST",
            &format!("/api/projects/{proj}/views"),
            Some(&tok),
            Some(json!({ "name": "我的紧急", "config": { "kind": "table" } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["config"]["kind"], "table");

    let (status, _) = c
        .json(
            "POST",
            &format!("/api/projects/{proj}/views"),
            Some(&tok),
            Some(json!({ "name": "坏配置", "config": [1, 2] })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn lookup_issue_by_key() {
    let c = Client::new().await;
    let (tok, proj) = c.seed("a@x.com", "ws-a").await;
    c.json(
        "POST",
        &format!("/api/projects/{proj}/issues"),
        Some(&tok),
        Some(json!({ "title": "第一个" })),
    )
    .await;
    let (status, issue) = c
        .json(
            "GET",
            "/api/workspaces/ws-a/issues/core-1",
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(issue["title"], "第一个");

    let (status, _) = c
        .json(
            "GET",
            "/api/workspaces/ws-a/issues/CORE-9",
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = c
        .json(
            "GET",
            "/api/workspaces/ws-a/issues/nonsense",
            Some(&tok),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 别的工作区的人用编号也拿不到。
    let (other, _) = c.seed("b@x.com", "ws-b").await;
    let (status, _) = c
        .json(
            "GET",
            "/api/workspaces/ws-a/issues/CORE-1",
            Some(&other),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// 管理员建方案 → 项目选用 → 任务读写自定义字段 → 复制方案 → 删除选项清理值。
#[tokio::test]
async fn custom_field_schemes_roundtrip() {
    let c = Client::new().await;
    let (tok, proj) = c.seed("a@x.com", "ws-a").await;

    let (status, scheme) = c
        .json(
            "POST",
            "/api/workspaces/ws-a/field-schemes",
            Some(&tok),
            Some(json!({
                "name": "研发缺陷",
                "fields": [
                    { "name": "严重程度", "kind": "select", "required": true,
                      "options": [{ "name": "致命" }, { "name": "一般" }] },
                    { "name": "工时", "kind": "number" },
                    { "name": "影响版本", "kind": "multi_select",
                      "options": [{ "name": "v1" }, { "name": "v2" }] },
                    { "name": "已复现", "kind": "checkbox" },
                ],
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{scheme}");
    let sid = scheme["id"].as_str().unwrap();
    let fields = scheme["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 4);
    let severity = fields[0]["id"].as_str().unwrap();
    let fatal = fields[0]["options"][0]["id"].as_str().unwrap();
    let hours = fields[1]["id"].as_str().unwrap();

    // 项目选用方案。
    let (status, p) = c
        .json(
            "PATCH",
            &format!("/api/projects/{proj}"),
            Some(&tok),
            Some(json!({ "field_scheme_id": sid })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["field_scheme_id"], sid);

    // 必填字段缺失时拒绝创建。
    let (status, _) = c
        .json(
            "POST",
            &format!("/api/projects/{proj}/issues"),
            Some(&tok),
            Some(json!({ "title": "缺字段" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 按字段名 + 选项名写入（CLI / Agent 的用法）。
    let (status, issue) = c
        .json(
            "POST",
            &format!("/api/projects/{proj}/issues"),
            Some(&tok),
            Some(json!({
                "title": "登录崩溃",
                "custom_fields": { "严重程度": "致命", "工时": "2.5", "影响版本": ["v1", "v2"] },
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{issue}");
    assert_eq!(issue["custom_fields"][severity], fatal);
    assert_eq!(issue["custom_fields"][hours], 2.5);
    let iid = issue["id"].as_str().unwrap();

    // 非法值、清空必填都被拒绝；清空普通字段可以。
    for bad in [json!({ "工时": "abc" }), json!({ severity: null })] {
        let (status, _) = c
            .json(
                "PATCH",
                &format!("/api/issues/{iid}"),
                Some(&tok),
                Some(json!({ "custom_fields": bad })),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (_, issue) = c
        .json(
            "PATCH",
            &format!("/api/issues/{iid}"),
            Some(&tok),
            Some(json!({ "custom_fields": { hours: null } })),
        )
        .await;
    assert!(issue["custom_fields"].get(hours).is_none());

    // 删除选项后，任务上指向它的值被清理。
    let (status, _) = c
        .json(
            "PATCH",
            &format!("/api/custom-fields/{severity}"),
            Some(&tok),
            Some(json!({ "options": [{ "id": fields[0]["options"][1]["id"], "name": "一般" }] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, issue) = c
        .json("GET", &format!("/api/issues/{iid}"), Some(&tok), None)
        .await;
    assert!(issue["custom_fields"].get(severity).is_none());
}

/// 方案可以复制成新模板，字段与选项随之复制。
#[tokio::test]
async fn duplicate_field_scheme() {
    let c = Client::new().await;
    let (tok, _) = c.seed("a@x.com", "ws-a").await;
    let (_, scheme) = c
        .json(
            "POST",
            "/api/workspaces/ws-a/field-schemes",
            Some(&tok),
            Some(json!({ "name": "研发缺陷", "fields": [
                { "name": "严重程度", "kind": "select", "options": [{ "name": "致命" }] },
                { "name": "工时", "kind": "number" },
            ] })),
        )
        .await;
    let sid = scheme["id"].as_str().unwrap();
    // 复制方案作为新模板。
    let (status, copy) = c
        .json(
            "POST",
            &format!("/api/field-schemes/{sid}/duplicate"),
            Some(&tok),
            Some(json!({ "name": "研发缺陷（副本）" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{copy}");
    assert_eq!(copy["fields"].as_array().unwrap().len(), 2);
    assert_eq!(copy["fields"][0]["options"][0]["name"], "致命");

    // 同名方案冲突。
    let (status, _) = c
        .json(
            "POST",
            &format!("/api/field-schemes/{sid}/duplicate"),
            Some(&tok),
            Some(json!({ "name": "研发缺陷" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

/// 普通成员只能使用方案，不能创建方案，也不能切换项目的方案。
#[tokio::test]
async fn only_admins_manage_field_schemes() {
    let c = Client::new().await;
    let (tok, proj) = c.seed("a@x.com", "ws-a").await;
    let (tb, _) = c.seed("b@x.com", "ws-b").await;
    c.json(
        "POST",
        "/api/workspaces/ws-a/members",
        Some(&tok),
        Some(json!({ "email": "b@x.com" })),
    )
    .await;
    let (status, _) = c
        .json(
            "POST",
            "/api/workspaces/ws-a/field-schemes",
            Some(&tb),
            Some(json!({ "name": "越权" })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = c
        .json(
            "PATCH",
            &format!("/api/projects/{proj}"),
            Some(&tb),
            Some(json!({ "field_scheme_id": null })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn export_issues_to_xlsx() {
    let c = Client::new().await;
    let (tok, proj) = c.seed("a@x.com", "ws-a").await;
    let (_, scheme) = c
        .json(
            "POST",
            "/api/workspaces/ws-a/field-schemes",
            Some(&tok),
            Some(json!({ "name": "默认", "fields": [{ "name": "客户", "kind": "text" }] })),
        )
        .await;
    c.json(
        "PATCH",
        &format!("/api/projects/{proj}"),
        Some(&tok),
        Some(json!({ "field_scheme_id": scheme["id"] })),
    )
    .await;
    let mut ids = Vec::new();
    for t in ["甲", "乙"] {
        let (_, i) = c
            .json(
                "POST",
                &format!("/api/projects/{proj}/issues"),
                Some(&tok),
                Some(json!({ "title": t, "custom_fields": { "客户": "某某公司" } })),
            )
            .await;
        ids.push(i["id"].as_str().unwrap().to_owned());
    }

    let (status, bytes) = c.raw(&format!("/api/projects/{proj}/export"), &tok).await;
    assert_eq!(status, StatusCode::OK);
    // 解开 xlsx 核对内容：自定义字段的表头和值都在，且排在「描述」之前。
    let (header, values) = xlsx_header_and_strings(&bytes);
    assert!(
        values.iter().any(|v| v == "某某公司"),
        "自定义字段值未导出：{values:?}"
    );
    let col = |s: &str| header.iter().position(|x| x == s);
    let field = col("客户").unwrap_or_else(|| panic!("缺少自定义字段列：{header:?}"));
    assert!(
        field < col("描述").unwrap(),
        "自定义字段应在描述列之前：{header:?}"
    );

    let (status, _) = c
        .json(
            "POST",
            "/api/workspaces/ws-a/export",
            Some(&tok),
            Some(json!({ "issue_ids": ids, "title": "核心" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // 其他工作区的成员不能导出。
    let (tb, _) = c.seed("b@x.com", "ws-b").await;
    let (status, _) = c.raw(&format!("/api/projects/{proj}/export"), &tb).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = c
        .json(
            "POST",
            "/api/workspaces/ws-b/export",
            Some(&tb),
            Some(json!({ "issue_ids": ids })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// 解析导出的 xlsx：返回第一行表头（按列顺序）和共享字符串表里的全部文本。
fn xlsx_header_and_strings(bytes: &[u8]) -> (Vec<String>, Vec<String>) {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("xlsx 是 zip");
    let mut read = |name: &str| {
        let mut xml = String::new();
        zip.by_name(name)
            .expect(name)
            .read_to_string(&mut xml)
            .unwrap();
        xml
    };
    let strings: Vec<String> = read("xl/sharedStrings.xml")
        .split("<t")
        .skip(1)
        .filter_map(|p| p.split_once('>').and_then(|(_, r)| r.split_once("</t>")))
        .map(|(t, _)| t.to_owned())
        .collect();
    let sheet = read("xl/worksheets/sheet1.xml");
    let row1 = sheet
        .split("<row r=\"1\"")
        .nth(1)
        .and_then(|r| r.split("</row>").next())
        .expect("表头行");
    // 单元格按列顺序写出，值是共享字符串的下标。
    let header = row1
        .split("<v>")
        .skip(1)
        .filter_map(|v| v.split("</v>").next()?.parse::<usize>().ok())
        .map(|i| strings[i].clone())
        .collect();
    (header, strings)
}
