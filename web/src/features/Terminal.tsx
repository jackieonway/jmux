import type { Menu } from "../screens/New";
import { Panel } from "../design/kit";
import { useEffect, useState, useRef } from "react";
import type { Mirror } from "../screens/Session";
import type { Translate } from "../app/shell";
import type { Server } from "../transport/read";
export type TerminalProblem = "busy" | "gone" | "exited" | "unavailable";

export function terminalProblem(code: unknown): TerminalProblem | undefined {
  switch (code) {
    case "SESSION_BUSY": return "busy";
    case "SESSION_GONE": return "gone";
    case "SESSION_EXITED": return "exited";
    case "SESSION_BUSY_OR_GONE": // 旧版无法确定是占用还是进程退出。
    case "SESSION_UNAVAILABLE": return "unavailable";
  }
}

export function problemText(problem: TerminalProblem, t: Translate) {
  switch (problem) {
    case "busy": return t("终端正被其他页面占用，请先断开原连接。", "Terminal in use. Disconnect the other client first.");
    case "gone": return t("终端已结束或不存在，请返回列表刷新。", "Terminal ended or unavailable. Refresh the list.");
    case "exited": return t("终端进程已退出，请返回列表。", "Terminal process exited. Return to the list.");
    case "unavailable": return t("连接失败，请在列表确认终端状态后重试。", "Connection failed. Check the terminal list and retry.");
  }
}

