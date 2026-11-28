import type {
  CustomField,
  CustomFieldInput,
  CustomFieldKind,
  FieldOptionInput,
  FieldScheme,
  Project,
} from "@zhizhi/shared";
import { cn } from "@zhizhi/ui/lib/utils";
import { Button, Empty, Field, Input, Modal, Spinner } from "@zhizhi/ui/ui";
import {
  ArrowDown,
  ArrowUp,
  Copy,
  LayoutTemplate,
  Pencil,
  Plus,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";
import { FIELD_KIND_META } from "@/components/CustomFields";
import { LabelDot } from "@/components/icons";
import { LABEL_COLORS } from "@/lib/constants";
import { useAuth } from "@/stores/auth";
import { useFields } from "@/stores/fields";
import { useIssues } from "@/stores/issues";
import { toast } from "@/stores/toast";
import { useWorkspace } from "@/stores/workspace";

/** 内置的起步模板：一键生成一套常用方案，再按需修改。 */
const PRESETS: { name: string; description: string; fields: CustomFieldInput[] }[] = [
  {
    name: "软件研发",
    description: "需求与缺陷跟踪常用字段",
    fields: [
      {
        name: "任务类型",
        kind: "select",
        required: true,
        options: [{ name: "需求" }, { name: "缺陷" }, { name: "优化" }, { name: "技术债" }],
      },
      { name: "故事点", kind: "number" },
      {
        name: "严重程度",
        kind: "select",
        options: [{ name: "致命" }, { name: "严重" }, { name: "一般" }, { name: "轻微" }],
      },
      { name: "影响版本", kind: "multi_select", options: [{ name: "v1.0" }, { name: "v1.1" }] },
      { name: "测试负责人", kind: "member" },
      { name: "需求文档", kind: "url" },
    ],
  },
  {
    name: "市场运营",
    description: "活动与内容排期",
    fields: [
      {
        name: "渠道",
        kind: "multi_select",
        options: [{ name: "公众号" }, { name: "微博" }, { name: "小红书" }, { name: "线下" }],
      },
      { name: "预算（元）", kind: "number" },
      { name: "上线日期", kind: "date" },
      { name: "已审核", kind: "checkbox" },
      { name: "物料链接", kind: "url" },
    ],
  },
  {
    name: "客户支持",
    description: "工单处理",
    fields: [
      { name: "客户名称", kind: "text", required: true },
      {
        name: "工单来源",
        kind: "select",
        options: [{ name: "电话" }, { name: "邮件" }, { name: "在线客服" }],
      },
      {
        name: "满意度",
        kind: "select",
        options: [{ name: "满意" }, { name: "一般" }, { name: "不满意" }],
      },
      { name: "回访日期", kind: "date" },
    ],
  },
];

const KINDS = Object.keys(FIELD_KIND_META) as CustomFieldKind[];
const hasOptions = (k: CustomFieldKind) => k === "select" || k === "multi_select";

/** 工作区「自定义字段」管理页：维护字段方案（模板），并为项目选用方案。 */
export function FieldSchemesPage() {
  const slug = useWorkspace((s) => s.slug);
  const members = useWorkspace((s) => s.members);
  const projects = useWorkspace((s) => s.projects);
  const me = useAuth((s) => s.user?.id);
  const role = members.find((m) => m.id === me)?.role;
  const canManage = role === "owner" || role === "admin";
  const schemes = useFields((s) => (s.slug === slug ? s.schemes : null));
  const load = useFields((s) => s.load);
  const createScheme = useFields((s) => s.createScheme);
  const [creating, setCreating] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);

  useEffect(() => {
    if (slug) load(slug).catch((e) => toast.error((e as Error).message));
  }, [slug, load]);

  const current = schemes?.find((s) => s.id === selected) ?? schemes?.[0];

  const fromPreset = async (p: (typeof PRESETS)[number]) => {
    try {
      let name = p.name;
      for (let i = 2; schemes?.some((s) => s.name === name); i++) name = `${p.name} ${i}`;
      const s = await createScheme({ ...p, name });
      setSelected(s.id);
      toast.success(`已创建方案「${s.name}」`);
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex h-12 shrink-0 items-center gap-2 border-b border-zinc-200/80 px-5">
        <SlidersHorizontal size={15} className="text-zinc-400" />
        <h1 className="text-[14px] font-medium">自定义字段</h1>
        <span className="text-xs text-zinc-400">
          把字段组合成方案模板，项目选用后任务即拥有这些字段
        </span>
        <span className="flex-1" />
        {canManage && (
          <Button variant="primary" onClick={() => setCreating(true)}>
            <Plus size={14} /> 新建方案
          </Button>
        )}
      </header>

      {!schemes ? (
        <div className="flex flex-1 items-center justify-center">
          <Spinner />
        </div>
      ) : schemes.length === 0 ? (
        <div className="flex-1 overflow-y-auto">
          <Empty
            icon={<LayoutTemplate size={18} />}
            title="还没有字段方案"
            desc={
              canManage
                ? "从下面的模板开始，或者新建一套空方案"
                : "请联系工作区所有者或管理员创建字段方案"
            }
          />
          {canManage && <PresetGrid onPick={fromPreset} />}
        </div>
      ) : (
        <div className="flex min-h-0 flex-1">
          <aside className="w-60 shrink-0 space-y-0.5 overflow-y-auto border-r border-zinc-200/80 p-2">
            {schemes.map((s) => (
              <button
                key={s.id}
                type="button"
                onClick={() => setSelected(s.id)}
                className={cn(
                  "flex w-full flex-col items-start rounded-md px-2.5 py-2 text-left transition-colors hover:bg-zinc-100",
                  current?.id === s.id && "bg-zinc-100",
                )}
              >
                <span className="w-full truncate text-[13px] font-medium text-zinc-800">
                  {s.name}
                </span>
                <span className="text-xs text-zinc-400">
                  {s.fields.length} 个字段 · {usageText(projects, s.id)}
                </span>
              </button>
            ))}
            {canManage && (
              <div className="mt-3 border-t border-zinc-100 pt-3">
                <div className="mb-1 px-2.5 text-[11px] font-medium text-zinc-400">从模板创建</div>
                {PRESETS.map((p) => (
                  <button
                    key={p.name}
                    type="button"
                    onClick={() => fromPreset(p)}
                    className="flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-xs text-zinc-600 hover:bg-zinc-100"
                  >
                    <LayoutTemplate size={12} className="text-zinc-400" /> {p.name}
                  </button>
                ))}
              </div>
            )}
          </aside>
          <div className="min-w-0 flex-1 overflow-y-auto">
            {current && (
              <SchemeEditor
                key={current.id}
                scheme={current}
                canManage={canManage}
                onDeleted={() => setSelected(null)}
                onDuplicated={(id) => setSelected(id)}
              />
            )}
          </div>
        </div>
      )}

      {creating && (
        <SchemeModal
          onClose={() => setCreating(false)}
          onSubmit={async (name, description) => {
            const s = await createScheme({ name, description });
            setSelected(s.id);
            toast.success(`已创建方案「${s.name}」`);
          }}
        />
      )}
    </div>
  );
}

function usageText(projects: Project[], schemeId: string) {
  const n = projects.filter((p) => p.field_scheme_id === schemeId).length;
  return n ? `${n} 个项目在用` : "未被使用";
}

function PresetGrid({ onPick }: { onPick: (p: (typeof PRESETS)[number]) => void }) {
  return (
    <div className="mx-auto grid max-w-3xl grid-cols-3 gap-3 px-6 pb-10">
      {PRESETS.map((p) => (
        <button
          key={p.name}
          type="button"
          onClick={() => onPick(p)}
          className="press rounded-xl border border-zinc-200 p-4 text-left transition-colors hover:border-zinc-300 hover:bg-zinc-50"
        >
          <div className="text-[13px] font-medium">{p.name}</div>
          <div className="mt-0.5 text-xs text-zinc-500">{p.description}</div>
          <div className="mt-3 flex flex-wrap gap-1">
            {p.fields.map((f) => (
              <span
                key={f.name}
                className="inline-flex items-center gap-1 rounded bg-zinc-100 px-1.5 py-0.5 text-[11px] text-zinc-600"
              >
                {FIELD_KIND_META[f.kind].icon}
                {f.name}
              </span>
            ))}
          </div>
        </button>
      ))}
    </div>
  );
}

function SchemeEditor({
  scheme,
  canManage,
  onDeleted,
  onDuplicated,
}: {
  scheme: FieldScheme;
  canManage: boolean;
  onDeleted: () => void;
  onDuplicated: (id: string) => void;
}) {
  const projects = useWorkspace((s) => s.projects);
  const updateProject = useWorkspace((s) => s.updateProject);
  const schemes = useFields((s) => s.schemes);
  const { updateScheme, duplicateScheme, deleteScheme, deleteField } = useFields.getState();
  const [editingMeta, setEditingMeta] = useState(false);
  const [fieldModal, setFieldModal] = useState<CustomField | "new" | null>(null);

  const run = async (fn: () => Promise<unknown>, ok?: string) => {
    try {
      await fn();
      if (ok) toast.success(ok);
    } catch (e) {
      toast.error((e as Error).message);
    }
  };

  const move = (idx: number, d: -1 | 1) => {
    const ids = scheme.fields.map((f) => f.id);
    const j = idx + d;
    if (j < 0 || j >= ids.length) return;
    [ids[idx], ids[j]] = [ids[j] as string, ids[idx] as string];
    run(() => updateScheme(scheme.id, { field_order: ids }));
  };

  return (
    <div className="mx-auto max-w-3xl space-y-8 px-6 py-6">
      <section className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 className="text-base font-semibold">{scheme.name}</h2>
          <p className="mt-1 text-[13px] text-zinc-500">{scheme.description || "暂无说明"}</p>
        </div>
        {canManage && (
          <div className="flex shrink-0 gap-1.5">
            <Button variant="ghost" onClick={() => setEditingMeta(true)}>
              <Pencil size={13} /> 编辑
            </Button>
            <Button
              variant="ghost"
              onClick={() =>
                run(async () => {
                  const s = await duplicateScheme(scheme.id, `${scheme.name}（副本）`);
                  onDuplicated(s.id);
                }, "已复制方案")
              }
            >
              <Copy size={13} /> 复制为新方案
            </Button>
            <Button
              variant="ghost"
              className="hover:text-red-600"
              onClick={() => {
                if (
                  !confirm(
                    `确定删除方案「${scheme.name}」？使用它的项目将不再有这些字段，已填写的值会一并删除。`,
                  )
                )
                  return;
                run(async () => {
                  await deleteScheme(scheme.id);
                  onDeleted();
                }, "方案已删除");
              }}
            >
              <Trash2 size={13} />
            </Button>
          </div>
        )}
      </section>

      <section>
        <div className="mb-2 flex items-center justify-between">
          <h3 className="text-[13px] font-medium">字段 · {scheme.fields.length}</h3>
          {canManage && (
            <Button onClick={() => setFieldModal("new")}>
              <Plus size={13} /> 添加字段
            </Button>
          )}
        </div>
        {scheme.fields.length === 0 ? (
          <div className="rounded-lg border border-dashed border-zinc-200 px-4 py-8 text-center text-xs text-zinc-400">
            这套方案还没有字段
          </div>
        ) : (
          <div className="divide-y divide-zinc-100 rounded-lg border border-zinc-200">
            {scheme.fields.map((f, idx) => (
              <div key={f.id} className="group flex items-center gap-3 px-4 py-2.5">
                <span className="text-zinc-400">{FIELD_KIND_META[f.kind].icon}</span>
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2 text-[13px] font-medium">
                    {f.name}
                    {f.required && (
                      <span className="rounded bg-red-50 px-1 text-[10px] font-normal text-red-600">
                        必填
                      </span>
                    )}
                    <span className="text-xs font-normal text-zinc-400">
                      {FIELD_KIND_META[f.kind].label}
                    </span>
                  </div>
                  {(f.options.length > 0 || f.description) && (
                    <div className="mt-1 flex flex-wrap items-center gap-1 text-xs text-zinc-500">
                      {f.options.map((o) => (
                        <span
                          key={o.id}
                          className="inline-flex items-center gap-1 rounded-full border border-zinc-200 px-1.5"
                        >
                          <LabelDot color={o.color} />
                          {o.name}
                        </span>
                      ))}
                      {f.description && <span className="text-zinc-400">{f.description}</span>}
                    </div>
                  )}
                </div>
                {canManage && (
                  <div className="flex shrink-0 gap-0.5 opacity-0 transition-opacity group-hover:opacity-100">
                    <IconBtn label="上移" disabled={idx === 0} onClick={() => move(idx, -1)}>
                      <ArrowUp size={13} />
                    </IconBtn>
                    <IconBtn
                      label="下移"
                      disabled={idx === scheme.fields.length - 1}
                      onClick={() => move(idx, 1)}
                    >
                      <ArrowDown size={13} />
                    </IconBtn>
                    <IconBtn label="编辑" onClick={() => setFieldModal(f)}>
                      <Pencil size={13} />
                    </IconBtn>
                    <IconBtn
                      label="删除"
                      danger
                      onClick={() => {
                        if (!confirm(`确定删除字段「${f.name}」？所有任务上该字段的值都会被删除。`))
                          return;
                        run(() => deleteField(f), "字段已删除");
                      }}
                    >
                      <Trash2 size={13} />
                    </IconBtn>
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </section>

      <section>
        <h3 className="mb-1 text-[13px] font-medium">应用到项目</h3>
        <p className="mb-2 text-xs text-zinc-500">
          每个项目选用一套方案。切换方案不会删除已填写的值，切回来时数据仍在。
        </p>
        <div className="divide-y divide-zinc-100 rounded-lg border border-zinc-200">
          {projects.map((p) => {
            const on = p.field_scheme_id === scheme.id;
            return (
              <label
                key={p.id}
                className={cn(
                  "flex items-center gap-3 px-4 py-2.5 text-[13px]",
                  canManage && "cursor-pointer hover:bg-zinc-50",
                )}
              >
                <input
                  type="checkbox"
                  checked={on}
                  disabled={!canManage}
                  onChange={() =>
                    run(
                      async () => {
                        await updateProject(p.id, { field_scheme_id: on ? null : scheme.id });
                        await useIssues.getState().invalidateProject(p.id);
                      },
                      on ? `「${p.name}」已停用该方案` : `「${p.name}」已改用该方案`,
                    )
                  }
                  className="accent-accent"
                />
                <span className="flex-1">{p.name}</span>
                <span className="font-mono text-xs text-zinc-400">{p.identifier}</span>
                {!on && p.field_scheme_id && (
                  <span className="text-xs text-zinc-400">
                    当前：
                    {schemes?.find((s) => s.id === p.field_scheme_id)?.name}
                  </span>
                )}
              </label>
            );
          })}
          {projects.length === 0 && (
            <div className="px-4 py-3 text-xs text-zinc-400">工作区还没有项目</div>
          )}
        </div>
      </section>

      {editingMeta && (
        <SchemeModal
          initial={scheme}
          onClose={() => setEditingMeta(false)}
          onSubmit={(name, description) => updateScheme(scheme.id, { name, description })}
        />
      )}
      {fieldModal && (
        <FieldModal
          schemeId={scheme.id}
          field={fieldModal === "new" ? null : fieldModal}
          onClose={() => setFieldModal(null)}
        />
      )}
    </div>
  );
}

function IconBtn({
  label,
  danger,
  ...rest
}: { label: string; danger?: boolean } & React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className={cn(
        "press rounded p-1.5 text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 disabled:opacity-30",
        danger && "hover:text-red-600",
      )}
      {...rest}
    />
  );
}

function SchemeModal({
  initial,
  onClose,
  onSubmit,
}: {
  initial?: FieldScheme;
  onClose: () => void;
  onSubmit: (name: string, description: string) => Promise<unknown>;
}) {
  const [name, setName] = useState(initial?.name ?? "");
  const [desc, setDesc] = useState(initial?.description ?? "");
  const [busy, setBusy] = useState(false);
  return (
    <Modal open onClose={onClose} className="max-w-md">
      <form
        className="space-y-4 p-5"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          try {
            await onSubmit(name.trim(), desc.trim());
            onClose();
          } catch (err) {
            toast.error((err as Error).message);
          } finally {
            setBusy(false);
          }
        }}
      >
        <h2 className="text-[15px] font-semibold">{initial ? "编辑方案" : "新建字段方案"}</h2>
        <Field label="方案名称">
          <Input
            autoFocus
            value={name}
            maxLength={40}
            onChange={(e) => setName(e.target.value)}
            placeholder="如「研发缺陷」"
          />
        </Field>
        <Field label="说明（可选）">
          <Input value={desc} onChange={(e) => setDesc(e.target.value)} />
        </Field>
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose}>
            取消
          </Button>
          <Button type="submit" variant="primary" disabled={!name.trim() || busy}>
            {initial ? "保存" : "创建"}
          </Button>
        </div>
      </form>
    </Modal>
  );
}

function FieldModal({
  schemeId,
  field,
  onClose,
}: {
  schemeId: string;
  field: CustomField | null;
  onClose: () => void;
}) {
  const { createField, updateField } = useFields.getState();
  const [name, setName] = useState(field?.name ?? "");
  const [kind, setKind] = useState<CustomFieldKind>(field?.kind ?? "text");
  const [required, setRequired] = useState(field?.required ?? false);
  const [description, setDescription] = useState(field?.description ?? "");
  const [options, setOptions] = useState<FieldOptionInput[]>(
    field?.options.map((o) => ({ ...o })) ?? [],
  );
  const [optName, setOptName] = useState("");
  const [busy, setBusy] = useState(false);

  const addOption = () => {
    const n = optName.trim();
    if (!n) return;
    if (options.some((o) => o.name === n)) {
      toast.error("选项已存在");
      return;
    }
    setOptions((xs) => [...xs, { name: n, color: LABEL_COLORS[xs.length % LABEL_COLORS.length] }]);
    setOptName("");
  };

  const submit = async () => {
    setBusy(true);
    try {
      const opts = hasOptions(kind) ? options : undefined;
      if (field) {
        await updateField(field, { name: name.trim(), options: opts, required, description });
      } else {
        await createField(schemeId, {
          name: name.trim(),
          kind,
          options: opts,
          required,
          description,
        });
      }
      toast.success(field ? "字段已更新" : "字段已添加");
      onClose();
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal open onClose={onClose} className="max-w-lg" top="10vh">
      <form
        className="max-h-[80vh] space-y-4 overflow-y-auto p-5"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <h2 className="text-[15px] font-semibold">{field ? "编辑字段" : "添加字段"}</h2>
        <Field label="字段名称">
          <Input
            autoFocus
            value={name}
            maxLength={30}
            onChange={(e) => setName(e.target.value)}
            placeholder="如「严重程度」"
          />
        </Field>
        <div className="space-y-1.5">
          <span className="text-xs font-medium text-zinc-600">
            字段类型{field && <span className="font-normal text-zinc-400">（创建后不可修改）</span>}
          </span>
          <div className="grid grid-cols-4 gap-1.5">
            {KINDS.map((k) => (
              <button
                key={k}
                type="button"
                disabled={!!field}
                onClick={() => setKind(k)}
                className={cn(
                  "press flex h-8 items-center justify-center gap-1.5 rounded-md border text-xs transition-colors disabled:cursor-not-allowed",
                  kind === k
                    ? "border-accent bg-accent-soft text-accent-ink"
                    : "border-zinc-200 text-zinc-600 hover:bg-zinc-50 disabled:opacity-40",
                )}
              >
                {FIELD_KIND_META[k].icon}
                {FIELD_KIND_META[k].label}
              </button>
            ))}
          </div>
        </div>
        {hasOptions(kind) && (
          <div className="space-y-1.5">
            <span className="text-xs font-medium text-zinc-600">选项</span>
            <div className="flex flex-wrap gap-1.5">
              {options.map((o, i) => (
                <span
                  key={o.id ?? o.name}
                  className="inline-flex h-6 items-center gap-1.5 rounded-full border border-zinc-200 pr-1 pl-2 text-xs"
                >
                  <button
                    type="button"
                    title="切换颜色"
                    onClick={() =>
                      setOptions((xs) =>
                        xs.map((x, j) => {
                          if (j !== i) return x;
                          const at = LABEL_COLORS.indexOf(x.color ?? "");
                          return { ...x, color: LABEL_COLORS[(at + 1) % LABEL_COLORS.length] };
                        }),
                      )
                    }
                  >
                    <LabelDot color={o.color ?? "#71717a"} />
                  </button>
                  {o.name}
                  <button
                    type="button"
                    aria-label={`删除选项 ${o.name}`}
                    onClick={() => setOptions((xs) => xs.filter((_, j) => j !== i))}
                    className="rounded-full p-0.5 text-zinc-300 hover:bg-zinc-100 hover:text-red-500"
                  >
                    <X size={11} />
                  </button>
                </span>
              ))}
            </div>
            <div className="flex gap-2">
              <Input
                value={optName}
                maxLength={30}
                onChange={(e) => setOptName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                    e.preventDefault();
                    addOption();
                  }
                }}
                placeholder="输入选项后回车"
                className="h-7"
              />
              <Button className="shrink-0" onClick={addOption} disabled={!optName.trim()}>
                添加
              </Button>
            </div>
            {field && (
              <span className="block text-xs text-zinc-400">
                删除选项会同时清除任务上对应的值。
              </span>
            )}
          </div>
        )}
        <Field label="说明（可选）">
          <Input
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            placeholder="填写提示，悬停字段名时显示"
          />
        </Field>
        <label className="flex cursor-pointer items-center gap-2 text-[13px]">
          <input
            type="checkbox"
            checked={required}
            onChange={(e) => setRequired(e.target.checked)}
            className="accent-accent"
          />
          必填（新建任务时必须填写）
        </label>
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose}>
            取消
          </Button>
          <Button
            type="submit"
            variant="primary"
            disabled={!name.trim() || busy || (hasOptions(kind) && options.length === 0)}
          >
            {field ? "保存" : "添加"}
          </Button>
        </div>
      </form>
    </Modal>
  );
}
