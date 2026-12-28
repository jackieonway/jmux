import { useEffect, useState, type ReactNode } from "react";
import { Copy, PanelsTopLeft } from "lucide-react";
import { command, type Project } from "./bridge";
import { Row, Title } from "./ui";

export function Workspace({
  sessions,
  home,
  notify,
}: {
  sessions: ReactNode;
  home: string;
  notify: (message: string) => void;
}) {
  const [remote, setRemote] = useState<Project[] | null>();
  useEffect(() => {
    let active = true;
    command<{ remote: Project[] | null }>({ op: "projects" })
      .then((result) => {
        if (active) setRemote(result.remote);
      })
      .catch(() => {
        if (active) setRemote(null);
      });
    return () => {
      active = false;
    };
  }, []);
  async function copy(id: string) {
    try {
      await navigator.clipboard.writeText(id);
      notify("已复制远程项目标识");
    } catch {
      notify("请手动复制项目标识");
    }
  }
  return (
    <>
      <header>
        <h1>工作区</h1>
        <button
          className="secondary"
          onClick={() =>
            command({ op: "openDesktop" }).catch((e) => notify(String(e)))
          }
        >
          <PanelsTopLeft size={16} />
          打开共享桌面
        </button>
      </header>
      <div className="panel">
        <Row name="主工作区" desc={home || "请在环境变量中设置主工作区。"} />
      </div>
      <Title>本机会话</Title>
      {sessions}
      <Title>远程项目</Title>
      {remote === undefined ? (
        <p>正在读取…</p>
      ) : remote === null ? (
        <p role="alert">无法读取 Codex 桌面端的远程项目。</p>
      ) : remote.length ? (
        <>
          <p className="mb-3">复制项目标识后，可在环境变量中设置远程浏览和控制范围。</p>
          <div className="panel">
            {remote.map((project) => (
              <Row
                key={project.id}
                name={project.host + " · " + project.path}
                desc={project.id}
              >
                <span className="shrink-0">
                  {project.available ? ["不开放", "只读", "允许控制"][project.level] : "缺少连接"}
                </span>
                <button className="secondary shrink-0" onClick={() => copy(project.id)}>
                  <Copy size={15} />
                  复制标识
                </button>
              </Row>
            ))}
          </div>
        </>
      ) : (
        <p>暂无已保存的远程项目。</p>
      )}
    </>
  );
}
