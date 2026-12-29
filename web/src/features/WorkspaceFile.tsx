import { createContext, useContext, useLayoutEffect, useEffect, useRef, useState } from "react";
import { inWorkspace, leaf } from "./workspacePath";
import type { Translate } from "../app/shell";
import { taskBase, type View } from "../transport/task";
import { Panel } from "../design/kit";

export const DownloadEnabled = createContext(false);
const memoryLimit = 64 * 1024 * 1024;

export type FileContext = Pick<View, "remote"> & {
  id: string;
  attachment: string;
  cwd?: string;
  claudeBase?: string;
  browseRootId?: string;
  browseRoot?: string;
};
function endpoint(view: FileContext) {
  return view.claudeBase ? view.claudeBase + "/files" : taskBase(view) + "/file";
}
async function request(
  view: FileContext,
  path: string,
  signal?: AbortSignal,
  ticket = false,
  stream = false,
) {
  const { attachment, cwd, claudeBase } = view;
  if (view.remote && (ticket || stream || !inWorkspace(view.browseRootId ? view.browseRoot : cwd,path))) throw Error();
  const url = endpoint(view);
  const response = await fetch(url, {
    method: "POST",
    signal,
    cache: "no-store",
    redirect: "error",
    headers: {
      "Content-Type": "application/json",
      ...view.remote?.headers,
      ...(claudeBase ? {} : { "X-JMux-View": attachment }),
    },
    body: JSON.stringify({
      revision: view.remote?.revision,
      browseRootId: view.browseRootId,
      kind: "file",
      attachment,
      expectedRoot: cwd,
      path,
      download: ticket || stream,
      ticket,
    }),
  });
  if (response.status === 401 && !signal?.aborted)
    window.dispatchEvent(new Event("jmux:revoked"));
  if (!response.ok) throw Error();
  return response;
}

export function Download({
  view,
  path,
  t,
  verify = false,
}: {
  view: FileContext;
  verify?: boolean;
  path: string;
  t: Translate;
}) {
  const [status, set] = useState("");
  const active = useRef<AbortController | null>(null);
  useEffect(() => () => active.current?.abort(), [path, view.id, view.attachment]);

  async function save() {
    if (active.current) return;
    const c = new AbortController();
    active.current = c;
    set("busy");
    try {
      const { url, size } = await (
        await request(view, path, c.signal, true)
      ).json();
      if (
        typeof url !== "string" ||
        !/^\/api\/jmux\/downloads\/[0-9a-f-]{36}\/[a-zA-Z0-9._%-]+$/.test(url) ||
        decodeURIComponent(url.split("/").at(-1)!) !== leaf(path) ||
        !Number.isSafeInteger(size) || size < 0
      )
        throw Error();
      const link = document.createElement("a");
      link.download = leaf(path);
      if (verify) {
        if (size > memoryLimit) {
          set("large");
          return;
        }
        const res = await fetch(url, { signal: c.signal, cache: "no-store", redirect: "error" });
        if (res.status === 401 && !c.signal.aborted)
          window.dispatchEvent(new Event("jmux:revoked"));
        if (
          !res.body || res.status !== 200 ||
          res.headers.get("content-type") !== "application/octet-stream"
        )
          throw Error();
        const parts: BlobPart[] = [];
        const reader = res.body.getReader();
        let total = 0;
        while (true) {
          const { done, value } = await reader.read();
          if (done) break;
          total += value.byteLength;
          if (total > size) throw Error();
          parts.push(value.slice());
        }
        if (total !== size || c.signal.aborted) throw Error();
        const blob = new Blob(parts, { type: "application/octet-stream" });
        link.href = URL.createObjectURL(blob);
        window.setTimeout(() => URL.revokeObjectURL(link.href), 60000);
      } else link.href = url;
      if (c.signal.aborted) return;
      document.body.append(link);
      link.click();
      link.remove();
      set("");
    } catch {
      if (c.signal.aborted) set("");
      else {
        c.abort();
        set("error");
      }
    } finally {
      active.current = null;
    }
  }
  if (status === "busy") return (
    <button type="button" onClick={() => active.current?.abort()}>
      {t("取消下载", "Cancel download")}
    </button>
  );
  return (
    <button type="button" onClick={save}>
      {status === "large"
          ? t("超过 64 MiB，请用普通下载", "Use regular download above 64 MiB")
          : status === "error"
            ? t("重试下载", "Retry download")
            : verify
              ? t("校验下载", "Verified download")
              : t("下载", "Download")}
    </button>
  );
}

function canShare(file: File) {
  try {
    return typeof navigator.share === "function" && navigator.canShare?.({ files: [file] });
  } catch {
    return false;
  }
}

