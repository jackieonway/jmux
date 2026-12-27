export type Server = {
  platform?: string;
  providers?: Record<string, {available:boolean; kinds:string[]}>;
  bootId: string;
  serverVersion?: string;
  protocolVersion: number;
  assetRevision: string;
  capabilities: {
    contractVersion?: number;
    workspaceMode?: "configured" | "account";
    taskRead?: boolean;
    taskTerminal?: boolean;
    taskModels?: boolean;
    taskGoal?: boolean;
    taskArchive?: boolean;
    codexControl?: boolean;
    remoteCodex?: boolean;
    fileRead?: boolean;
    download?: boolean;
    quota?: boolean;
    notifications?: boolean;
    mirrorRead?: boolean;
    tmuxDiscovery?: boolean;
    terminalRecovery?: boolean;
    claudeChat?: boolean;
    claudeHistory?: boolean;
    terminalWrite?: boolean;
    preferences?: boolean;
    taskWrite?: boolean;
    upload?: boolean;
    approval?: boolean;
  };
};
// Only legacy responses infer support from the platform. A versioned server
// must advertise each feature, including on reconnect after an upgrade.
export function normalizeServer(server: Server): Server {
  const c = server.capabilities;
  const legacy = c.contractVersion === undefined && server.platform !== "windows";
  const enabled = (v?: boolean) => v === true || (v === undefined && legacy);
  return {...server, capabilities: {...c,
    taskRead: enabled(c.taskRead),
    taskTerminal: enabled(c.taskTerminal),
    taskModels: enabled(c.taskModels),
    taskGoal: enabled(c.taskGoal),
    taskArchive: enabled(c.taskArchive),
    taskWrite: enabled(c.taskRead) && c.taskWrite === true,
    codexControl: enabled(c.codexControl),
    remoteCodex: c.remoteCodex === true,
    fileRead: enabled(c.fileRead),
    download: enabled(c.fileRead) && (c.download === true || (c.download === undefined && server.platform !== "windows")),
    quota: enabled(c.quota),
    notifications: enabled(c.notifications),
    mirrorRead: enabled(c.mirrorRead ?? (legacy ? c.tmuxDiscovery : undefined)),
    claudeChat: enabled(c.claudeChat),
    claudeHistory: c.claudeHistory === true || enabled(c.claudeChat),
  }};
}

// CLI presence is required only for launching an independent terminal.
// An existing control server may support tasks even without a CLI on PATH.
export function canStartTask(server: Server) {
  const c = server.capabilities;
  return c.taskRead === true && c.taskWrite === true && c.codexControl === true
    && (c.contractVersion === undefined || server.providers?.codex?.kinds?.includes("codex") === true);
}

export function hasTerminal(server: Server, cli: string) {
  const provider = server.providers?.[cli];
  if (!provider) return server.capabilities.contractVersion === undefined && server.platform !== "windows";
  return provider.available === true && provider.kinds?.includes("terminal");
}

export async function read<T>(path: string, signal: AbortSignal, headers?: HeadersInit): Promise<T> {
  const response = await fetch(path, {
    headers,
    cache: "no-store",
    signal,
    redirect: "error",
  });
  if (response.status === 401 && !signal.aborted)
    window.dispatchEvent(new Event("jmux:revoked"));
  if (!response.ok) throw Object.assign(new Error(), { status: response.status });
  const data = await response.json();
  signal.throwIfAborted();
  return data;
}
