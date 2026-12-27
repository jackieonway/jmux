import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import { read } from "../transport/read";
type Usage = { usedBytes?: number; totalBytes?: number; usedPercent?: number };
type Quota = {
  state: string;
  reason?: string;
  capturedAt?: number;
  windows?: {
    id: string;
    windowMinutes?: number;
    period?: string;
    usedPercent?: number;
    expired?: boolean;
    exhausted?: boolean;
    resetsAt?: number;
  }[];
};
type Sample = {
  generatedAt?: number;
  terminals?: { active?: number; limit?: number; codex?: boolean; claude?: boolean };
  quotas?: { codex?: Quota; claude?: Quota };
  system?: {
    cpu?: { usagePercent?: number };
    memory?: Usage;
    disks?: (Usage & { id: string })[];
    network?: { rxBytesPerSecond?: number; txBytesPerSecond?: number };
    uptimeSeconds?: number;
    environment?: string;
  };
};
const valid = (n?: number): n is number =>
  typeof n === "number" && Number.isFinite(n) && n >= 0;
const stamp = (n?: number): n is number => valid(n) && n >= 1e11 && n < 1e14;
function codexNotice(reason: string | undefined, t: Translate) {
  switch (reason) {
    case "provider_no_account":
      return [
        t("请在服务商后台查看额度", "Check your provider’s usage dashboard"),
        t("当前服务无需 OpenAI 登录，Codex 未关联可查询额度的 OpenAI 账号。",
          "This provider does not require OpenAI sign-in. Codex has no linked OpenAI account to check."),
      ];
    case "provider_account":
      return [
        t("请在服务商后台查看额度", "Check your provider’s usage dashboard"),
        t("当前认证方式无法通过 Codex 查询额度。", "Codex cannot read quotas with this authentication method."),
      ];
    case "login_required":
      return [
        t("需要登录 Codex", "Codex sign-in required"),
        t("请在运行 JMux 的电脑上登录 Codex，然后刷新。", "Sign in to Codex on the JMux host, then refresh."),
      ];
    case "access_denied":
      return [
        t("额度查询被拒绝", "Quota access denied"),
        t("请向服务商确认账号的额度查询权限。", "Check quota access with your provider."),
      ];
    case "authentication_failed":
      return [
        t("额度查询认证失败", "Quota authentication failed"),
        t("请在运行 JMux 的电脑上检查 Codex 登录状态和服务商设置。", "Check Codex sign-in and provider settings on the JMux host."),
      ];
    case "untrusted_endpoint":
      return [
        t("无法确认控制端点归属", "Control endpoint could not be verified"),
        t("请检查 Codex 与 JMux 的运行用户及本机控制目录权限。", "Check the users running Codex and JMux and the control directory permissions."),
      ];
    case "offline":
      return [
        t("控制服务离线", "Control service offline"),
        t("请检查本机 Codex App Server 是否运行，然后刷新。", "Check that Codex App Server is running on the host, then refresh."),
      ];
    case "timeout":
      return [t("额度查询超时", "Quota request timed out"), t("请稍后刷新。", "Refresh in a moment.")];
    case "unsupported":
      return [
        t("控制端不支持额度查询", "Quota queries unavailable"),
        t("请检查本机 Codex 版本和控制端点设置。", "Check the Codex version and control endpoint settings on the host."),
      ];
    case "no_windows":
      return [t("当前服务未提供额度窗口", "No quota windows reported"), t("请在服务商后台查看用量。", "Check usage with your provider.")];
    case "source_error":
      return [t("无法读取额度", "Could not read quota"), t("请检查本机 Codex 状态并刷新。", "Check Codex on the host and refresh.")];
  }
}

