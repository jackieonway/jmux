import { useEffect, useState } from "react";
import type { ProjectLaunch } from "../screens/NewDirectory";
export type ProjectTarget = { cwd: string; workspaceId?: string };
export const tabs = ["list", "codex", "status", "profile"] as const;
export type Tab = (typeof tabs)[number];
export const isTab = (name: string): name is Tab =>
  tabs.some((t) => t === name);
function read() {
  const [name, id, mode] = location.hash.slice(2).split("/");
  const panel = history.state?.jmuxPanel as string | undefined;
  if (name === "new" && id === "codex-terminal") {
    const cwd = history.state?.terminalCwd;
    return { name, id, panel, terminalCwd: typeof cwd === "string" ? cwd : "~" };
  }
  if (name === "new" && id === "project") {
    return { name, id, panel, project: history.state?.jmuxProject as ProjectLaunch | undefined };
  }
  if (name === "codex-remote" && id && mode && [id,mode].every(v=>/^[a-zA-Z0-9_-]+$/.test(v))) {
    return {name,id,thread:mode,panel,fromAgent:history.state?.jmuxRemoteChild === true};
  }
  if (name === "new") return {name, id, panel, shortcut: history.state?.project as ProjectTarget | undefined};
  if (isTab(name)) return { name, id, panel };
  if (name === "settings" || name === "archive") return { name, id, panel };
  if (["terminal", "session", "dedicated", "codex-task"].includes(name) && id) {
    try {
      const value = decodeURIComponent(id);
      if (value !== "." && value !== ".." && !/[\x00-\x1f]/.test(value))
        return { name, id: value, panel, terminal: name === "dedicated" && mode === "terminal" };
    } catch {}
  }
  return { name: "list", id: "", panel };
}
export function useNavigation() {
  const [route, set] = useState(read);
  useEffect(() => {
    const sync = () => set(read());
    window.addEventListener("popstate", sync);
    window.addEventListener("hashchange", sync);
    return () => {
      window.removeEventListener("popstate", sync);
      window.removeEventListener("hashchange", sync);
    };
  }, []);
  function go(path: string, replace = false, target?: string | ProjectTarget) {
    if ("#/" + path === location.hash) return;
    // 子会话需要返回同工作区的父会话。项目、新建和 /clear 仍沿用原返回目标。
    const jmuxRemoteChild = !replace && route.name === "codex-remote" &&
      path.startsWith("codex-remote/" + route.id + "/");
    // 从弹层选中目标时替换弹层，返回键直接回到原页面。
    history[replace || route.panel ? "replaceState" : "pushState"](
      { from: !replace || !!history.state?.from, terminalCwd: typeof target === "string" ? target : undefined,
        project: typeof target === "object" ? target : undefined, jmuxRemoteChild },
      "",
      "#/" + path,
    );
    set(read());
  }
  function openProject(project: ProjectLaunch) {
    history.pushState({from:true, jmuxProject:project}, "", "#/new/project");
    set(read());
  }
  function panel(key: string) {
    history.pushState({ ...history.state, jmuxPanel: key }, "");
    set(read());
  }
  function back() {
    if (route.panel || history.state?.from) history.back();
    else if (route.name === "settings" || route.name === "archive") go("profile", true);
    else go(route.name === "codex-task" || route.name === "codex-remote" ? "codex" : "list", true);
  }
  return { route, go, back, panel, openProject };
}