interface Emulator {
  cols: number;
  rows: number;
  options: { disableStdin: boolean };
  open(el: HTMLElement): void;
  write(bytes: Uint8Array | string, callback?: () => void): void;
  buffer: { active: { baseY: number; getLine(i: number): {translateToString(trimRight?: boolean): string} | undefined } };
  resize(cols: number, rows: number): void;
  refresh(start: number, end: number): void;
  onData(fn: (s: string) => void): void;
  getSelection(): string;
  selectAll(): void;
  clearSelection(): void;
  focus(): void;
  dispose(): void;
}
type Constructor = new (opts: object) => Emulator;
let library: Promise<Constructor> | undefined;
export function loadTerminal() {
  return (library ??= new Promise<Constructor>((resolve, reject) => {
    const script = document.createElement("script");
    script.src = "/vendor/xterm.js";
    script.onload = () =>
      resolve(
        (window as unknown as Window & { Terminal: Constructor }).Terminal,
      );
    script.onerror = () => {
      library = undefined;
      reject(Error());
    };
    document.head.append(script);
  }));
}
const keys = {
  Esc: "\x1b",
  Tab: "\t",
  "Ctrl+C": "\x03",
  "←": "\x1b[D",
  "↑": "\x1b[A",
  "↓": "\x1b[B",
  "→": "\x1b[C",
};
type Props = { autoConnect?: boolean; t: Translate; menu?: Menu } & (
  | { mirror: Mirror; id?: never; server: Server }
  | { mirror?: never; id: string; server: Server }
);
export function TerminalPane({ mirror, id, server, t, menu, autoConnect }: Props) {
  const [title, rename] = useState(""),
    [notice, report] = useState("");
  const pending = useRef(false);
  const host = useRef<HTMLDivElement>(null),
    controls = useRef<
      | {
          term: Emulator;
          send: (data: string) => void;
          fit: () => void;
          manage: (action: string, title: string) => void;
        }
      | undefined
    >(undefined);
  const [attempt, start] = useState(mirror || autoConnect ? 1 : 0),
    [status, set] = useState<"idle" | "connecting" | "ready" | "lost" | TerminalProblem>("idle"),
    [copied, notify] = useState<boolean>();
  const target = JSON.stringify(
    mirror?.source === "windows"
      ? {mode:"mirror",shellProtocolVersion:1,sessionId:mirror.id,generation:mirror.generation,
          bootId:server.bootId,assetRevision:server.assetRevision}
      : mirror ? {
          mode: "typed-attach",
          shellProtocolVersion: 1,
          tmux: mirror.tmux,
          generation: mirror.generation,
        }
      : {
          mode: "dedicated",
          shellProtocolVersion: 2,
          bootId: server.bootId,
          assetRevision: server.assetRevision,
          sessionId: id,
        },
  );
  const allowed = !!mirror || !!server?.capabilities.terminalWrite;
  useEffect(() => {
    if (!allowed || !attempt) return;
    const el = host.current!,
      life = new AbortController(),
      { signal } = life;
    pending.current = false;
    report("");
    set("connecting");
    notify(undefined);
    let ws: WebSocket | undefined,
      term: Emulator | undefined,
      ready = false;
    const end = () => {
      if (signal.aborted) return;
      if (pending.current) report("check");
      life.abort();
      ready = false;
      controls.current = undefined;
      ws?.close();
      term?.dispose();
      el.replaceChildren();
      el.closest<HTMLElement>(".detail")?.style.removeProperty("max-height");
      set("lost");
    };
    const timeout = setTimeout(end, 10000);
    signal.addEventListener("abort", () => clearTimeout(timeout));
    window.addEventListener("pagehide", end, { signal });
    loadTerminal()
      .then((Term) => {
        if (signal.aborted) return;
        const x = (term = new Term({
          disableStdin: true,
          convertEol: !!mirror,
          fontSize: 13,
          scrollback: mirror ? 0 : 1500,
          theme: {
            background: "#07121e",
            foreground: "#e6fffb",
            cursor: "#57f1db",
          },
        }));
        x.open(el);
        const socket = (ws = new WebSocket(
          new URL("/shell", location.href.replace(/^http/, "ws")),
        ));
        socket.binaryType = "arraybuffer";
        const active = () =>
          ready && !signal.aborted && socket.readyState === WebSocket.OPEN;
        function send(data: string) {
          if (!id || !active()) return;
          if (
            socket.bufferedAmount > 131072 ||
            new TextEncoder().encode(data).length > 16384
          )
            return end();
          socket.send(JSON.stringify({ type: "input", data }));
        }
        if (id) x.onData(send);
        let snapshot = "";
        const draw = () => x.write("\x1b[2J\x1b[H" + snapshot);
        function fit() {
          if (signal.aborted) return;
          const box = el
            .querySelector(".xterm-screen")
            ?.getBoundingClientRect();
          if (
            !box?.width ||
            !box.height ||
            !el.clientWidth ||
            !el.clientHeight ||
            !active()
          )
            return;
          const cols = Math.max(
              10,
              Math.min(
                500,
                Math.floor(((el.clientWidth - 16) * x.cols) / box.width),
              ),
            ),
            rows = Math.max(
              3,
              Math.min(
                200,
                Math.floor((el.clientHeight * x.rows) / box.height),
              ),
            );
          if (cols === x.cols && rows === x.rows && controls.current) return;
          x.resize(cols, rows);
          if (id) socket.send(JSON.stringify({ type: "resize", cols, rows }));
          else draw();
        }
        const observer = new ResizeObserver(fit);
        observer.observe(el);
        signal.addEventListener("abort", () => observer.disconnect());
        window.visualViewport?.addEventListener("resize", fit, { signal });
        socket.onopen = () => {
          if (!signal.aborted)
            socket.send(
              JSON.stringify({ type: "init", ...JSON.parse(target) }),
            );
        };
        socket.onclose = end;
        socket.onerror = end;
        socket.onmessage = (e) => {
          if (signal.aborted) return;
          if (e.data instanceof ArrayBuffer) {
            if (id && active()) x.write(new Uint8Array(e.data));
            else end();
            return;
          }
          try {
            const m = JSON.parse(e.data);
            if (id && m.type === "error") {
              const problem = terminalProblem(m.code);
              end();
              if (problem) set(problem);
              return;
            }
            if (
              !ready &&
              m.type === "ready" &&
              (id ? m.sessionId === id : m.shellProtocolVersion === 1 &&
                (mirror?.source !== "windows" || m.sessionId === mirror.id))
            ) {
              clearTimeout(timeout);
              ready = true;
              fit();
              controls.current = {
                term: x,
                send,
                fit,
                manage(type, title) {
                  if (
                    !id ||
                    !active() ||
                    pending.current ||
                    !["rename", "close"].includes(type)
                  )
                    return;
                  pending.current = true;
                  report("pending");
                  socket.send(JSON.stringify({ type, title, sessionId: id }));
                },
              };
              if (id) {
                x.options.disableStdin = false;
                x.focus();
              }
              set("ready");
            } else if (
              id &&
              active() &&
              pending.current &&
              m.type === "rename"
            ) {
              pending.current = false;
              report(m.ok ? "ok" : "failed");
            } else if (
              mirror &&
              ready &&
              m.type === "output" &&
              typeof m.data === "string"
            ) {
              snapshot = m.data;
              draw();
            } else end();
          } catch {
            end();
          }
        };
      })
      .catch(end);
    return end;
  }, [attempt, target, allowed, id, !!mirror]);
  async function copy() {
    const x = controls.current?.term;
    if (!x) return;
    const all = !x.getSelection();
    if (all) x.selectAll();
    const text = x.getSelection();
    if (all) x.clearSelection();
    try {
      await navigator.clipboard.writeText(text);
      notify(true);
    } catch {
      notify(false);
    }
  }
  function connectionLabel() {
    switch (status) {
      case "ready": return t("已连接", "Connected");
      case "connecting": return t("连接中", "Connecting");
      case "busy":
      case "gone":
      case "exited":
      case "unavailable": return problemText(status, t);
      case "lost": return attempt && id
        ? t("已断开，请在列表检查终端是否仍在运行", "Disconnected. Check the terminal list.")
        : t("已断开", "Disconnected");
      default: return t("未连接", "Offline");
    }
  }
  const live = status === "ready";
  return (
    <main className="terminal-pane">
      {id && (
        <small>
          {t("专用 · 独占", "Dedicated · exclusive")} · {id}
        </small>
      )}
      <div role="status">
        <span>{allowed ? connectionLabel() : t("未启用终端控制", "Terminal control disabled")}</span>
        {allowed && status !== "gone" && status !== "exited" &&
          (live || status === "connecting" ? (
            <button onClick={() => start(0)}>{t("断开", "Disconnect")}</button>
          ) : (
            <button onClick={() => start((n) => n + 1)}>
              {t("连接", "Connect")}
            </button>
          ))}
        {live && (
          <>
            <button onClick={copy}>
              {copied === undefined
                ? t("复制", "Copy")
                : copied
                  ? t("已复制", "Copied")
                  : t("复制失败", "Failed")}
            </button>
            <button onClick={() => controls.current?.fit()}>
              {t("适配", "Fit")}
            </button>
          </>
        )}
      </div>
      {notice && (
        <small role="status">
          {notice === "ok"
            ? t("别名已更新", "Renamed")
            : notice === "failed"
              ? t("改名失败", "Rename failed")
              : notice === "pending"
                ? t("处理中", "Pending")
                : t(
                    "连接已关闭，请在列表核对结果",
                    "Disconnected. Check the list for the result.",
                  )}
        </small>
      )}
      {menu && id && (menu.panel === "rename" || menu.panel === "close") && (
        <Panel
          label={t("管理专用实例", "Manage dedicated session")}
          close={menu.back}
        >
          <div className="fields">
            <h2>{t("专用实例", "Dedicated session")}</h2>
            <p>{id}</p>
            {!live ? (
              <p role="alert">{t("已失去控制权", "Control lost")}</p>
            ) : menu.panel === "close" ? (
              <p role="alert">
                {t(
                  "仅结束此实例。未保存内容将丢失，操作不可恢复。",
                  "Ends only this session. Unsaved changes will be lost. This cannot be undone.",
                )}
              </p>
            ) : (
              <label>
                {t("仅修改此实例的显示别名", "Change only this display name")}
                <input
                  maxLength={64}
                  value={title}
                  onChange={(e) => rename(e.target.value)}
                />
              </label>
            )}
            <button onClick={menu.back}>{t("取消", "Cancel")}</button>
            {live && (
              <button
                className="primary"
                disabled={
                  pending.current || (menu.panel === "rename" && !title.trim())
                }
                onClick={() => {
                  controls.current?.manage(menu.panel!, title.trim());
                  menu.back();
                }}
              >
                {menu.panel === "close"
                  ? t("确认结束", "Confirm end")
                  : t("确认改名", "Confirm rename")}
              </button>
            )}
          </div>
        </Panel>
      )}
      <div className="emulator" ref={host} />
      {id && live && (
        <div className="keys">
          {Object.entries(keys).map(([key, data]) => (
            <button
              key={key}
              onClick={() => {
                controls.current?.send(data);
                controls.current?.term.focus();
              }}
            >
              {key}
            </button>
          ))}
          {menu && (
            <>
              <button
                disabled={pending.current}
                onClick={() => {
                  rename("");
                  menu.open("rename");
                }}
              >
                {t("改名", "Rename")}
              </button>
              <button
                disabled={pending.current}
                onClick={() => menu.open("close")}
              >
                {t("结束", "End")}
              </button>
            </>
          )}
        </div>
      )}
    </main>
  );
}
