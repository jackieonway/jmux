import { Rejected } from "../features/input";
import type { Server } from "./read";
import { headers, type Phase, type View } from "./task";
import { compatible } from "./version";

// 仅由本次接入生成，不采信响应提供的 URL、主机、命令执行器或平台能力。
export type RemoteBinding = {
  base: string;
  revision: number;
  headers: ReturnType<typeof headers>;
  write: (suffix: string, init: RequestInit) => Promise<Response>;
  open: (thread: string) => void;
};

export function followRemote(
  server: Server,
  workspace: string,
  id: string,
  go: (path: string) => void,
  publish: (phase: Phase, view?: View | null) => void,
) {
  const route = "codex-remote/" + encodeURIComponent(workspace) + "/";
  const base = "/api/jmux/" + route + encodeURIComponent(id);
  const auth = headers(server);
  let disposed = false;
  let denied = false;
  let generation = 0;
  let timer: number | undefined;
  let attachment: string | undefined;
  let latest = -1;
  let historyVersion: string | undefined;
  let refreshing: Promise<void> | undefined;
  let writing = false;
  let ready = false;

  function control(action: "attach" | "refresh" | "release", target?: string) {
    return fetch(base + "/control", {
      method: "POST", headers: auth, cache: "no-store", redirect: "error",
      body: JSON.stringify({
        action, operationId: crypto.randomUUID(), attachment: target,
        paged: action === "release" ? undefined : true,
        historyVersion: action === "refresh" ? historyVersion : undefined,
      }),
      keepalive: action === "release", signal: AbortSignal.timeout(25000),
    });
  }
  function release(target: string) {
    void control("release", target).catch(() => {});
  }
  function close() {
    generation++;
    clearTimeout(timer);
    ready = false;
    refreshing = undefined;
    latest = -1;
    historyVersion = undefined;
    if (attachment) release(attachment);
    attachment = undefined;
  }
  const active = (epoch: number) => !disposed && !denied && epoch === generation && !document.hidden;
  function invalidate(status: number) {
    denied = true;
    close();
    publish("changed", null);
    if (status === 401) window.dispatchEvent(new Event("jmux:revoked"));
  }

  // 轮询与操作共享一条顺序。操作只发送一次，结果不明时只读回快照。
  async function write(epoch: number, revision: number, suffix: string, init: RequestInit) {
    if (!active(epoch) || writing || !ready) throw new Rejected();
    writing = true;
    clearTimeout(timer);
    try {
      await refreshing;
      if (!active(epoch) || !ready || revision !== latest || init.signal?.aborted) throw new Rejected();
      const timeout = AbortSignal.timeout(45000);
      const response = await fetch(base + suffix, {
        ...init, signal: init.signal ? AbortSignal.any([init.signal, timeout]) : timeout,
      });
      if (!active(epoch)) throw Error();
      if ([401,403,404].includes(response.status)) invalidate(response.status);
      return response;
    } finally {
      writing = false;
      if (active(generation) && !refreshing) poll();
    }
  }

  async function sync(epoch: number) {
    const target = attachment;
    try {
      const res = await control(target ? "refresh" : "attach", target);
      // App Server 重启会清除旧接入。仅在刷新失效时重新接入原工作区、原线程。
      if (target && res.status === 409 && (await res.json().catch(() => null))?.code === "CODEX_STALE") {
        if (!active(epoch)) return;
        close();
        publish("lost", null);
        timer = window.setTimeout(poll, 1500);
        return;
      }
      if ([400,401,403,404,409,410].includes(res.status)) {
        if (active(epoch)) invalidate(res.status);
        return;
      }
      if (!res.ok) throw Error();
      const data = await res.json();
      const v: View = data.view;
      const token = v?.attachment ?? data.attachment;
      const validToken = typeof token === "string" && !!token;
      if (!active(epoch)) {
        // 离开或切换后才返回的 attach 也须释放，不能污染下一次接入。
        if (!target && validToken) release(token);
        return;
      }
      if (!target && validToken) attachment = token;
      if (data.unchanged === true) {
        // 一次读取失败不会丢弃已确认的视图。仅同一接入和版本可恢复可写状态。
        if (!target || latest < 0 || data.attachment !== target ||
            !historyVersion || data.historyVersion !== historyVersion || v !== undefined) {
          invalidate(0);
          return;
        }
        ready = true;
        publish("live");
        return;
      }
      if (!v || v.id !== id || !validToken || v.attachment !== attachment ||
          (data.attachment !== undefined && data.attachment !== attachment) ||
          (data.historyVersion !== undefined && (typeof data.historyVersion !== "string" || !data.historyVersion)) ||
          (v.nextCursor != null && typeof v.nextCursor !== "string") ||
          !Number.isSafeInteger(v.revision) || v.revision < 0 || v.revision < latest ||
          !Array.isArray(v.messages) || !Array.isArray(v.prompts) || !Array.isArray(v.actions) ||
          typeof v.status !== "string" ||
          !(v.activeTurnId === null || typeof v.activeTurnId === "string") ||
          !(v.lastStoredTurnId === null || typeof v.lastStoredTurnId === "string")) {
        invalidate(0);
        return;
      }
      latest = v.revision;
      historyVersion = data.historyVersion;
      ready = true;
      const remote: RemoteBinding = {
        base, revision: v.revision, headers: auth,
        write: (suffix, init) => write(epoch, v.revision, suffix, init),
        open: thread => {
          if (!active(epoch) || !/^[a-zA-Z0-9_-]+$/.test(thread)) throw Error();
          go(route + encodeURIComponent(thread));
        },
      };
      publish("live", {
        id, remote, title:v.title, cwd:v.cwd, attachment:v.attachment, revision:v.revision,
        messages:v.messages, nextCursor:v.nextCursor, status:v.status, externalRunning:v.externalRunning,
        activeFlags:v.activeFlags, activeTurnId:v.activeTurnId, lastStoredTurnId:v.lastStoredTurnId,
        prompts:v.prompts, asyncQuestion:v.asyncQuestion, interruption:v.interruption, actions:v.actions,
      });
    } catch {
      if (!active(epoch)) return;
      ready = false;
      publish("lost");
    }
  }
  function poll() {
    const epoch = generation;
    if (!active(epoch) || writing || refreshing) return;
    refreshing = sync(epoch).finally(() => {
      if (epoch !== generation) return;
      refreshing = undefined;
      if (active(epoch) && !writing) timer = window.setTimeout(poll, 1500);
    });
  }
  function visibility() {
    if (disposed || denied) return;
    if (document.hidden) {
      close();
      publish("lost");
    } else {
      publish("sync");
      poll();
    }
  }
  if (!compatible(server)) {
    invalidate(0);
    return () => {};
  }
  function online() {
    if (!active(generation)) return;
    clearTimeout(timer);
    poll();
  }
  window.addEventListener("online", online);
  document.addEventListener("visibilitychange", visibility);
  visibility();
  return () => {
    disposed = true;
    window.removeEventListener("online", online);
    document.removeEventListener("visibilitychange", visibility);
    close();
  };
}
