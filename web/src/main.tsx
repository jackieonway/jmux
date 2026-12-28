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
    root.render(<Shell key={current} server={data} />);
    if (location.protocol === "https:") {
      const sameViewer = async (active: WebSocket) => {
        const response = await fetch("/api/auth/status", { cache: "no-store" });
        if (!response.ok) throw Error();
        const viewer: Auth = await response.json();
        if (current !== generation || active !== socket) return false;
        if (viewer.isAuthenticated && viewer.user?.id === auth.user?.id) return true;
        void check(true);
        return false;
      };
      let revision = 0;
      const monitor = () => {
        if (generation !== current) return;
        const active = new WebSocket("/ws");
        socket = active;
        // A restarted server has a new boot ID. Keep the route and drafts, but
        // revalidate the viewer and capabilities before reconnecting a terminal.
        active.onmessage = async (event) => {
          if (current !== generation || active !== socket) return;
          try {
            const hello = JSON.parse(event.data);
            const changed = hello.type === "jmux_event" && hello.event?.type === "capabilities_changed";
            if (!changed && hello.type !== "server_hello") return;
            const request = ++revision;
            if (!(await sameViewer(active))) return;
            const response = await fetch("/api/jmux/capabilities", { cache: "no-store" });
            if (!response.ok) throw Error();
            const next = await response.json();
            if (current !== generation || active !== socket) return;
            if (request !== revision) return;
            if (!changed && next.bootId !== hello.bootId) throw Error();
            if (!compatible(next)) return root.render(<StartupNotice />);
            data = normalizeServer(next);
            root.render(<Shell key={current} server={data} />);
          } catch {
            active.close();
          }
        };
        active.onclose = async () => {
          if (current !== generation) return;
          try {
            if (!(await sameViewer(active))) return;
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
