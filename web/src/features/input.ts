export type Extras = {
  files?: File[];
  skills?: { id: string; name: string }[];
  model?: string;
  effort?: string;
};
export class Rejected extends Error {}
export function blockedTaskCommand(text: string, enabled?: boolean) {
  return !enabled && /^\/(goal|review|compact|clear)(?:\s|$)/.test(text.trimStart());
}
export function validFiles(files: File[]) {
  return (
    files.length <= 4 &&
    files.every(
      (f) =>
        f.size > 0 &&
        f.size <= 10 * 1024 * 1024 && f.name.length > 0 && f.name.length <= 255 && !/[\x00-\x1f\x7f\/\\]/.test(f.name),
    )
  );
}
export function validSkills(ids: string[]) {
  return ids.length <= 8 && new Set(ids).size === ids.length;
}
export function payload(data: object) {
  const body = JSON.stringify(data);
  if (new Blob([body]).size > 25 * 1024 * 1024) throw new Rejected("limit");
  return body;
}
export async function prepare(extra: Extras) {
  const { files = [], skills = [], model, effort } = extra;
  const skillIds = skills.map((s) => s.id);
  if (!validFiles(files) || !validSkills(skillIds)) throw new Rejected();
  const encoded = await Promise.all(
    files.map(
      (file) =>
        new Promise<{ name: string; mediaType: string; data: string }>((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () =>
            resolve({
              name: file.name,
              mediaType: file.type,
              data: String(reader.result).split(",")[1],
            });
          reader.onerror = () => reject(new Rejected());
          reader.readAsDataURL(file);
        }),
    ),
  );
  const images = encoded.filter(f => /^image\/(png|jpeg|gif|webp)$/.test(f.mediaType));
  const attachments = encoded.filter(f => !/^image\/(png|jpeg|gif|webp)$/.test(f.mediaType));
  return {
    ...(attachments.length ? { attachments } : {}),
    ...(model ? { model, effort: effort || undefined } : {}),
    ...(images.length ? { images } : {}),
    ...(skills.length ? { skillIds } : {}),
  };
}