// Keep the authenticated transfer inside the page. Some Android browsers
// delegate APK links to a separate package downloader, even for blob: URLs.
function ArchiveDownload({
  view,
  path,
  size,
  t,
}: {
  view: FileContext;
  path: string;
  size: number;
  t: Translate;
}) {
  const [file, setFile] = useState<File>();
  const [received, setReceived] = useState<number>();
  const [error, fail] = useState("");
  const active = useRef<AbortController | null>(null);
  const [href, setHref] = useState("");
  useEffect(() => () => active.current?.abort(), []);
  useEffect(() => {
    if (!file) return;
    const url = URL.createObjectURL(file);
    setHref(url);
    return () => URL.revokeObjectURL(url);
  }, [file]);
  async function prepare() {
    if (active.current) return;
    const c = new AbortController();
    active.current = c;
    setReceived(0);
    fail("");
    let timeout: number | undefined;
    const arm = () => {
      window.clearTimeout(timeout);
      timeout = window.setTimeout(() => c.abort("timeout"), 30000);
    };
    try {
      arm();
      const { Zip, ZipPassThrough } = await import("fflate");
      const response = await request(view, path, c.signal, false, true);
      if (
        !response.body ||
        response.status !== 200 ||
        response.headers.get("content-type") !== "application/octet-stream"
      )
        throw Error();
      const name = leaf(path).replaceAll("\\", "_");
      const chunks: BlobPart[] = [];
      const zip = new Zip((err, chunk) => {
        if (err) throw err;
        chunks.push(chunk.slice());
      });
      const entry = new ZipPassThrough(name);
      zip.add(entry);
      const reader = response.body.getReader();
      let n = 0;
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        n += value.length;
        if (n > size) throw Error();
        entry.push(value);
        setReceived(n);
        arm();
      }
      if (n !== size) throw Error();
      entry.push(new Uint8Array(), true);
      zip.end();
      if (!c.signal.aborted)
        setFile(
          new File(chunks, name.replace(/\.apk$/i, ".zip"), {
            type: "application/zip",
          }),
        );
    } catch {
      if (c.signal.reason === "timeout")
        fail(t("接收超时，请重试", "Transfer timed out"));
      else if (!c.signal.aborted) {
        c.abort();
        fail(t("未收到完整文件，请重试", "Incomplete transfer. Retry."));
      }
    } finally {
      window.clearTimeout(timeout);
      active.current = null;
      setReceived(undefined);
    }
  }
  return (
    <div className="zip-transfer">
      {file && href ? (
        <>
          <small>
            {t(
              "已收齐，解压 ZIP 可得到原 APK",
              "Ready. Extract the ZIP to get the APK.",
            )}
          </small>
          <div className="file-actions">
            <a download={file.name} href={href}>
              {t("保存 ZIP", "Save ZIP")}
            </a>
            {canShare(file) && (
              <button
                type="button"
                onClick={async () => {
                  try {
                    await navigator.share({ files: [file] });
                  } catch (e) {
                    if ((e as Error).name !== "AbortError")
                      fail(
                        t(
                          "分享失败，请用保存 ZIP",
                          "Share failed. Save ZIP instead.",
                        ),
                      );
                  }
                }}
              >
                {t("分享 ZIP", "Share ZIP")}
              </button>
            )}
          </div>
        </>
      ) : received !== undefined ? (
        <>
          <progress value={received} max={size} />
          <span role="status">
            {(received / 1048576).toFixed(2)} / {(size / 1048576).toFixed(2)}{" "}
            MiB
          </span>
          <button type="button" onClick={() => active.current?.abort()}>
            {t("取消", "Cancel")}
          </button>
        </>
      ) : (
        <button type="button" onClick={prepare}>
          {t("打包为 ZIP 下载", "Download as ZIP")}
        </button>
      )}
      {error && <small role="alert">{error}</small>}
    </div>
  );
}

export function FileDownloads({
  view,
  path,
  t,
  size,
}: {
  view: FileContext;
  path: string;
  t: Translate;
  size?: number;
}) {
  if (!useContext(DownloadEnabled) || view.remote || size === undefined) return null;
  return (
    <>
      <div className="file-actions download-actions">
        <small>
          {size < 1024
            ? `${size} B`
            : size < 1048576
              ? `${(size / 1024).toFixed(1)} KiB`
              : `${(size / 1048576).toFixed(2)} MiB`}
        </small>
        <Download view={view} path={path} t={t} />
        {size <= memoryLimit && (
          <Download view={view} path={path} t={t} verify />
        )}
      </div>
      {/\.apk$/i.test(path) && size > 0 && size <= memoryLimit && (
        <ArchiveDownload key={path} view={view} path={path} size={size} t={t} />
      )}
    </>
  );
}

