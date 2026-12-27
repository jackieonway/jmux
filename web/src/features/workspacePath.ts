// 解析仅用于选项、显示和本地链接。请求仍携带未经改写的 expectedRoot，由服务端按句柄授权。
export const windowsPath = (value?: string) =>
  !!value && /^[A-Za-z]:[\\/]/.test(value);
export const leaf = (value: string) =>
  value.split(/[\\/]/).filter(Boolean).at(-1) || "/";
export const slash = (value: string) => value.replaceAll("\\", "/");

export function windowsTarget(
  cwd: string,
  input: string,
  base = cwd,
  file = false,
): string | undefined {
  if (!windowsPath(cwd)) return;
  const root = slash(cwd).replace(/\/+$/, "");
  const raw = slash(input);
  if (raw.startsWith("/") || /[\x00-\x1f\x7f<>"|?*]/.test(raw)) return;
  const full = windowsPath(raw)
    ? raw
    : slash(base).replace(/\/+$/, "") + "/" + raw;
  const parts = full.split("/");
  const locked = root.split("/");
  if (locked.some((part, i) => parts[i]?.toLowerCase() !== part.toLowerCase()))
    return;
  const tail: string[] = [];
  for (let i = locked.length; i < parts.length; i++) {
    const part = parts[i]!;
    if (part === "." || !part) continue;
    if (part === "..") {
      if (!tail.length) return;
      tail.pop();
      continue;
    }
    if (file && i === parts.length - 1 && part === ".env") {
      tail.push(part);
      continue;
    }
    if (
      part.includes(":") ||
      /[. ]$/.test(part) ||
      /^(?:\.ssh|\.codex|\.claude|\.jmux|\.gnupg|\.aws|\.env)$/i.test(part)
    )
      return;
    tail.push(part);
  }
  const path =
    [...locked, ...tail].join("/") +
    (locked.length === 1 && !tail.length ? "/" : "");
  return cwd.includes("\\") ? path.replaceAll("/", "\\") : path;
}

export function parentPath(path: string, cwd: string) {
  if (windowsPath(cwd)) return windowsTarget(cwd, "..", path);
  if (path === "/") return;
  return path.slice(0, path.lastIndexOf("/")) || "/";
}

export function childPath(
  directory: string,
  name: string,
  cwd: string,
  file: boolean,
) {
  if (windowsPath(cwd)) return windowsTarget(cwd, name, directory, file);
  return name.startsWith("/")
    ? name
    : (directory === "/" ? "" : directory) + "/" + name;
}

// 远端文件操作只接受当前会话工作目录内的路径，服务端仍须按句柄校验。
export function inWorkspace(cwd: string | undefined, path: string | undefined) {
  if (!cwd || !path || /[\x00-\x1f\x7f]/.test(path)) return false;
  if (windowsPath(cwd)) return windowsPath(path) && !!windowsTarget(cwd, path, cwd, true);
  const root = cwd.replace(/\/+$/, "") || "/";
  return root.startsWith("/") && !/[\\]/.test(path) && !path.split("/").includes("..") &&
    (path === root || path.startsWith(root === "/" ? "/" : root + "/"));
}
