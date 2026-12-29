import { useEffect, useRef, useState } from "react";
import { read } from "../transport/read";
import { status, type Row } from "./filter";
export type DesktopProject = { id: string; name: string; root?: string; roots?: string[]; order?: number | null };
export type Task = Row & {
  desktopProject?: DesktopProject;
  cwd?: string;
  externalRunning?: boolean;
  goalStatus?: string;
  activeFlags?: string[] | null;
  projectId?: string;
  archiveRevision?: string;
  updatedAt?: number;
  parentThreadId?: string;
  agentNickname?: string;
  agentRole?: string;
};
type Page = { tasks: Task[]; nextCursor?: string | null };
// 仅活动源传入 watch。历史和归档只在首次加载、显式刷新或写操作后读取。
export function useSource(path: string | null, watch?: boolean) {
  const [rows, save] = useState<Task[]>([]),
    [failed, error] = useState(false),
    [busy, setBusy] = useState(true);
  const request = useRef<AbortController | null>(null);
  const loaded = useRef(false);
  async function load(quiet = false) {
    if (!path || watch === false || (watch && document.hidden)) return;
    if (quiet && request.current) return;
    request.current?.abort();
    const controller = new AbortController();
    request.current = controller;
    if (!quiet || !loaded.current) setBusy(true);
    const seen = new Set<string>();
    const tasks: Task[] = [];
    let after: string | undefined;
    try {
      // 两个来源各自走完游标。首屏先展示，后续批量合并，避免每页重排项目。
      for (;;) {
        const page: Page = await read<Page>(
          path + (after ? (path.includes("?") ? "&" : "?") + new URLSearchParams({ cursor: after }) : ""),
          AbortSignal.any([controller.signal, AbortSignal.timeout(20000)]),
        );
        if (controller.signal.aborted) return;
        if (
          !Array.isArray(page.tasks) ||
          page.tasks.some((r) => !r || typeof r.id !== "string" || !r.id)
        ) throw Error();
        tasks.push(...page.tasks);
        if (!page.nextCursor) break;
        if (typeof page.nextCursor !== "string" || seen.has(page.nextCursor)) throw Error();
        if (!after && !loaded.current) save(tasks.slice());
        seen.add(page.nextCursor);
        after = page.nextCursor;
      }
      save(tasks);
      error(false);
    } catch {
      if (!controller.signal.aborted) {
        // 授权范围可能已缩小，首屏失败时不能继续展示上次的项目。
        save(tasks);
        error(true);
      }
    } finally {
      if (request.current === controller) {
        request.current = null;
        loaded.current = true;
        setBusy(false);
      }
    }
  }
  useEffect(() => {
    function cancel() {
      request.current?.abort();
      request.current = null;
    }
    if (!path) {
      loaded.current = false;
      save([]);
      error(false);
      setBusy(false);
      return;
    }
    if (watch === undefined) {
      void load();
      return cancel;
    }
    if (!watch) return;
    let timer: number | undefined;
    function visibility() {
      clearInterval(timer);
      if (document.hidden) {
        cancel();
        return;
      }
      void load(true);
      timer = window.setInterval(() => void load(true), 5000);
    }
    visibility();
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("pageshow", visibility);
    return () => {
      cancel();
      clearInterval(timer);
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("pageshow", visibility);
    };
  }, [path, watch]);
  return { rows, failed, busy, load: () => load() };
}
const priority = { wait: 0, run: 1, ready: 2, error: 3, unknown: 4 };
function projectKey(path: string) {
  // 只合并盘符和分隔符的等价写法，不折叠启用了大小写敏感的子目录。
  return /^[a-z]:[\\/]/i.test(path)
    ? path[0].toUpperCase() + path.slice(1).replaceAll("\\", "/").replace(/\/+$/, "")
    : path;
}
export function mergeTasks(
  active: Task[],
  saved: Task[],
  activity?: "complete" | "unavailable",
) {
  const catalog = new Map(saved.map((row) => [row.id, row]));
  const live = new Map(active.map((row) => [row.id, row]));
  return [...new Set([...live.keys(), ...catalog.keys()])]
    .map((id) => {
      const a = live.get(id),
        b = catalog.get(id),
        row = (a ?? b)!;
      const externalRunning = a?.externalRunning === true;
      const waiting = row.status === "active" && row.activeFlags?.some(
        flag => flag === "waitingOnApproval" || flag === "waitingOnUserInput",
      );
      let state = externalRunning ? "active" : waiting ? "waiting" : row.status;
      // Windows 的活动源包含外部运行证据。旧目录中的 active 不能让已结束的任务再次变成运行中。
      if (!a && activity === "unavailable") state = undefined;
      else if (!a && activity === "complete" && ["run", "wait"].includes(status(state)))
        state = "notLoaded";
      const goalStatus = activity ? a?.goalStatus : undefined;
      const goalOnly = goalStatus === "active" && status(state) === "ready";
      const desktopProject = a?.desktopProject ?? b?.desktopProject;
      const projectId = desktopProject ? "desktop:" + desktopProject.id : projectKey(a?.projectId || b?.projectId || a?.cwd || b?.cwd || "");
      return {
        ...row,
        externalRunning,
        goalStatus,
        goalOnly,
        status: goalOnly ? "active" : state,
        title: row.title || b?.title,
        projectId,
        desktopProject,
        projectPath: row.cwd || b?.cwd,

        alias: desktopProject?.name ?? projectId,
        stored: !a || externalRunning || row.status === "notLoaded",
        updatedAt: row.updatedAt ?? b?.updatedAt,
      };
    })
    .sort(
      (a, b) =>
        priority[status(a.status)] - priority[status(b.status)] ||
        (b.updatedAt ?? -Infinity) - (a.updatedAt ?? -Infinity) ||
        0,
    );
}
