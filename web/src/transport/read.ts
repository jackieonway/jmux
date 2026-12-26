export type Server = {
  platform?: string;
  providers?: Record<string, {available:boolean; kinds:string[]}>;
  bootId: string;
  serverVersion?: string;
  protocolVersion: number;
  assetRevision: string;
  capabilities: {
    tmuxDiscovery?: boolean;
    terminalRecovery?: boolean;
    claudeChat?: boolean;
    terminalWrite?: boolean;
    preferences?: boolean;
    taskWrite?: boolean;
    upload?: boolean;
    approval?: boolean;
  };
};
export async function read<T>(path: string, signal: AbortSignal): Promise<T> {
  const response = await fetch(path, {
    cache: "no-store",
    signal,
    redirect: "error",
  });
  if (response.status === 401 && !signal.aborted)
    window.dispatchEvent(new Event("jmux:revoked"));
  if (!response.ok) throw Error();
  const data = await response.json();
  signal.throwIfAborted();
  return data;
}
