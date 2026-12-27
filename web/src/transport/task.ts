import { payload, Rejected } from "../features/input";
import type { Server } from "./read";
import { compatible } from "./version";
import type { RemoteBinding } from "./remoteTask";
export type Message = {
  type: string;
  id: string;
  turnId: string;
  text?: string;
  summary?: string[];
  content?: { text: string }[];
  name?: string;
  command?: string | null;
  output?: string | null;
  commandStatus?: string | null;
  exitCode?: number | null;
  changes?: {path: string; kind: unknown; diff?: string}[] | null;
  agentTool?: string; receiverThreadIds?: string[]; agentsStates?: Record<string, {status?: string; message?: string}>; agentThreadId?: string; agentPath?: string; agentKind?: string;
  images?: { kind: string; index: number }[];
};
export type View = {
  remote?: RemoteBinding;
  id: string;
  title?: string;
  cwd?: string;
  attachment: string;
  revision: number;
  messages: Message[];
  nextCursor?: string | null;
  status: string;
  externalRunning?: boolean;
  activeFlags?: string[] | null;
  activeTurnId: string | null;
  lastStoredTurnId: string | null;
  prompts: unknown[];
  asyncQuestion?: unknown;
  interruption: string | null;
  actions: string[];
};
export type Phase = "sync" | "live" | "lost" | "changed";
export const binding = (v: View) =>
  JSON.stringify([
    v.id,
    v.attachment,
    v.activeTurnId,
    v.lastStoredTurnId,
    v.cwd,
    v.externalRunning === true,
  ]);
const endpoint = (id: string) =>
  "/api/jmux/codex-tasks/" + encodeURIComponent(id);
export const taskBase = (view: Pick<View, "id" | "remote">) =>
  view.remote?.base ?? endpoint(view.id);
