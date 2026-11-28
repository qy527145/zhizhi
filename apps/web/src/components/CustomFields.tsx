import type { CustomField, CustomFieldKind, CustomFieldValue, Member } from "@zhizhi/shared";
import { cn } from "@zhizhi/ui/lib/utils";
import {
  Calendar,
  CheckSquare,
  CircleDot,
  Hash,
  Link as LinkIcon,
  ListChecks,
  Type,
  UserRound,
} from "lucide-react";
import { type ReactNode, useState } from "react";
import { useWorkspace } from "@/stores/workspace";
import { type CommandItem, CommandList } from "./CommandList";
import { Popover } from "./DraftPicker";
import { Avatar, LabelDot } from "./icons";

export const FIELD_KIND_META: Record<CustomFieldKind, { label: string; icon: ReactNode }> = {
  text: { label: "文本", icon: <Type size={13} /> },
  number: { label: "数字", icon: <Hash size={13} /> },
  date: { label: "日期", icon: <Calendar size={13} /> },
  select: { label: "单选", icon: <CircleDot size={13} /> },
  multi_select: { label: "多选", icon: <ListChecks size={13} /> },
  member: { label: "成员", icon: <UserRound size={13} /> },
  checkbox: { label: "勾选", icon: <CheckSquare size={13} /> },
  url: { label: "链接", icon: <LinkIcon size={13} /> },
};

export const isEmptyValue = (v: CustomFieldValue | undefined) =>
  v === undefined || v === null || v === "" || v === false || (Array.isArray(v) && !v.length);

/** 把值渲染成纯文本（表格、筛选、搜索共用）。 */
export function fieldText(
  f: CustomField,
  v: CustomFieldValue | undefined,
  members: Member[],
): string {
  if (isEmptyValue(v)) return "";
  const opt = (id: string) => f.options.find((o) => o.id === id)?.name ?? "";
  switch (f.kind) {
    case "select":
      return opt(String(v));
    case "multi_select":
      return (v as string[]).map(opt).filter(Boolean).join("、");
    case "member":
      return members.find((m) => m.id === v)?.name ?? "";
    case "checkbox":
      return v ? "是" : "";
    default:
      return String(v);
  }
}

/** 只读展示：选项是色点 + 名称，成员带头像。 */
export function FieldValueView({
  field,
  value,
  placeholder = "未填写",
}: {
  field: CustomField;
  value: CustomFieldValue | undefined;
  placeholder?: string;
}) {
  const members = useWorkspace((s) => s.members);
  if (isEmptyValue(value)) return <span className="text-zinc-400">{placeholder}</span>;
  switch (field.kind) {
    case "select":
    case "multi_select": {
      const ids = Array.isArray(value) ? value : [String(value)];
      return (
        <span className="flex flex-wrap gap-1">
          {ids.map((id) => {
            const o = field.options.find((x) => x.id === id);
            return (
              o && (
                <span
                  key={id}
                  className="inline-flex items-center gap-1 rounded-full border border-zinc-200 px-1.5 py-0.5 text-zinc-600"
                >
                  <LabelDot color={o.color} />
                  {o.name}
                </span>
              )
            );
          })}
        </span>
      );
    }
    case "member": {
      const m = members.find((x) => x.id === value);
      return m ? (
        <span className="inline-flex items-center gap-1.5 text-zinc-700">
          <Avatar name={m.name} size={16} />
          {m.name}
        </span>
      ) : (
        <span className="text-zinc-400">未知成员</span>
      );
    }
    case "checkbox":
      return <span className="text-zinc-700">✓ 是</span>;
    case "url":
      return (
        <a
          href={String(value)}
          target="_blank"
          rel="noreferrer noopener"
          onClick={(e) => e.stopPropagation()}
          className="truncate text-accent hover:underline"
        >
          {String(value)}
        </a>
      );
    default:
      return <span className="break-all text-zinc-700">{String(value)}</span>;
  }
}

/**
 * 字段值编辑器：文本/数字/日期/链接直接内联输入，选项与成员弹出选择列表，勾选即点即改。
 * onChange 收到 null 表示清空。
 */
