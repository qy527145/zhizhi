-- 自定义字段方案：工作区级别的「字段模板」，由所有者/管理员维护。
-- 项目选用一套方案后，任务即拥有方案里的全部自定义字段。
CREATE TABLE field_schemes (
    id           TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    created_at   TEXT NOT NULL,
    UNIQUE (workspace_id, name)
);

-- 方案里的字段定义。kind 决定值的格式（值统一以 JSON 存储）：
--   text / url → 字符串；number → 数字；date → "YYYY-MM-DD"；checkbox → 布尔；
--   select → 选项 id；multi_select → 选项 id 数组；member → 成员 id。
-- options 仅对 select / multi_select 有意义：[{"id","name","color"}]。
CREATE TABLE custom_fields (
    id          TEXT PRIMARY KEY,
    scheme_id   TEXT NOT NULL REFERENCES field_schemes(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('text','number','date','select','multi_select','member','checkbox','url')),
    options     TEXT NOT NULL DEFAULT '[]',
    required    INTEGER NOT NULL DEFAULT 0,
    description TEXT NOT NULL DEFAULT '',
    position    REAL NOT NULL,
    UNIQUE (scheme_id, name)
);
CREATE INDEX idx_custom_fields_scheme ON custom_fields(scheme_id, position);

-- 项目当前使用的方案；删除方案时项目回到「无自定义字段」。
ALTER TABLE projects ADD COLUMN field_scheme_id TEXT REFERENCES field_schemes(id) ON DELETE SET NULL;

-- 任务的自定义字段值。切换方案不删旧值：切回来时数据还在。
CREATE TABLE issue_field_values (
    issue_id TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    field_id TEXT NOT NULL REFERENCES custom_fields(id) ON DELETE CASCADE,
    value    TEXT NOT NULL,
    PRIMARY KEY (issue_id, field_id)
);
CREATE INDEX idx_issue_field_values_field ON issue_field_values(field_id);
