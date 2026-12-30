import {
  useState,
  useEffect,
  useRef,
  useCallback,
  type ReactNode,
} from "react";
import { createRoot } from "react-dom/client";
import {
  LayoutGrid,
  Terminal,
  TabletSmartphone,
  Waypoints,
  ShieldCheck,
  Settings,
  Monitor,
  ChevronRight,
  Sun,
  Moon,
  Minus,
  Square,
  X,
  Plus,
  Copy,
  Pause,
  Play,
  PanelsTopLeft,
  FolderOpen,
  RefreshCw,
} from "lucide-react";
import Art from "./art";
import logo from "../public/icon.svg?inline";
import "./style.css";
import {
  command,
  watchExit,
  type Device,
  type Snapshot,
  type Request,
  type Ticket,
} from "./bridge";
import { Agent, Title, Row, Toggle, IconButton, DeviceGlyph } from "./ui";

const pages = [
  "概览",
  "会话",
  "设备管理",
  "环境变量",
  "权限设置",
  "偏好设置",
];
const icons = [
  LayoutGrid,
  Terminal,
  TabletSmartphone,
  Waypoints,
  ShieldCheck,
  Settings,
];
const permissions = [
  ["终端控制", "允许输入到 JMux 创建的专用终端。", "JMUX_TERMINAL_WRITE"],
  ["任务写入", "允许从手机新建任务和发送消息。", "JMUX_TASK_WRITE"],
  ["审批与提问", "允许响应当前任务中的审批或提问。", "JMUX_APPROVAL"],
  ["文件上传", "允许向已授权的会话上传附件。", "JMUX_UPLOAD"],
  ["全局只读", "开启后优先于所有写入权限。", "JMUX_READ_ONLY"],
  ["自动打开共享桌面", "启动 JMux 时打开 Codex 共享桌面，登录自启时也生效。", "JMUX_CODEX_DESKTOP"],
  ["退出时关闭 ChatGPT", "仅关闭由 JMux 打开并接入共享的 ChatGPT，收起到托盘时保持运行。", "JMUX_CLOSE_CODEX_DESKTOP"],
] as const;
type Popup = {
  title: string;
  body: ReactNode;
  request?: Request;
  reviewed?: string[];
};
const exitPopup = (): Popup => ({
  title: "退出 JMux",
  body: "手机连接将断开。请先保存工作，结束的专用终端无法恢复。",
  request: { op: "exit" },
});
function needsReview(request?: Request) {
  return !!request && ["exit", "origin", "env", "tunnel"].includes(request.op);
}
function Dialog({
  title,
  children,
  close,
}: {
  title: string;
  children: ReactNode;
  close: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
  }, []);
  return (
    <dialog
      aria-label={title}
      ref={ref}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
    >
      <section>
        <div className="flex items-center justify-between mb-4">
          <h2>{title}</h2>
          <IconButton label="关闭弹窗" icon={X} action={close} />
        </div>
        {children}
      </section>
    </dialog>
  );
}
function Pair({ close, reload }: { close: () => void; reload: () => void }) {
  const [ticket, set] = useState<Ticket>();
  const [error, fail] = useState("");
  const [now, tick] = useState(Date.now());
  const [round, change] = useState(0);
  useEffect(() => {
    let active = true;
    let timer = 0;
    set(undefined);
    fail("");
    command<Ticket>({ op: "pair" })
      .then((t) => {
        if (!active) return;
        tick(Date.now());
        set(t);
        timer = window.setInterval(async () => {
          tick(Date.now());
          try {
            const status = await command<string>({ op: "ticket" });
            if (!active || status === "waiting") return;
            clearInterval(timer);
            set(undefined);
            reload();
            fail(
              status === "used"
                ? "配对已完成，请核对设备列表。"
                : "配对码已失效，请刷新。",
            );
          } catch (e) {
            if (active) {
              set(undefined);
              fail(String(e));
              clearInterval(timer);
            }
          }
        }, 1000);
      })
      .catch((e) => {
        if (active) fail(String(e));
      });
    return () => {
      active = false;
      clearInterval(timer);
      void command({ op: "cancel" }).catch(() => {});
    };
  }, [round]);
  const left = ticket
    ? Math.max(0, Math.ceil((ticket.expires - now) / 1000))
    : 0;
  return (
    <div className="pair text-center">
      {ticket && left > 0 ? (
        <>
          <p>用手机相机扫码，在浏览器中创建通行密钥。</p>
          <div className="qr">
            <img src={ticket.image} alt="手机配对二维码" />
          </div>
          <p>
            手动配对码　<b>{ticket.code}</b>
          </p>
          <p>
            剩余 {Math.floor(left / 60)}:{String(left % 60).padStart(2, "0")}
          </p>
        </>
      ) : (
        <p>
          {error ||
            (ticket ? "配对码已失效" : "正在核验本机、HTTPS 和实时连接…")}
        </p>
      )}
      <div className="actions">
        <button className="secondary" onClick={close}>
          取消配对
        </button>
        <button className="primary" onClick={() => change(round + 1)}>
          刷新配对码
        </button>
      </div>
    </div>
  );
}
function Environment({
  data,
  confirm,
  edit,
  check,
  firewall,
  busy,
  status,
}: {
  data: Snapshot;
  confirm: (name: string, body: string, request: Request) => void;
  edit: () => void;
  check: () => void;
  firewall: () => void;
  busy: boolean;
  status: string;
}) {
  const t = data.tunnel;
  const [managed, enable] = useState(t.enabled);
  const [draft, setDraft] = useState<Record<string, string>>({});
  const [picking, setPicking] = useState(false);
  const [folderError, setFolderError] = useState("");
  async function pickFolder() {
    setPicking(true);
    setFolderError("");
    try {
      const folder = await command<string | null>({ op: "pickCliFolder" });
      if (folder) {
        setDraft((current) => {
          const paths = (current.JMUX_CLI_PATH ?? data.env.JMUX_CLI_PATH ?? "")
            .split(";").map((dir) => dir.trim()).filter(Boolean);
          const rest = paths.filter((dir) => dir.toLowerCase() !== folder.toLowerCase());
          return { ...current, JMUX_CLI_PATH: [folder, ...rest].join(";") };
        });
      }
    } catch (e) {
      setFolderError(String(e));
    } finally {
      setPicking(false);
    }
  }
  const changes = Object.fromEntries(
    Object.entries(draft)
      .map(([key, value]) => [key, value.trim()])
      .filter(([key, value]) => !data.overrides.includes(key) && value !== (data.env[key] ?? "")),
  );
  const changed = Object.keys(changes);
  function field(key: string, label: string, placeholder = "") {
    const locked = data.overrides.includes(key);
    const number = key === "SERVER_PORT" || key === "TRUSTED_PROXY_HOPS";
    const props = {
      name: key,
      value: draft[key] ?? data.env[key] ?? "",
      onChange: (ev: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) =>
        setDraft({ ...draft, [key]: ev.target.value }),
    };
    return (
      <label>
        <span>{label} <small>{key}</small></span>
        {key === "CLIENT_IP_HEADER" ? (
          <select {...props} disabled={locked}>
            <option value="">默认（none）</option>
            {["none", "x-real-ip", "x-forwarded-for", "cf-connecting-ip"].map((value) =>
              <option key={value}>{value}</option>,
            )}
          </select>
        ) : (
          <input
            {...props}
            type={number ? "number" : "text"}
            min={number ? 1 : undefined}
            max={number ? (key === "SERVER_PORT" ? 65535 : 8) : undefined}
            placeholder={placeholder}
            readOnly={locked}
          />
        )}
      </label>
    );
  }
  return (
    <>
      <div className="panel">
        <Row name="手机入口" desc={data.origin}>
          <button className="secondary" onClick={edit}>
            编辑
          </button>
        </Row>
        <Row name="本机服务" desc={data.bind + ":" + data.port}>
          {data.ready ? "运行中" : "未启动"}
        </Row>
        <Row name="代理检查" desc="HTTPS 证书、服务标识和 WebSocket">
          <button className="textlink" onClick={check}>
            <RefreshCw size={15} />
            {status}
          </button>
        </Row>
        <Row name="Windows 防火墙" desc="按当前生效的监听地址和受信代理更新规则。">
          <button className="secondary shrink-0" disabled={busy} onClick={firewall}>
            重试授权
          </button>
        </Row>
      </div>
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          if (!changed.length) return;
          confirm(
            "保存并重启",
            "将更新 " + changed.join("、") + "。清空的项将被移除，重启将结束专用终端。",
            { op: "env", values: changes },
          );
        }}
      >
        <Title>监听与代理</Title>
        <div className="panel form env-fields p-5">
          {field("HOST", "监听地址", "127.0.0.1")}
          {field("SERVER_PORT", "服务端口", "3001")}
          {field("TRUSTED_PROXIES", "受信代理", "代理 IP 或 CIDR，以逗号分隔")}
          {field("CLIENT_IP_HEADER", "客户端 IP 头")}
          {field("TRUSTED_PROXY_HOPS", "代理跳数", "1")}
          {field("JMUX_ORIGIN_IP", "入口解析 IP", "可选，仅用于本机核验 HTTPS 域名，留空使用系统 DNS")}
        </div>
        <Title>命令行</Title>
        <div className="panel form p-5">
          <div className="cli-path">
            {field("JMUX_CLI_PATH", "CLI 搜索路径（可选）", "留空自动查找，多个目录以分号分隔")}
            <button
              className="secondary shrink-0"
              type="button"
              onClick={pickFolder}
              disabled={busy || picking || data.overrides.includes("JMUX_CLI_PATH")}
              title="将所选文件夹添加到搜索路径最前面"
            >
              <FolderOpen size={16} />选择文件夹
            </button>
          </div>
          {folderError && <p role="alert">{folderError}</p>}
          <p className="break-all">
            {data.codexExe
              ? `当前 Codex：${data.codexExe.replaceAll("/", "\\")}`
              : "未找到支持控制连接的 Codex。可输入或选择 codex.exe 所在文件夹。"}
          </p>
        </div>
        {data.overrides.length > 0 && (
          <p className="mt-4 break-all">启动环境覆盖　{data.overrides.join("、")}</p>
        )}
        <div className="flex justify-end mt-5">
          <button className="primary" disabled={busy || !changed.length}>保存环境变量并重启</button>
        </div>
      </form>
      <Title>当前路径</Title>
      <div className="panel">
        <Row name="环境文件 JMUX_ENV_FILE" desc={data.env.JMUX_ENV_FILE} />
        <Row name="数据目录 JMUX_DATA_DIR" desc={data.env.JMUX_DATA_DIR} />
        <Row name="数据库 DATABASE_PATH" desc={data.env.DATABASE_PATH} />
      </div>
      <Title>接入方式</Title>
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          const form = new FormData(ev.currentTarget);
          const read = (key: string) => String(form.get(key) ?? "").trim();
          confirm(
            "保存并重启",
            "请确认 frpc 的来源与路径可信。重启将结束专用终端。",
            {
              op: "tunnel",
              enabled: managed,
              values: ["path", "server", "port", "subdomain"].map(read),
              token: read("token"),
            },
          );
          const secret =
            ev.currentTarget.querySelector<HTMLInputElement>("[name=token]");
          if (secret) secret.value = "";
        }}
      >
        <div className="panel">
          {["使用已有 HTTPS 代理", "由 JMux 管理 frpc"].map((a, i) => (
            <button
              type="button"
              key={i}
              onClick={() => enable(i === 1)}
              className="radio"
            >
              <span className={managed === !!i ? "selected" : ""} />
              <div>
                <b>{a}</b>
                <p>
                  {i
                    ? "选择本机可信的 frpc.exe，由托盘负责启动和重连。"
                    : "使用现有入口转发到本机，无需额外进程。"}
                </p>
              </div>
            </button>
          ))}
          {managed && (
            <div className="p-5 form">
              <label>
                frpc 路径
                <input name="path" required defaultValue={t.path} />
              </label>
              <div className="flex gap-3">
                <label>
                  frps 地址
                  <input name="server" required defaultValue={t.server} />
                </label>
                <label>
                  控制端口
                  <input
                    type="number"
                    min="1"
                    max="65535"
                    name="port"
                    required
                    defaultValue={t.port || "7000"}
                  />
                </label>
              </div>
              <label>
                子域名
                <input name="subdomain" required defaultValue={t.subdomain} />
              </label>
              <label>
                访问令牌
                <input
                  type="password"
                  autoComplete="off"
                  name="token"
                  placeholder="留空仅复用相同配置的凭据"
                />
              </label>
            </div>
          )}
        </div>
        <div className="flex justify-between items-center mt-5">
          <p>{t.status}</p>
          <button className="primary">保存并重启</button>
        </div>
      </form>
    </>
  );
}
function App() {
  const [data, set] = useState<Snapshot>();
  const [page, go] = useState(0);
  const [popup, show] = useState<Popup>();
  const [error, fail] = useState("");
  const [notice, toast] = useState("");
  const [busy, lock] = useState(false);
  const [dark, theme] = useState(localStorage.theme === "dark");
  const [status, check] = useState("待检查");
  const [editing, edit] = useState(false);
  const [rp, setRp] = useState<string>();
  const [closeToTray, prefer] = useState(localStorage.closeToTray !== "0");
  const latest = useRef(0);
  const reload = useCallback(async () => {
    const id = ++latest.current;
    try {
      const next = await command<Snapshot>({ op: "status" });
      if (id !== latest.current) return;
      set(next);
      if (!next.ready) go(5);
    } catch (e) {
      if (id === latest.current) fail(String(e));
    }
  }, []);
  useEffect(() => {
    void reload();
    const timer = setInterval(() => {
      if (!document.hidden) void reload();
    }, 5000);
    void watchExit(() => show((current) => current ?? exitPopup())).catch((e) =>
      fail(String(e)),
    );
    return () => clearInterval(timer);
  }, [reload]);
  useEffect(() => {
    if (!notice) return;
    const id = setTimeout(() => toast(""), 3500);
    return () => clearTimeout(id);
  }, [notice]);
  function windowAction(action: "minimize" | "maximize" | "close" | "drag") {
    void command({ op: "window", action }).catch((e) => toast(String(e)));
  }
  function appearance() {
    localStorage.theme = dark ? "light" : "dark";
    theme(!dark);
  }
  const confirm = (title: string, body: ReactNode, request?: Request) => {
    fail("");
    show({ title, body, request });
  };
  const close = () => {
    if (!busy) {
      show(undefined);
      edit(false);
      fail("");
    }
  };
  const exit = () => {
    fail("");
    show((current) => current ?? exitPopup());
  };
  const review = needsReview(popup?.request);
  useEffect(() => {
    const request = popup?.request;
    if (!needsReview(request)) return;
    let active = true;
    command<string[]>({ op: "exitList" })
      .then((reviewed) => {
        if (active)
          show((current) =>
            current?.request === request && current
              ? { ...current, reviewed }
              : current,
          );
      })
      .catch((e) => {
        if (active) fail(String(e));
      });
    return () => {
      active = false;
    };
  }, [popup?.request]);
  useEffect(() => {
    if (status !== "已通过") return;
    const expire = setTimeout(() => check("待检查"), 60000);
    return () => clearTimeout(expire);
  }, [status]);
  const pending = useRef(false);
  async function perform(request: Request) {
    if (pending.current) return;
    const reviewed = popup?.request === request ? popup.reviewed : undefined;
    if (data?.ready && needsReview(request) && !reviewed) return;
    pending.current = true;
    lock(true);
    fail("");
    try {
      const result = await command<string>(request, reviewed);
      if (request.op === "check") check("已通过");
      if (request.op === "pause") check("待检查");
      show(undefined);
      edit(false);
      if (result) toast(result);
      await reload();
    } catch (e) {
      if (request.op === "check") check("检查失败");
      fail(String(e));
    } finally {
      pending.current = false;
      lock(false);
    }
  }
  function configure() {
    setRp(data?.rp ?? "");
    edit(true);
    fail("");
  }
  const shell = (
    <div
      className="bar"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && e.button === 0)
          windowAction("drag");
      }}
    >
      <IconButton
        icon={dark ? Sun : Moon}
        label="切换主题"
        action={appearance}
      />
      <span />
      <IconButton
        label="最小化"
        icon={Minus}
        action={() => windowAction("minimize")}
      />
      <IconButton
        label="最大化"
        icon={Square}
        action={() => windowAction("maximize")}
      />
      <IconButton
        label="关闭"
        icon={X}
        action={() => (closeToTray ? windowAction("close") : exit())}
        className="close"
      />
    </div>
  );
  if (!data)
    return (
      <div>
        {shell}
        <p className="p-6">{error || "正在连接本机服务…"}</p>
        {error && <button onClick={reload}>重试</button>}
      </div>
    );
  const { paused, devices, sessions, ready } = data;
  const act = () =>
    confirm(
      paused ? "恢复手机访问" : "暂停手机访问",
      paused
        ? "恢复后需使用原通行密钥重新登录。"
        : "将断开所有手机连接，作废待用配对码。本机任务和终端会继续运行。",
      { op: "pause", paused: !paused },
    );
  const pair = () =>
    paused
      ? act()
      : confirm("配对设备", <Pair close={close} reload={reload} />);
  function device(d: Device, full = false) {
    const tablet = /ipad|tablet/i.test(d.name);
    return (
      <button
        className={"deviceRow " + (full ? "full" : "")}
        key={d.id}
        onClick={() =>
          confirm(
            "设备详情",
            <>
              <Row name={d.name} desc={"绑定于 " + d.added}>
                <DeviceGlyph tablet={tablet} />
              </Row>
              <button
                className="danger mt-5"
                onClick={() =>
                  confirm(
                    "撤销设备",
                    "撤销后，" + d.name + " 将立即断开，再次访问需要重新配对。",
                    { op: "revoke", id: d.id },
                  )
                }
              >
                撤销此设备
              </button>
            </>,
          )
        }
      >
        <DeviceGlyph tablet={tablet} />
        <div className="grow text-left min-w-0">
          <b className="block truncate">{d.name}</b>
          <p>绑定于 {d.added}</p>
        </div>
        <ChevronRight size={16} className="faded" />
      </button>
    );
  }
  const rows = (
    <div className="panel sessionList">
      {sessions.length ? (
        sessions.map((s, i) => (
          <button
            className="session"
            key={i}
            onClick={() =>
              confirm(
                "会话详情",
                <>
                  <Row name={s.title} desc={s.provider} />
                  <Row name="工作目录" desc={s.cwd} />
                </>,
              )
            }
          >
            <Agent
              type={
                s.provider === "codex" ? 0 : s.provider === "claude" ? 1 : 2
              }
            />
            <div className="text-left min-w-0">
              <b className="block truncate">{s.title}</b>
              <p className="truncate">{s.cwd}</p>
            </div>
            <span className="provider">{s.provider}</span>
            <span className="state s0">
              <i />
              运行中
            </span>
            <span className="last" />
            <ChevronRight className="faded" size={16} />
          </button>
        ))
      ) : (
        <p className="p-6 text-center">暂无运行中的专用终端</p>
      )}
    </div>
  );
  const home = (
    <>
      <div className={"hero " + (paused ? "hold" : "")}>
        <Art />
        <div className="relative">
          <h2>
            <span className="signal">
              <i />
            </span>
            {paused
              ? "手机访问已暂停"
              : status === "已通过"
                ? "手机访问正常"
                : status === "检查失败"
                  ? "手机入口检查失败"
                  : "本机服务运行中"}
          </h2>
          <div className="url">
            <span className="truncate">{data.origin}</span>
            <IconButton
              label="复制地址"
              icon={Copy}
              action={() =>
                navigator.clipboard
                  .writeText(data.origin)
                  .then(() => toast("已复制手机访问地址"))
                  .catch(() => toast("请手动复制地址"))
              }
            />
          </div>
          <div className="flex gap-2">
            <button className="secondary" onClick={act}>
              {paused ? <Play size={15} /> : <Pause size={15} />}
              {paused ? "恢复访问" : "暂停访问"}
            </button>
            <button className="ghost" onClick={() => go(3)}>
              连接详情
              <ChevronRight size={15} />
            </button>
          </div>
        </div>
      </div>
      <Title link="管理设备" click={() => go(2)}>
        已配对设备 <em>{devices.length}</em>
      </Title>
      <div className="devices">
        {devices.slice(0, 2).map((d) => device(d))}
        {devices.length < 2 && (
          <button className="empty" onClick={pair}>
            <Plus size={17} />
            配对新设备
          </button>
        )}
      </div>
      <Title link="查看会话" click={() => go(1)}>
        本机会话 <em>{sessions.length}</em>
      </Title>
      {rows}
    </>
  );
  const setting = (i: number) => {
    const [n, d, key] = permissions[i];
    const on = data.flags[i];
    const inherited = data.overrides.includes(key);
    return (
      <Row key={n} name={n} desc={inherited ? key + " 由启动环境指定" : d}>
        <Toggle
          on={on}
          title={n}
          disabled={inherited || busy}
          click={() =>
            confirm(
              "更改访问权限",
              "确定" +
                (on ? "关闭" : "开启") +
                "「" +
                n +
                (i === 5 ? "」吗？下次启动时生效。" : "」吗？保存后立即生效。"),
              { op: "permission", index: i, value: !on },
            )
          }
        />
      </Row>
    );
  };
  const settings = (
    <>
      <div className="panel">
        <Row name="外观" desc="选择桌面窗口的配色">
          <button className="secondary" onClick={appearance}>
            {dark ? <Moon size={16} /> : <Sun size={16} />}
            {dark ? "深色" : "浅色"}
          </button>
        </Row>
        <Row name="登录后自动启动" desc="进入 Windows 后在托盘静默运行。">
          <Toggle
            title="登录后自动启动"
            on={data.startup}
            click={() => perform({ op: "startup" })}
          />
        </Row>
        <Row name="关闭时收起到托盘" desc="保持本机服务和手机连接。">
          <Toggle
            title="关闭时收起到托盘"
            on={closeToTray}
            click={() => {
              localStorage.closeToTray = closeToTray ? "0" : "1";
              prefer(!closeToTray);
            }}
          />
        </Row>
        {setting(5)}
        {setting(6)}
      </div>
      <Title>关于 JMux</Title>
      <div className="panel">
        <Row name={"Windows x64 · " + data.version} desc={data.tools} />
        <Row name="诊断报告" desc={"数据目录　" + data.dataDir}>
          <button
            className="secondary"
            onClick={() => perform({ op: "export" })}
          >
            导出报告
          </button>
        </Row>
      </div>
      <button className="danger mt-6" onClick={exit}>
        退出 JMux
      </button>
    </>
  );
  const form = (
    <form
      key={data.origin}
      className="form"
      onSubmit={(e) => {
        e.preventDefault();
        const fields = new FormData(e.currentTarget);
        const origin = String(fields.get("origin")).trim();
        const request: Request = {
          op: "origin",
          origin,
          rp: (rp ?? data.rp).trim(),
          port: Number(fields.get("port")),
        };
        if (ready)
          confirm(
            "保存并重启",
            "域名变更可能影响原有通行密钥。专用终端将结束。",
            request,
          );
        else void perform(request);
      }}
    >
      {!ready && (
        <>
          <p>{data.problem}</p>
          <p>
            {data.tools} · {data.dataDir}
          </p>
        </>
      )}
      <label>
        手机访问地址
        <input
          required
          type="url"
          name="origin"
          readOnly={data.overrides.includes("PUBLIC_ORIGIN")}
          defaultValue={data.origin}
          placeholder="https://"
          onChange={(e) => {
            if (data.overrides.includes("RP_ID")) return;
            try {
              setRp(new URL(e.target.value).hostname);
            } catch {
              setRp("");
            }
          }}
        />
      </label>
      <label>
        本机端口
        <input
          name="port"
          readOnly={data.overrides.includes("SERVER_PORT")}
          type="number"
          min="1"
          max="65535"
          defaultValue={data.port}
          required
        />
      </label>
      <label>
        通行密钥域名
        <input
          name="rp"
          readOnly={data.overrides.includes("RP_ID")}
          required
          value={rp ?? data.rp}
          onChange={(e) => setRp(e.target.value)}
        />
      </label>
      {data.overrides.length > 0 && (
        <p>启动环境覆盖　{data.overrides.join("、")}</p>
      )}
      <button className="primary w-full" disabled={busy}>
        保存并启动
      </button>
    </form>
  );
  return (
    <div className={"stage " + (dark ? "dark" : "")}>
      <div className="window">
        <aside>
          <div className="brand">
            <img src={logo} width="34" />
            JMux
          </div>
          <nav>
            {pages.map((p, i) => {
              const I = icons[i];
              return (
                <button
                  key={p}
                  disabled={!ready}
                  aria-label={p}
                  className={page === i ? "active" : ""}
                  onClick={() => {
                    go(i);
                    fail("");
                  }}
                >
                  <I size={19} />
                  <span>{p}</span>
                </button>
              );
            })}
          </nav>
          <div className="computer">
            <div className="pc">
              <Monitor size={19} />
              {ready && <i />}
            </div>
            <div className="min-w-0">
              <b className="block truncate">{data.computer}</b>
              <p>Windows x64</p>
            </div>
          </div>
        </aside>
        <div className="right">
          {shell}
          <main key={page}>
            <header>
              <h1>{ready ? pages[page] : "首次配置"}</h1>
              {ready && (page === 0 || page === 2) && (
                <button className="primary" onClick={pair}>
                  <Plus size={17} />
                  配对设备
                </button>
              )}
              {ready && page === 1 && (
                <button
                  className="secondary"
                  disabled={busy}
                  onClick={() => perform({ op: "openDesktop" })}
                >
                  <PanelsTopLeft size={16} />
                  打开共享桌面
                </button>
              )}
            </header>
            {error && !popup && !editing && (
              <p role="alert" className="mb-4">
                {error}
              </p>
            )}
            {!ready ? (
              <div className="panel p-6">{form}</div>
            ) : (
              [
                home,
                <>
                  <div className="panel">
                    <Row name={data.computer} desc={data.bind + ":" + data.port}>
                      {paused ? "手机访问已暂停" : "本机服务运行中"}
                    </Row>
                    <Row name="Codex 桌面" desc={data.desktopShared
                      ? "同一共享服务中的任务可按权限从手机操作。"
                      : "请在任务结束后完全退出 Codex，再点上方「打开共享桌面」。"}>
                      {data.desktopShared ? "共享已连接" : "未接入共享"}
                    </Row>
                  </div>
                  <Title>专用终端 <em>{sessions.length}</em></Title>
                  {rows}
                </>,
                <>
                  <div className="panel">
                    {devices.length ? (
                      devices.map((d) => device(d, true))
                    ) : (
                      <p className="p-6">还没有配对设备</p>
                    )}
                  </div>
                  <p className="mt-4">撤销单台设备后，其他设备仍可使用。</p>
                  <button className="secondary mt-5" onClick={act}>
                    {paused ? "恢复手机访问" : "暂停手机访问"}
                  </button>
                </>,
                <Environment
                  data={data}
                  firewall={() => void perform({ op: "firewall" })}
                  busy={busy}
                  edit={configure}
                  check={() => {
                    check("正在检查…");
                    void perform({ op: "check" });
                  }}
                  status={status}
                  confirm={confirm}
                />,
                <>
                  <div className="panel">
                    {permissions.slice(0, 5).map((_, i) => setting(i))}
                  </div>
                  <p className="mt-4">
                    权限仅可在本机更改。
                    {data.flags[4] ? "当前已强制只读。" : ""}
                    {data.overrides.length
                      ? "启动环境覆盖　" + data.overrides.join("、")
                      : ""}
                  </p>
                </>,
                settings,
              ][page]
            )}
          </main>
        </div>
        {(popup || editing) && (
          <Dialog title={popup?.title ?? "编辑入口"} close={close}>
            {popup?.body ?? form}
            {popup?.request?.op === "exit" && (
              <p className="mt-3">
                {data.flags[6] ? "将请求退出由 JMux 打开的 Codex 共享桌面。" : "ChatGPT 将保持运行。"}
              </p>
            )}
            {review && !popup?.reviewed && !error && (
              <p role="status">正在核对终端…</p>
            )}
            {review &&
              popup?.reviewed &&
              (popup.reviewed.length ? (
                <div className="exit-list">
                  <b>{`将结束 ${popup.reviewed.length} 个专用终端`}</b>
                  <ul>
                    {popup.reviewed.map((item) => (
                      <li key={item}>
                        <bdi>{item}</bdi>
                      </li>
                    ))}
                  </ul>
                </div>
              ) : (
                <p className="mt-3">没有正在运行的专用终端。</p>
              ))}
            {error && <p role="alert">{error}</p>}
            {popup?.request && (
              <div className="actions">
                <button className="secondary" disabled={busy} onClick={close}>
                  取消
                </button>
                <button
                  disabled={busy || (review && !popup.reviewed)}
                  className={
                    ["pause", "exit", "revoke"].includes(popup.request.op)
                      ? "destructive"
                      : "primary"
                  }
                  onClick={() => perform(popup.request!)}
                >
                  {popup.request.op === "exit"
                    ? "确认退出"
                    : review
                      ? "确认并重启"
                      : "确认"}
                </button>
              </div>
            )}
          </Dialog>
        )}
        {notice && (
          <div className="toast" role="status">
            {notice}
          </div>
        )}
      </div>
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
