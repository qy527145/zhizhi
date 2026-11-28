import type { CustomField, CustomFieldInput, FieldOptionInput, FieldScheme } from "@zhizhi/shared";
import { create } from "zustand";
import { api } from "@/lib/api";
import { useIssues } from "./issues";
import { useWorkspace } from "./workspace";

interface FieldsState {
  /** 当前工作区的字段方案；null 表示未加载。 */
  schemes: FieldScheme[] | null;
  slug: string | null;
  load: (slug: string, force?: boolean) => Promise<FieldScheme[]>;
  createScheme: (b: {
    name: string;
    description?: string;
    fields?: CustomFieldInput[];
  }) => Promise<FieldScheme>;
  updateScheme: (
    id: string,
    b: { name?: string; description?: string; field_order?: string[] },
  ) => Promise<void>;
  duplicateScheme: (id: string, name: string) => Promise<FieldScheme>;
  deleteScheme: (id: string) => Promise<void>;
  createField: (schemeId: string, b: CustomFieldInput) => Promise<CustomField>;
  updateField: (
    f: CustomField,
    b: { name?: string; options?: FieldOptionInput[]; required?: boolean; description?: string },
  ) => Promise<void>;
  deleteField: (f: CustomField) => Promise<void>;
}

/** 方案改动后，用到它的项目要刷新字段定义（以及可能被清理过的任务值）。 */
function refreshProjectsUsing(schemeId: string) {
  const projects = useWorkspace.getState().projects.filter((p) => p.field_scheme_id === schemeId);
  for (const p of projects) useIssues.getState().invalidateProject(p.id);
}

function requireSlug(slug: string | null): string {
  if (!slug) throw new Error("当前没有选中的工作区");
  return slug;
}

export const useFields = create<FieldsState>((set, get) => ({
  schemes: null,
  slug: null,
  load: async (slug, force) => {
    const cur = get();
    if (!force && cur.slug === slug && cur.schemes) return cur.schemes;
    if (cur.slug !== slug) set({ schemes: null, slug });
    const schemes = await api.fieldSchemes(slug);
    if (get().slug === slug) set({ schemes });
    return schemes;
  },
  createScheme: async (b) => {
    const s = await api.createFieldScheme(requireSlug(get().slug), b);
    set((st) => ({ schemes: [...(st.schemes ?? []), s] }));
    return s;
  },
  updateScheme: async (id, b) => {
    const s = await api.updateFieldScheme(id, b);
    set((st) => ({ schemes: (st.schemes ?? []).map((x) => (x.id === id ? s : x)) }));
    if (b.field_order) refreshProjectsUsing(id);
  },
  duplicateScheme: async (id, name) => {
    const s = await api.duplicateFieldScheme(id, name);
    set((st) => ({ schemes: [...(st.schemes ?? []), s] }));
    return s;
  },
  deleteScheme: async (id) => {
    await api.deleteFieldScheme(id);
    set((st) => ({ schemes: (st.schemes ?? []).filter((x) => x.id !== id) }));
    // 服务端已把使用它的项目置回「无方案」，本地同步一下。
    const ws = useWorkspace.getState();
    const affected = ws.projects.filter((p) => p.field_scheme_id === id);
    useWorkspace.setState({
      projects: ws.projects.map((p) =>
        p.field_scheme_id === id ? { ...p, field_scheme_id: null } : p,
      ),
    });
    for (const p of affected) useIssues.getState().invalidateProject(p.id);
  },
  createField: async (schemeId, b) => {
    const f = await api.createField(schemeId, b);
    set((st) => ({
      schemes: (st.schemes ?? []).map((s) =>
        s.id === schemeId ? { ...s, fields: [...s.fields, f] } : s,
      ),
    }));
    refreshProjectsUsing(schemeId);
    return f;
  },
  updateField: async (f, b) => {
    const next = await api.updateField(f.id, b);
    set((st) => ({
      schemes: (st.schemes ?? []).map((s) =>
        s.id === f.scheme_id
          ? { ...s, fields: s.fields.map((x) => (x.id === f.id ? next : x)) }
          : s,
      ),
    }));
    refreshProjectsUsing(f.scheme_id);
  },
  deleteField: async (f) => {
    await api.deleteField(f.id);
    set((st) => ({
      schemes: (st.schemes ?? []).map((s) =>
        s.id === f.scheme_id ? { ...s, fields: s.fields.filter((x) => x.id !== f.id) } : s,
      ),
    }));
    refreshProjectsUsing(f.scheme_id);
  },
}));
