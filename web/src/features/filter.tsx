import { useState } from "react";
import { Icon, type Status } from "../design/kit";
import type { Translate } from "../app/shell";
export type Row = {
  id: string;
  title?: string;
  status?: string;
  provider?: string;
  projectPath?: string;
  branch?: string;
  alias?: string;
};
export function status(value?: string): Status {
  switch (value) {
    case "WAIT":
    case "waiting":
      return "wait";
    case "RUN":
    case "active":
    case "running":
    case "inProgress":
      return "run";
    case "READY":
    case "notLoaded":
    case "idle":
    case "completed":
    case "ready":
      return "ready";
    case "ERROR":
    case "systemError":
    case "error":
    case "failed":
      return "error";
    default:
      return "unknown";
  }
}
export const label = (t: Translate) => ({
  wait: t("等待输入", "Waiting"),
  run: t("运行中", "Running"),
  ready: t("就绪", "Ready"),
  error: t("异常", "Error"),
  unknown: t("未知", "Unknown"),
});
export function useFilter<T extends Row>(
  rows: T[],
  t: Translate,
  task = false,
  archive = false,
) {
  const [query, setQuery] = useState(""),
    [filter, set] = useState("all");
  const q = query.trim().toLowerCase();
  const matches = (row: Row) =>
    [
      row.title,
      row.id,
      row.provider,
      row.alias,
      row.projectPath,
      row.branch,
    ].some((v) => v?.toLowerCase().includes(q));
  const matched = rows.filter(matches);
  const names = { all: t("全部", "All"), ...label(t) };
  const keys: (keyof typeof names)[] = ["all", "wait", "run", "ready"];
  if (task) {
    for (const key of ["error", "unknown"] as const) {
      if (filter === key || matched.some((row) => status(row.status) === key)) keys.push(key);
    }
  }
  const controls = (
    <div className="filters">
      <label>
        <Icon name="search" size={18} />
        <input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={
            task
              ? t("搜索任务、项目或目录", "Search tasks and projects")
              : t("搜索项目或路径", "Search projects or paths")
          }
        />
      </label>
      {archive ? <p className="archive-summary">{t(`归档会话 · ${matched.length} 条`, `Archived · ${matched.length}`)}</p> : <div
        className="chips"
        aria-label={task ? t("任务状态统计", "Task counts") : t("仅统计已加载项", "Loaded results only")}
      >
        {keys.map((key) => (
          <button
            key={key}
            aria-pressed={key === filter}
            onClick={() => set(key)}
          >
            <span>
              {names[key]}{" "}
              {key === "all"
                ? matched.length
                : matched.filter((r) => status(r.status) === key).length}
            </span>
          </button>
        ))}
      </div>}
    </div>
  );
  return {
    controls,
    includeProject: (row: Row) => filter === "all" && matches(row),
    visible: matched.filter(
      (r) => archive || filter === "all" || status(r.status) === filter,
    ),
  };
}