export function Status({ t, active }: { t: Translate; active: boolean }) {
  const [data, save] = useState<Sample>(),
    [now, tick] = useState(Date.now),
    [revision, reload] = useState(0),
    [error, fail] = useState(false);
  useEffect(() => {
    if (!active) return;
    const c = new AbortController();
    let busy = false;
    async function load() {
      if (document.hidden || busy) return;
      busy = true;
      try {
        const sample = await read<Sample>("/api/jmux/status",
          AbortSignal.any([c.signal, AbortSignal.timeout(10000)]));
        if (!sample || typeof sample !== "object") throw Error();
        save(sample);
        fail(false);
        tick(Date.now());
      } catch {
        if (!c.signal.aborted) fail(true);
      } finally {
        busy = false;
      }
    }
    void load();
    const clock = setInterval(() => tick(Date.now()), 1000),
      refresh = setInterval(load, 30000);
    document.addEventListener("visibilitychange", load, { signal: c.signal });
    return () => {
      clearInterval(clock);
      clearInterval(refresh);
      c.abort();
    };
  }, [active, revision]);
  const unknown = t("未知", "Unknown"),
    expired = t("已过期", "Expired");
  const date = (n?: number) =>
    stamp(n)
      ? new Date(n).toLocaleString(document.documentElement.lang, {
          hour12: false,
        })
      : unknown;
  const bytes = (n?: number) => {
    if (!valid(n)) return unknown;
    const i = Math.min(4, Math.floor(Math.log2(Math.max(1, n)) / 10));
    return (
      (n / 1024 ** i).toFixed(1) + " " + ["B", "KiB", "MiB", "GiB", "TiB"][i]
    );
  };
  const duration = (seconds: number) => {
    const n = Math.floor(seconds);
    const parts = [[Math.floor(n / 86400), t("天", "d")], [Math.floor(n % 86400 / 3600), t("小时", "h")], [Math.floor(n % 3600 / 60), t("分", "m")], [n % 60, t("秒", "s")]] as const;
    return parts.filter(([value]) => value > 0).map(([value, unit]) => `${value}${unit}`).join(" ") || `0${t("秒", "s")}`;
  };
  const quotaDuration = (minutes: number) => {
    const n = Math.max(0, Math.ceil(minutes));
    return `${Math.floor(n / 1440)}${t("天", "d")} ${Math.floor(n % 1440 / 60)}${t("小时", "h")} ${n % 60}${t("分", "m")}`;
  };
  const stale = (n: number | undefined, age: number) =>
    !stamp(n) || now - n > age || n - now > 60000;
  const old = error || stale(data?.generatedAt, 60000),
    sys = data?.system;
  const alerts: { rank: number; id: string; message: string }[] = [];
  function meter(
    id: string,
    name: string,
    value?: number,
    outdated = old,
    exhausted = false,
    detail = "",
  ) {
    const rank =
      outdated || !valid(value)
        ? 0
        : exhausted || value >= 100
          ? 3
          : value >= 90
            ? 2
            : 0;
    const text = outdated
      ? expired
      : !valid(value)
        ? unknown
        : rank === 3
          ? t("已用尽", "Exhausted")
          : rank
            ? t("临界", "Critical")
            : t("正常", "Normal");
    if (rank) alerts.push({ rank, id, message: name + " · " + text });
    return (
      <article className="card" key={id} id={id} tabIndex={-1}>
        <h2>{name}</h2>
        <strong
          data-state={
            rank
              ? "error"
              : text === expired
                ? "wait"
                : !valid(value)
                  ? "unknown"
                  : "run"
          }
        >
          {text}
        </strong>
        {!outdated && valid(value) && (
          <>
            <span className="float-right">{value.toFixed(1)}%</span>
            <progress
              aria-label={name}
              max={100}
              value={Math.min(100, value)}
            />
          </>
        )}
        {detail && <p>{detail}</p>}
      </article>
    );
  }
  const quota = ["claude", "codex"].map((key) => {
    const q = data?.quotas?.[key as "codex" | "claude"];
    const name = key === "codex" ? "Codex" : "Claude";
    if (q?.state !== "ok" || !Array.isArray(q.windows) || !q.windows.length) {
      const notice = key === "codex" && codexNotice(q?.reason, t);
      if (notice) return (
        <article key={key} className="card">
          <strong>{name} · {notice[0]}</strong>
          <p>{notice[1]}</p>
        </article>
      );
      return (
        <article key={key} className="card">
          {name} · {q?.state === "disabled" ? t("未启用", "Disabled")
            : q?.state === "unauthorized" ? t("未获授权", "Not authorized")
            : q?.state === "unsupported" ? t("未提供配额", "Quota unavailable")
            : q?.state === "unreadable" ? t("来源异常", "Source error") : unknown}
        </article>
      );
    }
    return (
      <div key={key} className="fields">
        <small>
          {name} · {date(q.capturedAt)}
        </small>
        {q.windows.map((w, i) =>
          meter(
            key + i,
            name +
              " · " +
              (valid(w.resetsAt)
                ? quotaDuration((w.resetsAt - now) / 60000)
                : valid(w.windowMinutes) ? quotaDuration(w.windowMinutes) : w.period || w.id),
            w.usedPercent,
            error || stale(q.capturedAt, 900000) ||
              w.expired ||
              (valid(w.resetsAt) && w.resetsAt <= now),
            w.exhausted,
            t("重置", "Resets") + " · " + date(w.resetsAt),
          ),
        )}
      </div>
    );
  });
  const usage = (u?: Usage) =>
    old ? "" : bytes(u?.usedBytes) + " / " + bytes(u?.totalBytes);
  const disks = Array.isArray(sys?.disks) ? sys.disks : [];
  const resources = [
    meter("cpu", "CPU", sys?.cpu?.usagePercent),
    meter(
      "memory",
      t("内存", "Memory"),
      sys?.memory?.usedPercent,
      old,
      false,
      usage(sys?.memory),
    ),
    ...(disks.length
      ? disks.map((d, i) =>
          meter(
            "disk" + i,
            t("磁盘", "Disk") + " · " + d.id,
            d.usedPercent,
            old,
            false,
            valid(d.usedBytes) && valid(d.totalBytes) ? usage(d) : "",
          ),
        )
      : [meter("disk", t("磁盘", "Disk"))]),
  ];
  const terminals = data?.terminals;
  const occupied = terminals?.active, limit = terminals?.limit;
  const known = valid(occupied) && Number.isSafeInteger(occupied) &&
    valid(limit) && Number.isSafeInteger(limit) && limit > 0;
  const capacity = terminals && meter(
    "capacity", t("终端容量", "Capacity"),
    known ? 100 * occupied / limit : undefined, old, false,
    known && !old ? `${occupied} / ${limit}` : "",
  );
  const detected = (found?: boolean) => old ? expired
    : typeof found !== "boolean" ? unknown
    : found ? t("已检测到", "Detected") : t("未找到", "Not found");
  const alert = alerts.sort((a, b) => b.rank - a.rank)[0];
  const rate = (v?: number) => (valid(v) ? bytes(v) + "/s" : unknown);
  return (
    <main className="fields metrics p-4">
      <div className="sample">
        {t("采样", "Sample")} · {date(data?.generatedAt)}{" "}
        <button onClick={() => reload(revision + 1)}>
          {t("刷新", "Refresh")}
        </button>
      </div>
      {error && <p role="alert">{t("无法刷新", "Refresh failed")}</p>}
      {alert && (
        <button
          className="card"
          data-state="error"
          onClick={() => {
            const el = document.getElementById(alert.id);
            el?.focus();
            el?.scrollIntoView({ block: "center" });
          }}
        >
          {alert.message} →
        </button>
      )}
      {!data ? (
        <p>{unknown}</p>
      ) : (
        <>
          <h2>
            {t("系统", "System")} · {sys?.environment || unknown}
          </h2>
          <small>
            {t("运行时间", "Uptime")} ·{" "}
            {old
              ? expired
              : valid(sys?.uptimeSeconds)
                ? duration(sys.uptimeSeconds)
                : unknown}
          </small>
          <div className="resources">{resources}</div>
          <article className="card">
            <h2>{t("网络", "Network")}</h2>
            {old ? (
              expired
            ) : (
              <p>
                ↓ {rate(sys?.network?.rxBytesPerSecond)} · ↑{" "}
                {rate(sys?.network?.txBytesPerSecond)}
              </p>
            )}
          </article>
          {terminals && <>
            <h2>{t("专用终端", "Dedicated terminals")}</h2>
            {capacity}
            <article className="card">
              <h2>{t("命令行工具", "Command line tools")}</h2>
              <p>Codex · {detected(terminals.codex)}</p>
              <p>Claude · {detected(terminals.claude)}</p>
            </article>
          </>}
          {data.quotas && <>
            <h2>{t("配额窗口", "Quota windows")}</h2>
            {quota}
          </>}
        </>
      )}
    </main>
  );
}
