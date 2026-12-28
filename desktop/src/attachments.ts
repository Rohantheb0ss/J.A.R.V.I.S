export type Attachment = { name: string; url: string; size: number; transient?: boolean; time?: string };
const LIMIT = 2 * 1024 * 1024;
const MIME = new Set(["image/png", "image/jpeg", "image/webp"]);

export const isImageType = (mime: string) => MIME.has(mime);

export function checkAttachmentBatch(items: { size: number }[]) {
  if (items.length > 3) throw new Error("Attach up to three images.");
  if (items.some(({ size }) => size === 0 || size > LIMIT))
    throw new Error("Each image must be nonempty and at most 2 MiB.");
  if (items.reduce((total, img) => total + img.size, 0) > 2 * LIMIT)
    throw new Error("Images must total 4 MiB or less.");
}

export async function readAttachments(files: File[]): Promise<Attachment[]> {
  return Promise.all(
    files.map((file, index) => {
      const mime =
        file.type ||
        (
          {
            png: "image/png",
            jpg: "image/jpeg",
            jpeg: "image/jpeg",
            webp: "image/webp",
          } as Record<string, string>
        )[file.name.split(".").pop()?.toLowerCase() ?? ""];
      if (!isImageType(mime)) throw new Error("Choose PNG, JPEG, or WebP images.");
      return new Promise<Attachment>((resolve, reject) => {
        const reader = new FileReader();
        const failed = () =>
          reject(
            new Error("An image could not be read. Try selecting it again."),
          );
        reader.onerror = failed;
        reader.onabort = failed;
        reader.onload = () => {
          if (typeof reader.result !== "string") return failed();
          resolve({
            name: file.name || `Image ${index + 1}`,
            url: reader.result,
            size: file.size,
          });
        };
        reader.readAsDataURL(file.slice(0, file.size, mime));
      });
    }),
  );
}
