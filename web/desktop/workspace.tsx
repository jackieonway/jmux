import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  ArrowLeft,
  ArrowRight,
  ChevronRight,
  Folder,
  Globe,
  HardDrive,
  House,
  Monitor,
  PanelsTopLeft,
  RefreshCw,
  ShieldCheck,
} from "lucide-react";
import {
  command,
  type Projects,
  type FolderPage,
  type Request,
} from "./bridge";
import { IconButton, Row, Title } from "./ui";

export function Workspace({
  account,
  sessions,
  confirm,
  notify,
}: {
  account: boolean;
  sessions: ReactNode;
  confirm: (name: string, description: string, request: Request) => void;
  notify: (message: string) => void;
}) {
  const [tab, setTab] = useState(0);
  const [data, setData] = useState<FolderPage>();
  const [userHome, home] = useState("");
  const [projects, load] = useState<Projects>();
  const [error, fail] = useState("");
  const [busy, loading] = useState(false);
  const [input, edit] = useState("");
  const [selection, pick] = useState("");
  const [index, page] = useState(0);
  const latest = useRef(0);
  const current = data?.current;
  async function browse(path = "", next = 0, verify = false) {
    const id = ++latest.current;
    pick("");
    loading(true);
    fail("");
    try {
      const pathText = path.trim().replaceAll("/", "\\");
      const drive = pathText.slice(0, 2).toUpperCase();
      if (pathText && !/^[A-Za-z]:(\\|$)/.test(pathText))
        throw "请粘贴带盘符的完整路径。";
      const params: Record<string, string> = pathText
        ? {
            drive,
            prefix: drive + (pathText.slice(2) || "\\"),
            page: String(next),
          }
        : { view: "drives" };
      if (pathText && current?.slice(0, 2) === drive && data?.rootId)
        params.rootId = data.rootId;
      if (pathText === current && data?.directoryId)
        params.directoryId = data.directoryId;
      const result = await command<FolderPage>({ op: "browse", params });
      if (id !== latest.current) return;
      if (verify && result.current) {
        pick(result.current);
        return;
      }
      if (!pathText) home(result.home);
      setData(result);
      page(next);
      edit("");
    } catch (e) {
      if (id === latest.current) fail(String(e));
    } finally {
      if (id === latest.current) loading(false);
    }
  }
  useEffect(() => {
    if (account) void browse();
    command<Projects>({ op: "projects" })
      .then(load)
      .catch((e) => notify(String(e)));
    return () => {
      latest.current++;
    };
  }, [account]);
  const crumbs = current?.split("\\").filter(Boolean) ?? [];
  const roots = projects?.roots ?? [];
  const add = () =>
    confirm("授权历史项目", "允许读取该目录下已有的项目历史。保存后重启。", {
      op: "roots",
      roots: [...roots, selection],
      directoryId: data?.directoryId,
      rootId: data?.rootId,
    });
  const levels = ["不开放", "只读", "允许控制"];
  return (
    <>
      <header>
        <h1>工作区</h1>{" "}
        {account && (
          <button
            className="secondary"
            disabled={!userHome}
            onClick={() => {
              setTab(0);
              void browse(userHome);
            }}
          >
            <House size={16} />
            主目录
          </button>
        )}
      </header>
      <div className="tabs">
        {["本机目录", "远程项目", "会话"].map((name, i) => (
          <button
            key={name}
            onClick={() => setTab(i)}
            className={tab === i ? "on" : ""}
          >
            {name}
          </button>
        ))}
      </div>
      {!tab ? (
        <>
          <div className="hint">
            <ShieldCheck size={19} />
            {account
              ? "新建任务时可选择当前 Windows 账号有权访问的任意盘符和文件夹。"
              : "沿用已授权的工作区。切换到浏览所有盘符需在访问权限中确认。"}
          </div>
          {account && (
            <>
              <div className="crumb">
                <IconButton
                  icon={ArrowLeft}
                  label="返回上一级"
                  action={() => browse(crumbs.slice(0, -1).join("\\"))}
                />
                <button onClick={() => browse()}>
                  <Monitor size={16} />
                  此电脑
                </button>
                {crumbs.map((c, i) => (
                  <button
                    key={i}
                    onClick={() => browse(crumbs.slice(0, i + 1).join("\\"))}
                  >
                    <ChevronRight size={14} />
                    {c}
                  </button>
                ))}
                <form
                  className="pathField"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void browse(input);
                  }}
                >
                  <input
                    aria-label="输入文件夹路径"
                    value={input}
                    onChange={(e) => edit(e.target.value)}
                    placeholder="输入或粘贴文件夹路径"
                  />
                  <button className="icon" aria-label="转到目录">
                    <ArrowRight size={16} />
                  </button>
                </form>
                <IconButton
                  icon={RefreshCw}
                  label="刷新盘符"
                  action={() => browse()}
                />
              </div>
              {error && (
                <p role="alert" className="mb-4">
                  {error} 请刷新盘符后重试。
                </p>
              )}
              {busy ? (
                <p>正在读取目录…</p>
              ) : !current ? (
                <div className="drives">
                  {data?.drives?.map((d) => (
                    <button key={d} className="drive" onClick={() => browse(d)}>
                      <div className="device">
                        <HardDrive size={23} />
                      </div>
                      <div className="text-left grow">
                        <b>{d}</b>
                        <p>Windows 驱动器</p>
                      </div>
                      <ChevronRight className="faded" size={16} />
                    </button>
                  ))}
                </div>
              ) : (
                <>
                  <div className="panel">
                    {data?.entries?.map((item) => (
                      <button
                        key={item.path}
                        className="folder"
                        onClick={() => browse(item.path)}
                      >
                        <Folder size={21} fill="#fdd67b" color="#e6af43" />
                        {item.name}
                        <ChevronRight size={16} className="ml-auto faded" />
                      </button>
                    ))}
                    {!data?.entries?.length && (
                      <p className="p-6 text-center">没有可访问的子文件夹</p>
                    )}
                  </div>
                  <div className="flex flex-wrap gap-2 justify-end mt-4">
                    {index > 0 && (
                      <button
                        className="secondary"
                        onClick={() => browse(current, index - 1)}
                      >
                        上一页
                      </button>
                    )}
                    {data?.hasMore && (
                      <button
                        className="secondary"
                        onClick={() => browse(current, index + 1)}
                      >
                        下一页
                      </button>
                    )}
                    <button
                      className="primary"
                      disabled={!!error}
                      onClick={() => browse(current, index, true)}
                    >
                      使用此文件夹
                    </button>
                  </div>
                </>
              )}
              {selection && (
                <Row name="当前选择" desc={selection}>
                  {projects && !roots.includes(selection) && (
                    <button className="secondary" onClick={add}>
                      授权历史项目
                    </button>
                  )}
                </Row>
              )}
            </>
          )}
          <Title>已有项目授权</Title>
          {projects?.wholeDrives && (
            <p>原配置仍包含整盘授权，请在原配置中核对。</p>
          )}
          {roots.length ? (
            <div className="panel">
              {roots.map((path, i) => (
                <Row key={path} name={path}>
                  <button
                    className="textlink"
                    onClick={() =>
                      confirm("移除授权", path + "，保存后重启。", {
                        op: "roots",
                        roots: roots.filter((_, k) => k !== i),
                      })
                    }
                  >
                    移除
                  </button>
                </Row>
              ))}
            </div>
          ) : (
            <p>未额外授权本机历史目录。</p>
          )}
        </>
      ) : tab === 1 ? (
        <>
          <Title>远程项目</Title>
          {!projects ? (
            <p>正在读取…</p>
          ) : !projects.remote ? (
            <p>无法读取桌面配置。已有授权保持不变。</p>
          ) : projects.remote.length ? (
            <div className="panel">
              {projects.remote.map((p) => (
                <Row name={p.host} desc={p.path} key={p.id}>
                  <select
                    className="secondary"
                    aria-label={p.host + " 权限"}
                    disabled={!p.available}
                    value={p.level}
                    onChange={(e) =>
                      confirm(
                        "远程项目授权",
                        p.host +
                          " · " +
                          p.path +
                          " 将设为" +
                          levels[+e.target.value] +
                          "，保存后重启。",
                        {
                          op: "remote",
                          id: p.id,
                          level: +e.target.value,
                          previous: p.level,
                        },
                      )
                    }
                  >
                    {levels.map((l, i) => (
                      <option key={l} value={i}>
                        {l}
                      </option>
                    ))}
                  </select>
                </Row>
              ))}
            </div>
          ) : (
            <p>暂无已保存的远程项目。</p>
          )}
          <div className="hint mt-5">
            <Globe size={18} />
            远端断开时不会切换到本机。
          </div>
        </>
      ) : (
        <>
          <div className="flex justify-between items-center mb-4">
            <h2>本机会话</h2>
            <button
              className="secondary"
              onClick={() =>
                command({ op: "openDesktop" }).catch((e) => notify(String(e)))
              }
            >
              <PanelsTopLeft size={16} />
              打开共享桌面
            </button>
          </div>
          {sessions}
        </>
      )}
    </>
  );
}