export const headers = (server: Server) => ({
  "Content-Type": "application/json",
  "X-JMux-Protocol": "2",
  "X-JMux-Assets": server.assetRevision,
  "X-JMux-Boot": server.bootId,
});
export function taskPost(
  server: Server,
  view: Pick<View, "id" | "attachment" | "remote">,
  suffix: string,
  data: object,
  signal?: AbortSignal,
) {
  const init: RequestInit = {
    method: "POST",
    headers: { ...headers(server), ...(view.remote ? { "X-JMux-View": view.attachment } : {}) },
    signal,
    cache: "no-store",
    redirect: "error",
    body: payload({...data, attachment: view.attachment, revision: view.remote?.revision, operationId: crypto.randomUUID()}),
  };
  return view.remote ? view.remote.write(suffix, init) : fetch(endpoint(view.id) + suffix, init);
}
export async function mutate(
  server: Server,
  v: View,
  stop: boolean,
  text: string,
  signal: AbortSignal,
  extra: object = {},
) {
  const response = await taskPost(server, v, stop ? "/interrupt" : "/messages", {
    expectedTurnId: v.activeTurnId,
    ...(stop ? {} : { ...extra, text, lastStoredTurnId: v.lastStoredTurnId }),
  }, signal);
  if (!v.remote && response.status === 401) window.dispatchEvent(new Event("jmux:revoked"));
  if (response.status === 409 && (await response.json()).code === "MODEL_UNAVAILABLE")
    throw new Rejected("MODEL_UNAVAILABLE");
  if ([400, 413, 422].includes(response.status)) throw new Rejected();
  if (response.status !== 204) throw Error();
}
// 每次重连取得新视图。只有本代的 HTTP 快照和 WS 确认一致时才开放写入。
export function follow(
  server: Server,
  id: string,
  // null 表示服务器已拒绝该目标，旧内容必须一并清空。
  publish: (phase: Phase, view?: View | null) => void,
) {
  let disposed = false,
    attempt = 0,
    timer: number | undefined,
    close = () => {};
  function start() {
    close();
    if (disposed || document.hidden) return;
    const c = new AbortController();
    const { signal } = c;
    let ws: WebSocket | undefined,
      view: View | undefined,
      revision = 0,
      subscribed = false,
      hello = false,
      pending = false;
    let syncTimer: number | undefined;
    let request = 0;
    const timeout = window.setTimeout(restart, 10000);
    publish("sync");
    close = () => {
      clearTimeout(timer);
      clearTimeout(timeout);
      clearTimeout(syncTimer);
      if (signal.aborted) return;
      c.abort();
      ws?.close();
      if (view)
        void fetch(endpoint(id) + "/release", {
          method: "POST",
          redirect: "error",
          keepalive: true,
          headers: headers(server),
          body: JSON.stringify({ attachment: view.attachment }),
        }).catch(() => {});
    };
    function restart() {
      if (signal.aborted) return;
      close();
      publish("lost");
      timer = window.setTimeout(start, Math.min(8000, 500 * 2 ** attempt++));
    }
    async function snapshot(reader = signal) {
      const res = await fetch(endpoint(id), {
        signal: reader,
        cache: "no-store",
        redirect: "error",
        headers: view ? { "X-JMux-View": view.attachment } : {},
      });
      if (res.status === 401 && !signal.aborted)
        window.dispatchEvent(new Event("jmux:revoked"));
      if ([400, 403, 404].includes(res.status) && !signal.aborted) {
        close();
        publish("changed", null);
        throw Error();
      }
      if (!res.ok) throw Error();
      const v: View = await res.json();
      signal.throwIfAborted();
      if (
        v.id !== id ||
        !v.attachment ||
        (view && v.attachment !== view.attachment) ||
        !Number.isSafeInteger(v.revision) ||
        !Array.isArray(v.messages) ||
        !Array.isArray(v.actions) ||
        !Array.isArray(v.prompts) ||
        !(v.activeTurnId === null || typeof v.activeTurnId === "string") ||
        !(v.lastStoredTurnId === null || typeof v.lastStoredTurnId === "string")
      )
        throw Error();
      return { ...v, remote: undefined };
    }
    function confirmed(v: View) {
      pending = false;
      view = v;
      publish("live", v);
      // 外部实例完成时没有本地订阅事件，仅在本代只读视图中补读。
      if (v.externalRunning) syncTimer = window.setTimeout(() => {
        if (!signal.aborted && !document.hidden) sync(true);
      }, 5000);
    }
    function sync(quiet = false) {
      pending = true;
      const token = ++request;
      if (!quiet) publish("sync", view);
      clearTimeout(syncTimer);
      async function refresh() {
        try {
          const v = await snapshot(quiet ? AbortSignal.any([signal, AbortSignal.timeout(15000)]) : signal);
          if (signal.aborted || !pending || token !== request) return;
          if (v.revision !== revision) {
            restart();
            return;
          }
          confirmed(v);
        } catch {
          if (token === request) restart();
        }
      }
      if (quiet) void refresh();
      else syncTimer = window.setTimeout(refresh, 110);
    }
    snapshot()
      .then((v) => {
        if (signal.aborted) return;
        view = v;
        revision = v.revision;
        // 订阅的是 JMux 的视图事件，不会唤醒已保存的线程。发送后沿用该订阅接收新轮次。
        publish("sync", v);
        const socket = new WebSocket("/ws");
        ws = socket;
        socket.onclose = restart;
        socket.onmessage = (event) => {
          if (signal.aborted || !view) return;
          try {
            const m = JSON.parse(event.data);
            if (m.type === "server_hello") {
              if (
                hello ||
                m.bootId !== server.bootId ||
                m.protocolVersion !== 2 ||
                !compatible(server)
              ) {
                close();
                publish("changed");
                return;
              }
              hello = true;
              socket.send(
                JSON.stringify({
                  type: "task.subscribe",
                  protocolVersion: 1,
                  threadId: id,
                  attachment: view.attachment,
                  revision,
                }),
              );
              return;
            }
            if (!m.kind?.startsWith("task.")) return;
            if (
              !hello ||
              m.threadId !== id ||
              !Number.isSafeInteger(m.revision) ||
              ["task.invalidated", "task.resync_required"].includes(m.kind)
            )
              return restart();
            if (!subscribed) {
              if (m.kind !== "task.snapshot" || m.revision !== revision)
                return restart();
              clearTimeout(timeout);
              attempt = 0;
              subscribed = true;
              confirmed(view);
              return;
            }
            if (m.revision <= revision) return;
            if (m.revision !== revision + 1) return restart();
            revision = m.revision;
            if (m.kind === "task.message.delta" || m.kind === "task.summary.delta") {
              if (typeof m.delta !== "string" || !m.turnId || !m.itemId)
                return restart();
              const messages = [...view.messages];
              const i = messages.findIndex(
                (row) => row.turnId === m.turnId && row.id === m.itemId,
              );
              const index = i < 0 ? messages.length : i;
              const ids = { id: m.itemId, turnId: m.turnId };
              if (m.kind === "task.summary.delta") {
                const part = m.summaryIndex;
                if (!Number.isInteger(part) || part < 0 || part >= 64) return restart();
                const summary = [...(messages[i]?.summary ?? [])];
                summary[part] = ((summary[part] || "") + m.delta).slice(0, 32768);
                messages[index] = { ...ids, type: "reasoning", summary };
              } else {
                messages[index] = {
                  ...ids,
                  type: "agentMessage",
                  text: (messages[i]?.text || "") + m.delta,
                };
              }
              view = { ...view, messages, revision };
              if (m.turnId !== view.activeTurnId && !pending) sync();
              else publish(pending ? "sync" : "live", view);
            } else sync();
          } catch {
            restart();
          }
        };
      })
      .catch(restart);
  }
  function visibility() {
    if (document.hidden) {
      close();
      publish("lost");
    } else start();
  }
  document.addEventListener("visibilitychange", visibility);
  start();
  return () => {
    disposed = true;
    document.removeEventListener("visibilitychange", visibility);
    close();
  };
}
