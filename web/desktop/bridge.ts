import { Channel, invoke } from "@tauri-apps/api/core";

export type Device = { id: string; name: string; added: string };
export type Session = { title: string; provider: string; cwd: string };
export type Project = {
  id: string;
  host: string;
  path: string;
  level: number;
  available: boolean;
};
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
  overrides: string[];
  dataDir: string;
  desktopAuto: boolean;
  tunnel: {
    enabled: boolean;
    path: string;
    server: string;
    port: string;
    subdomain: string;
    status: string;
  };
};
export type FolderPage = {
  drives?: string[];
  home: string;
  current?: string;
  rootId?: string;
  directoryId?: string;
  entries?: { path: string; name: string }[];
  hasMore?: boolean;
};
export type Ticket = { code: string; image: string; expires: number };
export type Projects = {
  roots: string[];
  remote: Project[] | null;
  wholeDrives: boolean;
};
export type Request =
  | {
      op:
        | "status"
        | "projects"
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
  | { op: "browse"; params: Record<string, string> }
  | { op: "remote"; id: string; level: number; previous: number }
  | { op: "roots"; roots: string[]; directoryId?: string; rootId?: string }
  | { op: "origin"; origin: string; rp: string; port: number }
  | { op: "permission"; index: number; value: boolean }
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
