// Image files, by name, as object URLs: from this browser, or from the sync server (the worker
// keeps what it fetches; worker/images.ts).
import { call } from "./rpc";

const images = new Map<string, Promise<string>>();

export function imageUrl(name: string): Promise<string> {
  let url = images.get(name);
  if (!url) {
    url = call("image", { name }).then((bytes) => {
      if (!bytes) throw new Error(`image ${name} isn't here`);
      return URL.createObjectURL(new Blob([bytes.slice().buffer as ArrayBuffer]));
    });
    url.catch(() => images.delete(name));
    images.set(name, url);
  }
  return url;
}