export function FieldInput({
  field,
  value,
  onChange,
  placeholder,
}: {
  field: CustomField;
  value: CustomFieldValue | undefined;
  onChange: (v: CustomFieldValue) => void;
  placeholder?: string;
}) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const empty = placeholder ?? `设置${field.name}`;

  if (field.kind === "checkbox") {
    return (
      <label className="flex h-6 cursor-pointer items-center gap-2 px-1 text-xs text-zinc-600">
        <input
          type="checkbox"
          checked={value === true}
          onChange={(e) => onChange(e.target.checked ? true : null)}
          className="accent-accent"
        />
        {value === true ? "是" : "否"}
      </label>
    );
  }

  if (field.kind === "select" || field.kind === "multi_select" || field.kind === "member") {
    return (
      <>
        <button
          type="button"
          onClick={(e) => setAnchor(e.currentTarget)}
          className="flex min-h-6 w-full flex-wrap items-center gap-1 rounded-md px-1 text-left text-xs hover:bg-zinc-100"
        >
          <FieldValueView field={field} value={value} placeholder={empty} />
        </button>
        {anchor && (
          <Popover anchor={anchor} onClose={() => setAnchor(null)}>
            <ChoiceList
              field={field}
              value={value}
              onChange={(v) => {
                onChange(v);
                if (field.kind !== "multi_select") setAnchor(null);
              }}
            />
          </Popover>
        )}
      </>
    );
  }

  return <InlineInput field={field} value={value} onChange={onChange} placeholder={empty} />;
}

function ChoiceList({
  field,
  value,
  onChange,
}: {
  field: CustomField;
  value: CustomFieldValue | undefined;
  onChange: (v: CustomFieldValue) => void;
}) {
  const members = useWorkspace((s) => s.members);
  const clear: CommandItem = {
    id: "__clear",
    label: "清空",
    selected: isEmptyValue(value),
    onSelect: () => onChange(null),
  };
  let items: CommandItem[];
  if (field.kind === "member") {
    items = [
      clear,
      ...members.map((m) => ({
        id: m.id,
        label: m.name,
        keywords: m.email,
        icon: <Avatar name={m.name} size={16} />,
        selected: value === m.id,
        onSelect: () => onChange(m.id),
      })),
    ];
  } else if (field.kind === "multi_select") {
    const cur = Array.isArray(value) ? value : [];
    items = field.options.map((o) => ({
      id: o.id,
      label: o.name,
      icon: <LabelDot color={o.color} />,
      selected: cur.includes(o.id),
      onSelect: () => {
        const next = cur.includes(o.id) ? cur.filter((x) => x !== o.id) : [...cur, o.id];
        onChange(next.length ? next : null);
      },
    }));
  } else {
    items = [
      clear,
      ...field.options.map((o) => ({
        id: o.id,
        label: o.name,
        icon: <LabelDot color={o.color} />,
        selected: value === o.id,
        onSelect: () => onChange(o.id),
      })),
    ];
  }
  return (
    <CommandList
      items={items}
      placeholder={`搜索${field.name}…`}
      footer={
        field.kind === "multi_select" ? (
          <span className="text-zinc-400">可多选，按 Esc 完成</span>
        ) : undefined
      }
    />
  );
}

function InlineInput({
  field,
  value,
  onChange,
  placeholder,
}: {
  field: CustomField;
  value: CustomFieldValue | undefined;
  onChange: (v: CustomFieldValue) => void;
  placeholder: string;
}) {
  const initial = isEmptyValue(value) ? "" : String(value);
  const [draft, setDraft] = useState(initial);
  const [editing, setEditing] = useState(false);
  const commit = () => {
    setEditing(false);
    const t = draft.trim();
    if (t === initial) return;
    if (!t) return onChange(null);
    if (field.kind === "number") {
      const n = Number(t);
      if (!Number.isFinite(n)) {
        setDraft(initial);
        return;
      }
      return onChange(n);
    }
    onChange(t);
  };

  if (!editing && field.kind !== "date") {
    return (
      <button
        type="button"
        onClick={() => {
          setDraft(initial);
          setEditing(true);
        }}
        className="flex min-h-6 w-full items-center rounded-md px-1 text-left text-xs hover:bg-zinc-100"
      >
        <FieldValueView field={field} value={value} placeholder={placeholder} />
      </button>
    );
  }
  return (
    <input
      // 点击后立即进入输入；日期字段直接使用原生日期控件。
      ref={(el) => {
        if (editing) el?.focus();
      }}
      type={field.kind === "date" ? "date" : field.kind === "number" ? "number" : "text"}
      value={field.kind === "date" ? initial : draft}
      placeholder={placeholder}
      onChange={(e) => {
        if (field.kind === "date") onChange(e.target.value || null);
        else setDraft(e.target.value);
      }}
      onBlur={field.kind === "date" ? undefined : commit}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        if (e.key === "Enter") (e.target as HTMLInputElement).blur();
        if (e.key === "Escape") {
          e.stopPropagation();
          setDraft(initial);
          setEditing(false);
        }
      }}
      className={cn(
        "h-6 w-full rounded-md border border-transparent bg-transparent px-1 text-xs text-zinc-700 outline-none hover:bg-zinc-100 focus:border-accent focus:bg-white",
        field.kind === "date" && !initial && "text-zinc-400",
      )}
    />
  );
}
