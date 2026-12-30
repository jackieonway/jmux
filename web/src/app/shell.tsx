import { DownloadEnabled } from "../features/WorkspaceFile";
import { InstallEntry, InstallPanel } from "../features/Install";
import { Settings } from "../screens/Settings";
import { Status } from "../screens/Status";
import { NewSession } from "../screens/New";
import { DedicatedSession, type ClaudeDraft } from "../screens/DedicatedSession";
import { Session } from "../screens/Session";
import { Conversation, type Draft } from "../screens/Conversation";
import { CreatedRemote } from "../screens/RemoteProjects";
import { Projects } from "../screens/Projects";
import { Terminals } from "../screens/Terminals";
import { TerminalChoices } from "../features/TerminalChoices";
import { hasTerminal, type Server } from "../transport/read";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Icon, Panel } from "../design/kit";
import { Segments } from "../design/sessionControls";
import { appearance, type Theme } from "../design/theme";
import { tabs, isTab, useNavigation } from "./navigation";
const icons = ["terminal", "code", "pulse", "profile"] as const;
export type Translate = (zh: string, en: string) => string;
export function Shell({ server, refreshCapabilities }: { server: Server; refreshCapabilities: () => void }) {
  const [drafts] = useState(() => new Map<string, Draft>());
  const [remoteDrafts] = useState(() => new Map<string, Draft>());
  const [claudeDrafts] = useState(() => new Map<string, ClaudeDraft>());
  const [archiveRevision, setArchiveRevision] = useState(0);
  const { route, go, back, panel, openProject } = useNavigation();
  const [zh, setZh] = useState(() => {
    try {
      return (
        localStorage.getItem("jmux.ui.locale") ?? navigator.language
      ).startsWith("zh");
    } catch {
      return true;
    }
  });
  const t: Translate = (cn, en) => (zh ? cn : en);
  useEffect(() => {
    document.documentElement.lang = zh ? "zh-CN" : "en";
    try {
      localStorage.setItem("jmux.ui.locale", zh ? "zh" : "en");
    } catch {}
  }, [zh]);
  const labels: Record<string, string> = {
    list: t("终端", "Terminals"),
    codex: "Codex",
    status: t("状态", "Status"),
    settings: t("设置", "Settings"),
    profile: t("个人", "Profile"),
    archive: t("已归档", "Archived"),
    new: t("新建", "New"),
    terminal: t("镜像", "Mirror"),
    session: t("会话", "Session"),
    dedicated: t("专用终端", "Dedicated"),
    "codex-task": "Codex",
  };
  const { taskRead, mirrorRead, claudeHistory, quota } = server.capabilities;
  const supported = (tab: string) => {
    if (tab === "codex-remote") return server.capabilities.remoteCodex === true;
    if (tab === "codex-task") return taskRead;
    if (tab === "terminal" || tab === "session") return mirrorRead;
    return true;
  };
  useEffect(() => {
    if (!supported(route.name)) go("list",true);
  }, [taskRead,mirrorRead,server.capabilities.remoteCodex,route.name]);
  const primary = isTab(route.name);
  // 手机主标签采用文档滚动。分别记住位置，详情页继续使用独立的消息滚动区。
  const positions = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    if (!primary || !matchMedia("(pointer: coarse)").matches) return;
    window.scrollTo(0, positions.current.get(route.name) ?? 0);
    const remember = () => positions.current.set(route.name, window.scrollY);
    window.addEventListener("scroll", remember);
    return () => window.removeEventListener("scroll", remember);
  }, [route.name, primary]);
  const [visited, setVisited] = useState<Set<string>>(() => new Set());
  useEffect(() => {
    if (isTab(route.name)) setVisited((prev) => new Set(prev).add(route.name));
  }, [route.name]);
  const [theme, setTheme] = useState(
    document.documentElement.dataset.theme || "system",
  );
  const archiveCodex = taskRead && route.id !== "claude";
  const watchCodex = taskRead && (route.name === "codex" || (route.name === "archive" && archiveCodex));
  useEffect(() => {
    if (!watchCodex) return;
    const poll = () => { if (!document.hidden) refreshCapabilities(); };
    const timer = window.setInterval(poll, 12000);
    document.addEventListener("visibilitychange", poll);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", poll);
    };
  }, [watchCodex, refreshCapabilities]);
  if (!supported(route.name)) return null;
  return (
    <DownloadEnabled.Provider value={!!server.capabilities.download}>
    <div className="frame" data-tabs={primary || undefined} data-route={route.name} data-target={route.id}>
      {tabs.map(
        (tab) =>
          supported(tab) && (visited.has(tab) || route.name === tab) && (
            <section
              key={tab}
              className={"screen " + tab}
              hidden={route.name !== tab}
            >
              {tab !== "codex" && tab !== "list" && (
                <header className="top">
                  <span className="logo">
                    <Icon name={tab === "status" ? "pulse" : "profile"} />
                  </span>
                  <div className="min-w-0 flex-1">
                    <h1 className="truncate">{labels[tab]}</h1>
                    {tab === "status" && <div className="scope-label">{quota ? t("主机资源与服务配额", "Host and service quotas") : t("主机资源与终端容量","Host and terminal capacity")}</div>}
                  </div>
                </header>
              )}
              {tab === "profile" ? (
                <Settings t={t} server={server} active={route.name === tab} open={go}
                  menu={{ open: panel, back, panel: route.panel }} />
              ) : tab === "status" ? (
                <Status t={t} active={route.name === tab} />
              ) : tab === "list" || (!taskRead && tab === "codex") ? (
                <Terminals
                  codexOnly={tab === "codex"}
                  server={server}
                  active={route.name === tab}
                  owned={!!server.capabilities.terminalWrite}
                  t={t}
                  go={go}
                />
              ) : (
                <Projects
                  refreshCapabilities={refreshCapabilities}
                  archiveRevision={archiveRevision}
                  openProject={openProject}
                  openTerminals={() => panel("terminal-choice")}
                  install={<InstallEntry t={t} open={() => panel("install")} />}
                  isActive={route.name === "codex"}
                  catalog={route.name === "codex" && route.id === "catalog"}
                  go={go}
                  t={t}
                  server={server}
                />
              )}
            </section>
          ),
      )}
      {primary ? (
        <nav>
          {tabs.map((tab, i) => supported(tab) && (
            <button
              key={tab}
              aria-current={route.name === tab ? "page" : undefined}
              onClick={() => go(tab)}
            >
              <Icon name={icons[i]} />
              {labels[tab]}
            </button>
          ))}
        </nav>
      ) : route.name === "settings" || route.name === "archive" ? (
        <section className={"screen account-page " + route.name} key={route.name}>
          <header className="top compact">
            <button aria-label={t("返回", "Back")} onClick={back}><Icon name="back" /></button>
            <h1 className="truncate flex-1">{labels[route.name]}</h1>
          </header>
          {route.name === "settings" ? (
            <Settings t={t} server={server} active menu={{ open: panel, back, panel: route.panel }}>
              <label className="settings-choice"><span>{t("主题", "Theme")}</span><select
                aria-label={t("主题", "Theme")}
                value={theme}
                onChange={(e) => {
                  setTheme(e.target.value);
                  appearance(e.target.value as Theme);
                }}
              >
                {["system", "light", "dark"].map((x, i) => (
                  <option key={x} value={x}>
                    {t(["系统", "浅色", "深色"][i], x)}
                  </option>
                ))}
              </select></label>
              <label className="settings-choice"><span>{t("语言", "Language")}</span>
                <select aria-label={t("语言", "Language")} value={zh ? "zh" : "en"} onChange={e => setZh(e.target.value === "zh")}>
                  <option value="zh">简体中文</option><option value="en">English</option>
                </select>
              </label>
            </Settings>
          ) : <>
            <div className="archive-scope"><Segments label={t("归档提供方", "Archive provider")}
              options={taskRead ? ["Codex", "Claude"] : ["Claude"]}
              selected={taskRead && !archiveCodex ? 1 : 0}
              select={index => go(taskRead && index === 0 ? "archive" : "archive/claude", true)} /></div>
            {archiveCodex ? (
              <Projects archiveMode isActive catalog={false} server={server} t={t} go={go}
                openProject={openProject} openTerminals={() => go("codex")}
                onArchiveChange={() => setArchiveRevision(value => value + 1)}
                refreshCapabilities={refreshCapabilities} />
            ) : (
              <Terminals archiveMode active server={server} t={t} go={go} owned={!!server.capabilities.terminalWrite} />
            )}
          </>}
        </section>
      ) : route.name === "session" || route.name === "terminal" ? (
        <Session
          server={server}
          id={route.id}
          key={route.name + route.id}
          t={t}
          back={back}
          terminal={route.name === "terminal"}
        />
      ) : route.name === "codex-remote" && route.thread ? (
        <CreatedRemote key={JSON.stringify([server.bootId,route.id,route.thread])}
          server={server} t={t} ws={route.id} id={route.thread} fromAgent={route.fromAgent}
          back={route.fromAgent ? back : () => go("codex", true)}
          menu={{ open: panel, back, panel: route.panel }} drafts={remoteDrafts} go={go} />
      ) : route.name === "codex-task" ? (
        <Conversation
          drafts={drafts}
          menu={{ open: panel, back, panel: route.panel }}
          key={route.id}
          id={route.id}
          server={server}
          go={go}
          t={t}
          back={back}
        />
      ) : (
        <section className="detail">
          {route.name !== "dedicated" && <header className="top compact">
            <button aria-label={t("返回", "Back")} onClick={back}>
              <Icon name="back" />
            </button>
            <h1 className="truncate flex-1">{labels[route.name]}</h1>
            {route.name !== "new" && <button
              aria-label={t("详情", "Details")}
              onClick={() => panel("info")}
            >
              •••
            </button>}
          </header>}
          {route.name === "dedicated" ? (
            <DedicatedSession
              terminal={!claudeHistory || route.terminal}
              back={back}
              drafts={claudeDrafts}
              menu={{ open: panel, back, panel: route.panel }}
              key={route.id}
              id={route.id}
              server={server}
              t={t}
            />
          ) : (
            <NewSession
              key={route.project || route.shortcut ? "project" : route.terminalCwd === undefined ? "session" : "codex-terminal"}
              project={route.project}
              shortcut={route.shortcut}
              terminalCwd={route.terminalCwd}
              t={t}
              go={go}
              server={server}
              menu={{ open: panel, back, panel: route.panel }}
            />
          )}
        </section>
      )}
      {taskRead && route.name === "codex" && route.panel === "terminal-choice" && (
        <TerminalChoices canCreate={hasTerminal(server,"codex")} mirrorRead={!!mirrorRead} owned={!!server.capabilities.terminalWrite} t={t} go={go} close={back} />
      )}
      {route.panel === "info" && (
        <Panel sheet label={labels[route.name]} close={back}>
          <h2>{labels[route.name]}</h2>
          <p>
            {t(
              "只管理专用进程，共享终端保持只读。断开连接不会结束进程。",
              "Only dedicated processes can be managed. Shared terminals stay read-only. Disconnecting leaves processes running.",
            )}
          </p>
          <button onClick={back}>{t("关闭", "Close")}</button>
        </Panel>
      )}
      {route.name === "codex" && route.panel === "install" && <InstallPanel t={t} close={back} />}
    </div>
    </DownloadEnabled.Provider>
  );
}
