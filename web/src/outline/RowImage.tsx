// The picture of an image row: from this browser, or fetched from the sync server.
import { useEffect, useState } from "preact/hooks";
import { imageUrl } from "../core/images";
import { t } from "../i18n";

export function RowImage({ name, text }: { name: string; text: string }) {
  const [src, setSrc] = useState<string>();
  const [missing, setMissing] = useState(false);
  useEffect(() => {
    let live = true;
    setMissing(false);
    imageUrl(name).then(
      (url) => live && setSrc(url),
      () => live && setMissing(true),
    );
    return () => {
      live = false;
    };
  }, [name]);
  return <img class="image" src={src} alt={missing ? `${text} (${t("image.missing")})` : text} />;
}
