import { createRoot } from "react-dom/client";
import { useState } from "react";
import { Badge, Panel, Icon } from "../src/design/kit";
import "../src/style.css";
function Swatch() {
  const [open, set] = useState(0);
  return (
    <main className="grid gap-3 p-4">
      <header>
        <h1>样张甲 · Sample</h1>
        <small>已连接</small>
      </header>
      <input aria-label="搜索" />
      <button>已筛选</button>
      <article className="card">
        终端{" "}
        {(["wait", "run", "ready", "error"] as const).map((s, i) => (
          <Badge key={s} state={s}>
            {["待处理", "运行", "就绪", "异常"][i]}
          </Badge>
        ))}
      </article>
      <article className="task-card">Codex</article>
      <p>
        消息 <code>sample.ts</code>
      </p>
      <small>附件.png</small>
      <textarea aria-label="输入" />
      <button className="primary" onClick={() => set(1)}>
        审批
      </button>
      <button onClick={() => set(2)}>附件</button>
      <nav>
        {(["terminal", "code", "pulse", "settings"] as const).map((name) => (
          <button key={name} aria-label={name}>
            <Icon name={name} />
          </button>
        ))}
      </nav>
      {open !== 0 && (
        <Panel sheet={open === 2} label="样张" close={() => set(0)}>
          <button onClick={() => set(0)}>关闭</button>
        </Panel>
      )}
    </main>
  );
}
createRoot(document.getElementById("sample")!).render(<Swatch />);
