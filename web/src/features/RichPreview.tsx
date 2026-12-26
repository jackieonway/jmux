import { useEffect, useMemo, useRef, useState } from "react";
import type { PDFDocumentProxy, RenderTask } from "pdfjs-dist";
import type { Translate } from "../app/shell";

export function HtmlPreview({ content, t }: { content: string; t: Translate }) {
  const [source, toggle] = useState(false);
  const [full, setFull] = useState(false);
  // srcdoc normally resolves #fragment against the host URL, which the
  // opaque sandbox origin cannot put into its own History API.
  const html = useMemo(
    () =>
      `<!doctype html><meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'">
    <meta name="referrer" content="no-referrer">
    <script>
      for(const method of ['replaceState','pushState']){
        const native=history[method].bind(history);
        history[method]=(state,title,url)=>native(state,title,typeof url==='string' && url.startsWith('#')?'about:srcdoc'+url:url);
      }
    </script>` + content,
    [content],
  );
  return (
    <div className={full ? "rich-preview html-full" : "rich-preview"}>
      <div className="file-actions">
        <button type="button" onClick={() => toggle(!source)}>
          {source ? t("查看效果", "Preview") : t("查看源码", "Source")}
        </button>
        <button type="button" onClick={() => setFull(!full)}>
          {full
            ? t("退出全屏", "Exit fullscreen")
            : t("全屏预览", "Fullscreen")}
        </button>
      </div>
      {source ? (
        <pre className="document-content">{content}</pre>
      ) : (
        <iframe
          sandbox="allow-scripts"
          title={t("HTML 效果预览", "HTML preview")}
          referrerPolicy="no-referrer"
          srcDoc={html}
        />
      )}
    </div>
  );
}

const useMainThread =
  typeof Worker === "undefined" || !("withResolvers" in Promise);

export function PdfPreview({ file, t }: { file: Blob; t: Translate }) {
  const [doc, setDoc] = useState<PDFDocumentProxy>();
  const [page, go] = useState(1);
  const [zoom, scale] = useState(1);
  const [error, fail] = useState("");
  const [attempt, retry] = useState(0);
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let cancelled = false,
      destroy: (() => void) | undefined;
    setDoc(undefined);
    go(1);
    fail("");
    // A number of Android WebViews predate Promise.withResolvers. The
    // legacy PDF.js build still calls it when creating the document task.
    if (!("withResolvers" in Promise)) {
      Object.defineProperty(Promise, "withResolvers", {
        configurable: true,
        writable: true,
        value() {
          let resolve!: (value: unknown) => void,
            reject!: (reason?: unknown) => void;
          const promise = new Promise((yes, no) => {
            resolve = yes;
            reject = no;
          });
          return { promise, resolve, reject };
        },
      });
    }
    Promise.all([
      import("pdfjs-dist/legacy/build/pdf.mjs"),
      import("pdfjs-dist/legacy/build/pdf.worker.min.mjs?url"),
      file.arrayBuffer(),
    ])
      .then(async ([pdf, worker, data]) => {
        if (cancelled) return;
        pdf.GlobalWorkerOptions.workerSrc = worker.default;
        // In older engines the worker would lack the page's compatibility
        // APIs. Preload PDF.js's own main-thread handler instead.
        if (useMainThread || attempt > 0) {
          await import(/* @vite-ignore */ worker.default);
          if (cancelled) return;
        }
        const task = pdf.getDocument({
          data,
          useWasm: false,
          isOffscreenCanvasSupported: false,
          isImageDecoderSupported: false,
          maxImageSize: 16777216,
        });
        destroy = () => void task.destroy();
        const loaded = await task.promise;
        if (!cancelled) setDoc(loaded);
      })
      .catch((err) => {
        if (cancelled) return;
        if (attempt === 0 && !useMainThread) retry(1);
        else fail(`PDF-OPEN · ${err?.name || "Error"}`);
      });
    return () => {
      cancelled = true;
      destroy?.();
    };
  }, [file, attempt]);
  useEffect(() => {
    if (!doc) return;
    let cancelled = false,
      render: RenderTask | undefined;
    doc
      .getPage(page)
      .then(async (item) => {
        const el = canvas.current;
        if (cancelled || !el) return;
        const { width, height } = item.getViewport({ scale: 1 });
        const viewport = item.getViewport({
          scale: Math.min(
            (1200 * zoom) / width,
            3200 / Math.max(width, height),
          ),
        });
        el.width = viewport.width;
        el.height = viewport.height;
        render = item.render({ canvas: el, viewport });
        await render.promise;
        if (!cancelled) el.dataset.rendered = String(page);
      })
      .catch((err) => {
        if (cancelled) return;
        if (attempt === 0 && !useMainThread) retry(1);
        else fail(`PDF-PAGE · ${err?.name || "Error"}`);
      });
    return () => {
      cancelled = true;
      render?.cancel();
    };
  }, [doc, page, zoom, attempt]);
  if (error)
    return (
      <div role="alert">
        {t("PDF 暂时无法显示。", "Cannot display PDF. Download to open.")}
        <small>{error}</small>
        <button type="button" onClick={() => retry((n) => n + 1)}>
          {t("重新加载", "Retry")}
        </button>
      </div>
    );
  if (!doc) return <p>{t("正在打开 PDF…", "Opening PDF…")}</p>;
  return (
    <div className="rich-preview">
      <div className="file-actions">
        <button disabled={page === 1} onClick={() => go(page - 1)}>
          {t("上一页", "Previous")}
        </button>
        <span>
          {page} / {doc.numPages}
        </span>
        <button disabled={page === doc.numPages} onClick={() => go(page + 1)}>
          {t("下一页", "Next")}
        </button>
        <button
          aria-label={t("缩小 PDF", "Zoom out")}
          disabled={zoom <= 1}
          onClick={() => scale(zoom - 0.5)}
        >
          −
        </button>
        <button
          aria-label={t("放大 PDF", "Zoom in")}
          disabled={zoom >= 3}
          onClick={() => scale(zoom + 0.5)}
        >
          ＋
        </button>
      </div>
      <div className="pdf-page" key={page}>
        <canvas ref={canvas} style={{ width: `${zoom * 100}%` }} />
      </div>
    </div>
  );
}
