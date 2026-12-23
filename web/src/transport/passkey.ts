export type Auth = {
  isAuthenticated: boolean;
  hasBoundDevices: boolean;
  deviceCount: number;
  rpId: string;
  user?: { id: number };
};
// Chromium 的 replaceState 不清理 userTypedURL，必须替换整个文档。
// 只在本标签页内一次性交接。浏览上下文名仅含密文，随机密钥不进入 URL；
// 新文档先销毁两端再解密。存储不可用时退回手工输入。
const slot = "jmux.ui.pair.once";
export async function takeCode(): Promise<string | null> {
  if (location.hash.startsWith("#/pair?")) {
    const value =
      location.pathname === "/"
        ? new URLSearchParams(location.hash.slice(7)).get("code")
        : null;
    history.replaceState(null, "", "/#/pair");
    try {
      if (value && value.length <= 512 && supported()) {
        const key = await crypto.subtle.generateKey(
          { name: "AES-GCM", length: 256 },
          true,
          ["encrypt"],
        );
        const iv = crypto.getRandomValues(new Uint8Array(12));
        const sealed = await crypto.subtle.encrypt(
          { name: "AES-GCM", iv },
          key,
          new TextEncoder().encode(value),
        );
        sessionStorage.setItem(
          slot,
          JSON.stringify([
            Date.now(),
            encode(await crypto.subtle.exportKey("raw", key)),
          ]),
        );
        window.name = slot + ":" + encode(iv.buffer) + ":" + encode(sealed);
      }
    } catch {
      window.name = "";
    }
    location.replace("/index.html#/pair");
    return null;
  }
  try {
    const saved = sessionStorage.getItem(slot);
    sessionStorage.removeItem(slot);
    if (!window.name.startsWith(slot + ":")) return "";
    const [, nonce, blob] = window.name.split(":");
    window.name = "";
    if (
      !saved ||
      location.pathname !== "/index.html" ||
      location.hash !== "#/pair"
    )
      return "";
    history.replaceState(null, "", "/#/pair");
    const [when, raw] = JSON.parse(saved);
    if (Date.now() - when > 15000) return "";
    const key = await crypto.subtle.importKey(
      "raw",
      decode(raw),
      "AES-GCM",
      false,
      ["decrypt"],
    );
    return new TextDecoder().decode(
      await crypto.subtle.decrypt(
        { name: "AES-GCM", iv: decode(nonce) },
        key,
        decode(blob),
      ),
    );
  } catch {
    return "";
  }
}
export function supported() {
  return (
    location.protocol === "https:" &&
    window.isSecureContext &&
    typeof PublicKeyCredential === "function" &&
    !!navigator.credentials
  );
}
const decode = (s: string) =>
  Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) =>
    c.charCodeAt(0),
  );
function encode(buf: ArrayBuffer | null) {
  return buf
    ? btoa(String.fromCharCode(...new Uint8Array(buf)))
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "")
    : null;
}
export async function authenticate(
  register: boolean,
  code: string,
  deviceName: string,
  signal: AbortSignal,
) {
  if (!supported()) throw Error();
  async function post(step: string, body: object) {
    const res = await fetch(
      `/api/auth/passkey/${register ? "register" : "login"}/${step}`,
      {
        method: "POST",
        redirect: "error",
        cache: "no-store",
        signal,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      },
    );
    if (!res.ok)
      throw Error(register && res.status === 403 ? "invalid" : "failure");
    return res.json();
  }
  const { options } = await post("options", register ? { code } : {});
  options.challenge = decode(options.challenge);
  if (register) options.user.id = decode(options.user.id);
  for (const item of options.excludeCredentials ??
    options.allowCredentials ??
    [])
    item.id = decode(item.id);
  const result = (await (register
    ? navigator.credentials.create({ publicKey: options, signal })
    : navigator.credentials.get({
        publicKey: options,
        signal,
      }))) as PublicKeyCredential | null;
  if (!result) throw Error();
  const r = result.response;
  const data =
    "attestationObject" in r
      ? {
          attestationObject: encode(
            (r as AuthenticatorAttestationResponse).attestationObject,
          ),
        }
      : assertion(r as AuthenticatorAssertionResponse);
  const response = {
    id: result.id,
    type: result.type,
    rawId: encode(result.rawId),
    clientExtensionResults: result.getClientExtensionResults(),
    response: { clientDataJSON: encode(r.clientDataJSON), ...data },
  };
  await post(
    "verify",
    register ? { code, deviceName, response } : { response },
  );
}
function assertion(r: AuthenticatorAssertionResponse) {
  return {
    authenticatorData: encode(r.authenticatorData),
    signature: encode(r.signature),
    userHandle: encode(r.userHandle),
  };
}