const previewLimit = 5 * 1024 * 1024;
type Preview = {
  size?: number;
  unavailable?: boolean;
  pdf?: Blob;
  content?: string;
  image?: string;
  failed?: boolean;
};
export function usePreview(
  { id, attachment, cwd, claudeBase, remote, browseRootId, browseRoot }: FileContext,
  path: string,
) {
  const [value, set] = useState<Preview>({});
  useEffect(() => {
    const c = new AbortController();
    let image: string | undefined;
    set({});
    if (!path) return;
    request({ id, attachment, cwd, claudeBase, remote, browseRootId, browseRoot }, path, c.signal)
      .then(async (response) => {
        const header = response.headers.get("x-jmux-download-size");
        const size = header !== null && /^\d+$/.test(header) && Number.isSafeInteger(Number(header)) ? Number(header) : undefined;
        if (response.headers.get("content-type") === "application/pdf") {
          const pdf = await response.blob();
          if (!c.signal.aborted) set(pdf.size > previewLimit ? {unavailable:true,size} : { pdf, size });
        } else if (
          /^image\/(png|jpeg|gif|webp)$/.test(
            response.headers.get("content-type") || "",
          )
        ) {
          const blob = await response.blob();
          if (!c.signal.aborted) {
            if (blob.size > previewLimit) { set({unavailable:true,size}); return; }
            image = URL.createObjectURL(blob);
            set({ image, size });
          }
        } else {
          const { content, previewUnavailable } = await response.json();
          if (previewUnavailable) {
            if (!c.signal.aborted) set({ unavailable: true, size });
            return;
          }
          if (typeof content !== "string") throw Error();
          if (!c.signal.aborted) set(new TextEncoder().encode(content).length > previewLimit ? {unavailable:true,size} : { content, size });
        }
      })
      .catch(() => {
        if (!c.signal.aborted) set({ failed: true });
      });
    return () => {
      c.abort();
      if (image) URL.revokeObjectURL(image);
    };
  }, [id, attachment, cwd, claudeBase, path, browseRootId, browseRoot]);
  return value;
}

export function ZoomImage({
  src,
  t,
  name,
  onError,
}: {
  src: string;
  t: Translate;
  name: string;
  onError?: () => void;
}) {
  const download = useContext(DownloadEnabled);
  const [open, show] = useState(false);
  const [zoom, set] = useState(1);
  const pinch = useRef(0);
  const pan = useRef<{ x: number; y: number } | null>(null);
  const viewport = useRef<HTMLDivElement>(null);
  const prior = useRef(1);
  useLayoutEffect(() => {
    const el = viewport.current;
    if (el) {
      const factor = Math.max(1, zoom) / Math.max(1, prior.current);
      el.scrollLeft =
        (el.scrollLeft + el.clientWidth / 2) * factor - el.clientWidth / 2;
      el.scrollTop =
        (el.scrollTop + el.clientHeight / 2) * factor - el.clientHeight / 2;
    }
    prior.current = zoom;
  }, [zoom]);
  function scale(n: number) {
    set(Math.min(8, Math.max(0.5, n)));
  }
  return (
    <>
      <button
        type="button"
        className="image-preview"
        aria-label={t("放大图片", "Enlarge image")}
        onClick={() => {
          set(1);
          show(true);
        }}
      >
        <img src={src} alt={name} onError={onError} />
      </button>
      {open && (
        <Panel
          label={t("图片预览", "Image preview")}
          className="image-viewer"
          close={() => show(false)}
        >
          <div className="zoom-actions">
            <button
              aria-label={t("缩小", "Zoom out")}
              onClick={() => scale(zoom / 1.5)}
            >
              −
            </button>
            <button
              aria-label={t("重置缩放", "Reset zoom")}
              onClick={() => set(1)}
            >
              {Math.round(zoom * 100)}%
            </button>
            <button
              aria-label={t("放大", "Zoom in")}
              onClick={() => scale(zoom * 1.5)}
            >
              ＋
            </button>
            {download && <a href={src} download={name}>
              {t("下载", "Download")}
            </a>}
            <button onClick={() => show(false)}>{t("关闭", "Close")}</button>
          </div>
          <div
            ref={viewport}
            className="zoom-scroll"
            onTouchStart={(e) => {
              const point = e.touches[0];
              pan.current = { x: point.clientX, y: point.clientY };
            }}
            onTouchMove={(e) => {
              const a = e.touches[0],
                b = e.touches[1];
              if (e.touches.length === 1) {
                if (pan.current)
                  e.currentTarget.scrollBy(
                    pan.current.x - a.clientX,
                    pan.current.y - a.clientY,
                  );
                pan.current = { x: a.clientX, y: a.clientY };
                return;
              }
              pan.current = null;
              if (e.touches.length !== 2) return;
              const distance = Math.hypot(
                a.clientX - b.clientX,
                a.clientY - b.clientY,
              );
              if (!pinch.current) pinch.current = distance / zoom;
              else scale(distance / pinch.current);
            }}
            onTouchEnd={() => (pinch.current = 0)}
            onTouchCancel={() => (pinch.current = 0)}
          >
            <img
              src={src}
              alt={name}
              style={{ width: `${zoom * 100}%`, height: `${zoom * 100}%` }}
              onDoubleClick={() => set(zoom === 1 ? 2 : 1)}
            />
          </div>
        </Panel>
      )}
    </>
  );
}
