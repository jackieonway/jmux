import { Shell } from "./app/shell";
import "./design/theme";
import { createRoot } from "react-dom/client";
import { compatible, reloadToLatest } from "./transport/version";
import { takeCode, type Auth } from "./transport/passkey";
import { Pair } from "./screens/Pair";
import "./style.css";
const viewport = window.visualViewport;
function resizeViewport() {
  document.documentElement.style.setProperty("--visible-height", `${viewport?.height || window.innerHeight}px`);
}
viewport?.addEventListener("resize", resizeViewport);
viewport?.addEventListener("scroll", resizeViewport);
window.addEventListener("resize", resizeViewport);
resizeViewport();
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
    const data = await info.json();
    if (current !== generation) return;
    if (!info.ok || !compatible(data)) {
      return root.render(
        <div role="alert" style={{padding: "24px"}}>
          <p>版本已更新，请重新加载页面 / Update available</p>
          <button onClick={() => void reloadToLatest()}>重新加载 / Reload</button>
        </div>,
      );
    }
    root.render(<Shell key={current} server={data} />);
    if (location.protocol === "https:") {
      const monitor = () => {
        if (generation !== current) return;
        socket = new WebSocket("/ws");
        socket.onclose = async () => {
          if (current !== generation) return;
          try {
            const response = await fetch("/api/auth/status", {
              cache: "no-store",
            });
            const next: Auth = await response.json();
            if (current !== generation) return;
            if (
              !response.ok ||
              !next.isAuthenticated ||
              next.user?.id !== auth.user?.id
            ) {
              void check(true);
              return;
            }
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
      root.render(<p role="alert">连接不可用 / Offline</p>);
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
