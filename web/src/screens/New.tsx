import { Icon } from "../design/kit";
import { useState, useEffect, useRef } from "react";
import { Panel } from "../design/kit";
import type { Translate } from "../app/shell";
import { headers } from "../transport/task";
import { read, type Server } from "../transport/read";
export type Menu = {
  open: (key: string) => void;
  panel?: string;
  back: () => void;
};
export function NewSession({
  t,
  server,
  menu,
  go,
}: {
  t: Translate;
  server: Server;
  menu: Menu;
  go: (path: string, replace?: boolean) => void;
}) {
  const [created, finish] = useState<{id: string; kind: string}>();
  useEffect(() => {
    if (created && !menu.panel)
      go((created.kind === "codex" ? "codex-task/" : "dedicated/") + encodeURIComponent(created.id), true);
  }, [created, menu.panel]);
  const allowed = !!server.capabilities.terminalWrite;
  const [form, edit] = useState({
    cli: "codex",
    cwd: "~",
    name: "",
    permission: "restricted",
    model: "",
    effort: "",
    prompt: "",
  });
  const [models, setModels] = useState<{model: string; efforts: string[]; default?: boolean; defaultEffort?: string}[]>([]);
  const [modelError, setModelError] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    setModels([]); setModelError(false);
    const url = form.cli === "codex" ? "/api/providers/models" : "/api/jmux/claude/models";
    read<{models: {model?: string; value?: string; efforts?: string[]; default?: boolean; defaultEffort?: string}[]}>(url, c.signal)
      .then(r => setModels((r.models || []).flatMap(m => { const model = m.model || m.value; return model ? [{model, efforts: m.efforts || ["low", "medium", "high", "xhigh", "max"], default: m.default, defaultEffort: m.defaultEffort}] : []; })))
      .catch(() => { if (!c.signal.aborted) setModelError(true); });
    return () => c.abort();
  }, [form.cli]);
  const [dirs, show] = useState<string[]>([]),
    [state, set] = useState<"ready" | "busy" | "invalid" | "unknown">("ready");
  const locked = useRef(false),
    [life] = useState(() => new AbortController());
  useEffect(() => () => life.abort(), [life]);
  useEffect(() => {
    show([]);
    if (!allowed || !(form.cwd === "~" || form.cwd.startsWith("~/")) || form.cwd.includes(".."))
      return;
    const c = new AbortController(),
      timer = setTimeout(async () => {
        try {
          const r = await read<{ data: { suggestions: string[] } }>(
            "/api/providers/fs/dir-suggestions?prefix=" +
              encodeURIComponent(form.cwd === "~" ? "" : form.cwd.slice(2)),
            c.signal,
          );
          if (!c.signal.aborted && Array.isArray(r.data.suggestions))
            show(r.data.suggestions);
        } catch {}
      }, 250);
    return () => {
      clearTimeout(timer);
      c.abort();
    };
  }, [form.cwd, allowed]);
  async function create() {
    if (locked.current || !allowed) return;
    locked.current = true;
    set("busy");
    menu.back();
    try {
      const r = await fetch("/api/providers/dedicated", {
        method: "POST",
        signal: AbortSignal.any([life.signal, AbortSignal.timeout(45000)]),
        headers: headers(server),
        redirect: "error",
        body: JSON.stringify({
          ...form,
          fullAccess: form.permission === "full",
          operationId: crypto.randomUUID(),
        }),
      });
      if (r.status === 400 || r.status === 403) {
        locked.current = false;
        set("invalid");
        return;
      }
      if (r.status !== 201) throw Error();
      const { data } = await r.json();
      if (!data?.id) throw Error();
      if (!life.signal.aborted) finish({id:data.id, kind:data.kind || "dedicated"});
    } catch {
      if (!life.signal.aborted) set("unknown");
    }
  }
  const restricted =
    form.permission === "restricted"
      ? t("受限 · Codex 只读 / Claude 计划", "Restricted · read-only / plan")
      : form.permission === "full" ? t("完全访问 · 跳过沙箱与审批", "Full access · bypass sandbox and approvals") : t("CLI 默认权限", "CLI defaults");
  return (
    <main className="p-4">
      {!allowed && (
        <p role="alert">{t("未启用终端控制", "Terminal control disabled")}</p>
      )}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (allowed && !locked.current) {
            set("ready");
            menu.open("create");
          }
        }}
      >
        <fieldset
          className="fields launch"
          disabled={!allowed || state === "busy" || state === "unknown"}
        >
          <div role="group" aria-label={t("提供方", "Provider")}>
            <h2>{t("提供方", "Provider")}</h2>
            <div className="providers">
              {["claude", "codex"].map((cli) => (
                <button
                  key={cli}
                  type="button"
                  aria-pressed={form.cli === cli}
                  onClick={() => edit({ ...form, cli, model: "", effort: "" })}
                >
                  <span className="logo">
                    <Icon name={cli === "claude" ? "terminal" : "code"} />
                  </span>
                  <strong>{cli === "claude" ? "Claude" : "Codex"}</strong>
                  <small>{cli === "claude" ? "Anthropic" : "OpenAI"}</small>
                </button>
              ))}
            </div>
          </div>
          <label>
            {t("名称", "Name")}
            <input
              required
              maxLength={64}
              placeholder="project-01"
              value={form.name}
              onChange={(e) => edit({ ...form, name: e.target.value })}
            />
          </label>
          <label>
            {t("工作目录", "Working directory")}
            <input
              required
              list="dirs"
              placeholder="~/project"
              value={form.cwd}
              onChange={(e) => edit({ ...form, cwd: e.target.value })}
            />
          </label>
          <div className="directory-picker">
            <span>{t("选择目录", "Choose a directory")}</span>
            <button type="button" onClick={() => edit({...form, cwd: form.cwd === "~" ? "~/" : (form.cwd.replace(/\/$/, "").split("/").slice(0,-1).join("/") || "~") + "/"})}>{t("上一级", "Parent")}</button>
            {dirs.map(d => <button type="button" key={d} onClick={() => edit({...form, cwd: "~/" + d + "/"})}>{d.split("/").at(-1)}/</button>)}
          </div>
          <datalist id="dirs">
            {dirs.map((d) => (
              <option key={d} value={"~/" + d} />
            ))}
          </datalist>
          <label>
            {t("初始提示", "Initial prompt")}
            <textarea
              rows={3}
              value={form.prompt}
              onChange={(e) => edit({ ...form, prompt: e.target.value })}
            />
          </label>
          <label>
            {t("模型", "Model")}
            <select value={form.model} onChange={(e) => edit({ ...form, model: e.target.value, effort: "" })}>
              <option value="">{t("CLI 默认", "CLI default")}{models.find(m => m.default) ? ` · ${models.find(m => m.default)?.model}` : ""}</option>
              {models.map(m => <option key={m.model} value={m.model}>{m.model}</option>)}
            </select>
          </label>
          <label>
            {t("思考强度", "Reasoning effort")}
            <select value={form.effort} onChange={(e) => edit({ ...form, effort: e.target.value })}>
              <option value="">{t("默认强度", "Default effort")}</option>
              {(models.find(m => m.model === form.model || (!form.model && m.default))?.efforts || (form.cli === "claude" ? ["low", "medium", "high", "xhigh", "max"] : [])).map(e => <option key={e} value={e}>{e}</option>)}
            </select>
          </label>
          {modelError && <p role="status">{t("模型列表暂不可用，可使用 CLI 默认模型。", "Model list unavailable; CLI default remains available.")}</p>}
          <label>
            {t("权限", "Permissions")}
            <select
              value={form.permission}
              onChange={(e) => edit({ ...form, permission: e.target.value })}
            >
              <option value="restricted">{t("受限", "Restricted")}</option>
              <option value="default">
                {t("CLI 默认权限", "CLI defaults")}
              </option>
              <option value="full">{t("完全访问", "Full access")}</option>
            </select>
          </label>
          <button className="primary">
            {t("创建专用会话", "Create dedicated session")}
          </button>
        </fieldset>
      </form>
      {menu.panel === "create" && (
        <Panel close={menu.back} label={t("确认创建", "Confirm creation")}>
          <div className="fields">
            <h2>
              {form.cli} · {form.name}
            </h2>
            <p>
              {form.cwd} · {restricted} ·{" "}
              {form.model || t("默认模型", "Default model")} · {form.effort || t("默认强度", "Default effort")}
            </p>
            <p>
              {t(
                form.cli === "codex" && form.prompt.trim() ? "会创建 Codex 任务并发送初始提示。" : "会启动独立终端进程；断开不会结束进程。",
                form.cli === "codex" && form.prompt.trim() ? "Creates a Codex task and sends the initial prompt." : "Starts a dedicated terminal process; disconnecting leaves it running.",
              )}
            </p>
            {state === "ready" && (
              <button className="primary" onClick={create}>
                {t("确认创建", "Confirm creation")}
              </button>
            )}

            <button
              onClick={() => {
                if (state === "invalid") set("ready");
                menu.back();
              }}
            >
              {t("返回", "Back")}
            </button>
          </div>
        </Panel>
      )}
      {state === "invalid" && (
        <p role="alert">
          {t(
            "创建被拒绝，请检查名称、主目录下的真实路径和权限。",
            "Rejected. Check name, HOME directory and permissions.",
          )}
        </p>
      )}
      {(state === "busy" || state === "unknown") && (
        <p role="status">
          {state === "busy"
            ? t("创建中", "Creating")
            : t(
                form.cli === "codex" && form.prompt.trim() ? "结果未知，请先查看 Codex 任务列表。" : "结果未知，请先查看终端列表。",
                form.cli === "codex" && form.prompt.trim() ? "Unknown result. Check Codex tasks first." : "Unknown result. Check terminal list first.",
              )}
        </p>
      )}
      {state === "unknown" && (
        <button onClick={() => go(form.cli === "codex" && form.prompt.trim() ? "codex" : "list", true)}>
          {form.cli === "codex" && form.prompt.trim() ? t("查看 Codex 任务列表", "Check Codex tasks") : t("查看终端列表", "Check terminal list")}
        </button>
      )}
    </main>
  );
}
