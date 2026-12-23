import { useEffect, useState } from "react";
export const tabs = ["list", "codex", "status", "settings"] as const;
export type Tab = (typeof tabs)[number];
export const isTab = (name: string): name is Tab =>
  tabs.some((t) => t === name);
function read() {
  const [name, id] = location.hash.slice(2).split("/");
  const panel = history.state?.jmuxPanel as string | undefined;
  if (isTab(name) || name === "new") return { name, id, panel };
  if (["terminal", "session", "dedicated", "codex-task"].includes(name) && id) {
    try {
      const value = decodeURIComponent(id);
      if (value !== "." && value !== ".." && !/[\x00-\x1f]/.test(value))
        return { name, id: value, panel };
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
  function go(path: string, replace = false) {
    if ("#/" + path === location.hash) return;
    history[replace ? "replaceState" : "pushState"](
      { from: !replace },
      "",
      "#/" + path,
    );
    set(read());
  }
  function panel(key: string) {
    history.pushState({ ...history.state, jmuxPanel: key }, "");
    set(read());
  }
  function back() {
    if (route.panel || history.state?.from) history.back();
    else go(route.name === "codex-task" ? "codex" : "list", true);
  }
  return { route, go, back, panel };
}
