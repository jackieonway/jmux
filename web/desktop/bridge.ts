import { Channel, invoke } from "@tauri-apps/api/core";

export type Device = { id: string; name: string; added: string };
export type Session = { title: string; provider: string; cwd: string };
export type Snapshot = {
  ready: boolean;
  problem: string;
  computer: string;
  version: string;
  origin: string;
  rp: string;
  port: number;
  bind: string;
  paused: boolean;
  devices: Device[];
  sessions: Session[];
  flags: boolean[];
  startup: boolean;
  tools: string;
  codexExe: string | null;
  desktopShared: boolean;
  overrides: string[];
  dataDir: string;
  env: Record<string, string>;
  tunnel: {
    enabled: boolean;
    path: string;
    server: string;
    port: string;
    subdomain: string;
    status: string;
  };
};
export type Ticket = { code: string; image: string; expires: number };
export type Request =
  | {
      op:
        | "status"
        | "pickCliFolder"
        | "firewall"
        | "pair"
        | "cancel"
        | "ticket"
        | "check"
        | "export"
        | "startup"
        | "openDesktop"
        | "exitList"
        | "exit";
    }
  | { op: "watchExit"; channel: Channel<void> }
  | { op: "window"; action: "minimize" | "maximize" | "close" | "drag" }
  | { op: "pause"; paused: boolean }
  | { op: "revoke"; id: string }
  | { op: "origin"; origin: string; rp: string; port: number }
  | { op: "permission"; index: number; value: boolean }
  | { op: "env"; values: Record<string, string> }
  | { op: "tunnel"; enabled: boolean; values: string[]; token: string };
export function command<T = void>(
  request: Request,
  reviewed?: string[],
): Promise<T> {
  return invoke<T>("desktop", { request, reviewed });
}

export function watchExit(onExit: () => void) {
  return command({ op: "watchExit", channel: new Channel<void>(onExit) });
}
