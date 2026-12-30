import { normalizeServer } from "./transport/read";
import { Shell } from "./app/shell";
import "./design/theme";
import { createRoot } from "react-dom/client";
import { compatible } from "./transport/version";
import { StartupNotice } from "./screens/StartupNotice";
import { takeCode, type Auth } from "./transport/passkey";
import { Pair } from "./screens/Pair";
import "./style.css";
import "./app/viewport";
const root = createRoot(document.getElementById("app")!);
let generation = 0,
  socket: WebSocket | undefined;
async function check(revoked = false) {
  const current = ++generation;
  if (revoked) history.replaceState(null, "", "/#/list");
  socket?.close();
  root.render(null);
  const initial = await takeCode();
  if (initial === null || current !== generation) return;
  try {
    const res = await fetch("/api/auth/status", { cache: "no-store" });
    if (!res.ok) throw Error();
    const auth: Auth = await res.json();
    if (current !== generation) return;
    if (!auth.isAuthenticated || location.hash === "#/pair")
      return root.render(
        <Pair auth={auth} initial={initial} revoked={revoked} />,
      );
    const info = await fetch("/api/jmux/capabilities", { cache: "no-store" });
    if (!info.ok) throw Error();
    let data = normalizeServer(await info.json());
    if (current !== generation) return;
    if (!data?.assetRevision || !Number.isInteger(data.protocolVersion)) throw Error();
    if (!compatible(data)) return root.render(<StartupNotice />);
    let fingerprint = JSON.stringify(data);
    const sameViewer = async (valid: () => boolean, signal?: AbortSignal) => {
        const response = await fetch("/api/auth/status", { cache: "no-store", signal });
        if (!response.ok) throw Error();
        const viewer: Auth = await response.json();
        if (!valid()) return false;
        if (viewer.isAuthenticated && viewer.user?.id === auth.user?.id) return true;
        void check(true);
        return false;
    };
    let request: AbortController | undefined;
    const refresh = async (active?: WebSocket, boot?: string) => {
      if (!active && request) return;
      request?.abort();
      const controller = new AbortController();
      request = controller;
      const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(10000)]);
      const valid = () => current === generation && request === controller && (!active || active === socket);
      try {
        if (!(await sameViewer(valid, signal))) return;
        const response = await fetch("/api/jmux/capabilities", { cache: "no-store", signal });
        if (response.status === 401 && valid()) return void check(true);
        if (!response.ok) throw Error();
        const next = await response.json();
        if (!valid()) return;
        if (boot && next.bootId !== boot) throw Error();
        if (!compatible(next)) return root.render(<StartupNotice />);
        const normalized = normalizeServer(next);
        const revision = JSON.stringify(normalized);
        if (revision === fingerprint) return;
        data = normalized;
        fingerprint = revision;
        render();
      } catch {
        if (!controller.signal.aborted) active?.close();
      } finally {
        if (request === controller) request = undefined;
      }
    };
    const refreshCapabilities = () => { void refresh(); };
    const render = () => root.render(<Shell key={current} server={data} refreshCapabilities={refreshCapabilities} />);
    render();
    if (location.protocol === "https:") {
      const monitor = () => {
        if (generation !== current) return;
        const active = new WebSocket("/ws");
        socket = active;
        // A restarted server has a new boot ID. Keep the route and drafts, but
        // revalidate the viewer and capabilities before reconnecting a terminal.
        active.onmessage = (event) => {
          if (current !== generation || active !== socket) return;
          try {
            const hello = JSON.parse(event.data);
            const changed = hello.type === "jmux_event" && hello.event?.type === "capabilities_changed";
            if (!changed && hello.type !== "server_hello") return;
            void refresh(active, changed ? undefined : hello.bootId);
          } catch {
            active.close();
          }
        };
        active.onclose = async () => {
          if (current !== generation) return;
          try {
            if (!(await sameViewer(() => current === generation && active === socket, AbortSignal.timeout(10000)))) return;
          } catch {
            /* 断网期间等待恢复 */
          }
          setTimeout(monitor, 1500);
        };
      };
      monitor();
    }
  } catch {
    if (current === generation)
      root.render(<StartupNotice retry={() => void check()} />);
  }
}
window.addEventListener("hashchange", () => {
  if (location.hash.startsWith("#/pair?")) void check();
});
window.addEventListener("jmux:revoked", () => void check(true));
window.addEventListener("pageshow", (e) => {
  if (e.persisted) void check();
});
void check();
if ("serviceWorker" in navigator)
  void navigator.serviceWorker.register("/sw.js").catch(() => {});
