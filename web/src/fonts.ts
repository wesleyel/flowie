import plexRegular from "../../crates/flowie-app/assets/web-fonts/IBMPlexSans-Regular.otf?url";
import plexSemiBold from "../../crates/flowie-app/assets/web-fonts/IBMPlexSans-SemiBold.otf?url";
import plexBold from "../../crates/flowie-app/assets/web-fonts/IBMPlexSans-Bold.otf?url";
import plexItalic from "../../crates/flowie-app/assets/web-fonts/IBMPlexSans-Italic.otf?url";
import plexBoldItalic from "../../crates/flowie-app/assets/web-fonts/IBMPlexSans-BoldItalic.otf?url";
import monoRegular from "../../crates/flowie-app/assets/web-fonts/LiberationMono-Regular.ttf?url";
import symbols from "../../crates/flowie-app/assets/web-fonts/FlowieSymbols.ttf?url";

const BOOT_FONT_URLS = [plexRegular, plexSemiBold, plexBold, symbols];
const DEFERRED_FONT_URLS = [plexItalic, plexBoldItalic, monoRegular];

async function fetchFonts(urls: string[]): Promise<Uint8Array[]> {
  return Promise.all(
    urls.map(async (url) => {
      const res = await fetch(url);
      if (!res.ok) throw new Error(`Failed to fetch font ${url}: ${res.status}`);
      return new Uint8Array(await res.arrayBuffer());
    }),
  );
}

export function loadBootFonts(): Promise<Uint8Array[]> {
  return fetchFonts(BOOT_FONT_URLS);
}

export function loadDeferredFonts(): Promise<Uint8Array[]> {
  return fetchFonts(DEFERRED_FONT_URLS);
}
