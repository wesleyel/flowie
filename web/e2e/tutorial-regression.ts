import { readFileSync } from "node:fs";
import { join } from "node:path";

export interface FontCoverage {
  name: string;
  codepoints: Set<number>;
}

export interface WebFontCoverage {
  bootUrls: string[];
  deferredUrls: string[];
  fonts: FontCoverage[];
  primarySans: FontCoverage;
  mono: FontCoverage;
  symbols: FontCoverage;
}

export interface BundledFontDiagnostics {
  totalNonAsciiGraphemes: number;
  bundledCovered: Array<{ grapheme: string; font: string }>;
  /**
   * Non-ASCII graphemes absent from bundled web-font files that rely on runtime
   * browser/platform font fallback. Reported for diagnostics only — final missing-glyph
   * verification must come from real browser rendering.
   */
  fallbackDependent: string[];
}

export interface PlaceholderAuditResult {
  unresolvedPlaceholders: string[];
  unexpectedBraces: string[];
  unstrippedDirectives: string[];
}

export interface SourceAuditEntry {
  locale: "en" | "zh-CN";
  lineCount: number;
  keyPlaceholders: string[];
  modPlaceholders: string[];
  dayPlaceholders: string[];
  ids: string[];
  links: string[];
  mirrors: string[];
  images: string[];
  placeholderAudit: PlaceholderAuditResult;
  bundledFontDiagnostics: BundledFontDiagnostics;
}

const ALLOWED_TEMPLATE_VARS = new Set([
  "date",
  "today",
  "tomorrow",
  "time",
  "datetime",
  "weekday",
]);

const INSERTION_PLACEHOLDER_RE = /\{\{(?:key:[^}]+|mod:[^}]+|day:[^}]+|global-capture|mcp-command)\}\}/g;
const BRACE_TOKEN_RE = /\{\{([^}]*)\}\}/g;
const UNSTRIPPED_DIRECTIVE_RE = /(?:\[(?:collapsed|expanded|star|unstar|done|open|unmirror|delete)\b|\[(?:kind|id|mirror|image|at|after|parent|index):|\(flowie:@)/g;

const GRAPHEME_SEGMENTER = new Intl.Segmenter("en", { granularity: "grapheme" });
const HAN_RE = /\p{Script=Han}/u;
const CJK_FULLWIDTH_PUNCT_RE = /[、。〈〉《》「」『』【】〔〕（）［］｛｝，．！？：；]/u;

/**
 * Parse Unicode BMP/full-Unicode codepoints from an SFNT (TTF/OTF) `cmap` table
 * (format 4 and format 12) for static bundled-font coverage diagnostics.
 */
export function parseSfntCmap(bytes: Uint8Array): Set<number> {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const numTables = view.getUint16(4, false);
  let cmapOffset = -1;
  let cmapLength = 0;

  for (let i = 0; i < numTables; i++) {
    const entry = 12 + i * 16;
    const tag = String.fromCharCode(
      bytes[entry]!,
      bytes[entry + 1]!,
      bytes[entry + 2]!,
      bytes[entry + 3]!,
    );
    if (tag === "cmap") {
      cmapOffset = view.getUint32(entry + 8, false);
      cmapLength = view.getUint32(entry + 12, false);
      break;
    }
  }
  if (cmapOffset < 0 || cmapOffset + cmapLength > bytes.byteLength) {
    throw new Error("Font binary does not contain a valid cmap table");
  }

  const codepoints = new Set<number>();
  const numSubtables = view.getUint16(cmapOffset + 2, false);
  for (let i = 0; i < numSubtables; i++) {
    const rec = cmapOffset + 4 + i * 8;
    const platformId = view.getUint16(rec, false);
    const encodingId = view.getUint16(rec + 2, false);
    if (platformId !== 0 && !(platformId === 3 && (encodingId === 1 || encodingId === 10))) {
      continue;
    }

    const subOffset = cmapOffset + view.getUint32(rec + 4, false);
    const format = view.getUint16(subOffset, false);

    if (format === 4) {
      const segCount = view.getUint16(subOffset + 6, false) / 2;
      const endCodesOffset = subOffset + 14;
      const startCodesOffset = endCodesOffset + 2 * segCount + 2;
      const idDeltaOffset = startCodesOffset + 2 * segCount;
      const idRangeOffsetPos = idDeltaOffset + 2 * segCount;

      for (let seg = 0; seg < segCount; seg++) {
        const endCode = view.getUint16(endCodesOffset + seg * 2, false);
        const startCode = view.getUint16(startCodesOffset + seg * 2, false);
        if (startCode === 0xffff) continue;
        const idDelta = view.getInt16(idDeltaOffset + seg * 2, false);
        const idRangeOffset = view.getUint16(idRangeOffsetPos + seg * 2, false);

        for (let cp = startCode; cp <= endCode; cp++) {
          let glyphId = 0;
          if (idRangeOffset === 0) {
            glyphId = (cp + idDelta) & 0xffff;
          } else {
            const addr = idRangeOffsetPos + seg * 2 + idRangeOffset + (cp - startCode) * 2;
            const raw = view.getUint16(addr, false);
            if (raw !== 0) glyphId = (raw + idDelta) & 0xffff;
          }
          if (glyphId !== 0) codepoints.add(cp);
        }
      }
    } else if (format === 12) {
      const numGroups = view.getUint32(subOffset + 12, false);
      for (let g = 0; g < numGroups; g++) {
        const groupOffset = subOffset + 16 + g * 12;
        const startChar = view.getUint32(groupOffset, false);
        const endChar = view.getUint32(groupOffset + 4, false);
        const startGlyph = view.getUint32(groupOffset + 8, false);
        for (let cp = startChar; cp <= endChar; cp++) {
          if (startGlyph + (cp - startChar) !== 0) codepoints.add(cp);
        }
      }
    }
  }

  return codepoints;
}

/**
 * Load bundled web-font files listed in `web/src/fonts.ts` for diagnostic cmap inspection.
 */
export function loadWebFontCoverage(repoRoot: string): WebFontCoverage {
  const fontsTs = readFileSync(join(repoRoot, "web/src/fonts.ts"), "utf8");
  const importMap = new Map<string, string>();
  for (const m of fontsTs.matchAll(/import\s+(\w+)\s+from\s+"([^"]+)\?url";/g)) {
    importMap.set(m[1]!, m[2]!);
  }
  const extractList = (constName: string): string[] => {
    const match = fontsTs.match(new RegExp(`const\\s+${constName}\\s*=\\s*\\[([^\\]]+)\\]`));
    if (!match) throw new Error(`Missing ${constName} in web/src/fonts.ts`);
    return match[1]!
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean)
      .map((ident) => {
        const rel = importMap.get(ident);
        if (!rel) throw new Error(`Unknown font import identifier ${ident} in web/src/fonts.ts`);
        return rel;
      });
  };

  const bootUrls = extractList("BOOT_FONT_URLS");
  const deferredUrls = extractList("DEFERRED_FONT_URLS");
  const fonts: FontCoverage[] = [...bootUrls, ...deferredUrls].map((rel) => {
    const abs = join(repoRoot, "web/src", rel);
    const bytes = new Uint8Array(readFileSync(abs));
    const name = rel.split("/").pop() ?? rel;
    return { name, codepoints: parseSfntCmap(bytes) };
  });

  const byName = (prefix: string): FontCoverage => {
    const found = fonts.find((f) => f.name.startsWith(prefix));
    if (!found) throw new Error(`Expected bundled web font starting with ${prefix}`);
    return found;
  };

  return {
    bootUrls,
    deferredUrls,
    fonts,
    primarySans: byName("IBMPlexSans-Regular"),
    mono: byName("LiberationMono-Regular"),
    symbols: byName("FlowieSymbols"),
  };
}

/**
 * Report which non-ASCII graphemes are covered directly by bundled web-font files
 * versus relying on runtime platform/browser font fallback. Diagnostic only.
 */
export function diagnoseBundledFontCoverage(
  text: string,
  fonts: WebFontCoverage,
): BundledFontDiagnostics {
  const ordered = [fonts.primarySans, fonts.symbols, fonts.mono, ...fonts.fonts];
  const bundledCovered = new Map<string, string>();
  const fallbackDependent = new Set<string>();
  let totalNonAsciiGraphemes = 0;

  for (const { segment: grapheme } of GRAPHEME_SEGMENTER.segment(text)) {
    const codepoints = [...grapheme].map((c) => c.codePointAt(0)!);
    if (codepoints.every((cp) => cp < 0x80)) continue;

    totalNonAsciiGraphemes++;
    const matched = ordered.find((font) => codepoints.every((cp) => font.codepoints.has(cp)));
    if (matched) {
      if (!bundledCovered.has(grapheme)) bundledCovered.set(grapheme, matched.name);
    } else {
      fallbackDependent.add(grapheme);
    }
  }

  return {
    totalNonAsciiGraphemes,
    bundledCovered: [...bundledCovered.entries()].map(([grapheme, font]) => ({ grapheme, font })),
    fallbackDependent: [...fallbackDependent],
  };
}

export function auditTutorialPlaceholdersAndDirectives(
  text: string,
  options?: { allowTemplateVars?: boolean; allowQueries?: boolean },
): PlaceholderAuditResult {
  const allowTemplateVars = options?.allowTemplateVars ?? true;
  const allowQueries = options?.allowQueries ?? true;

  const unresolvedPlaceholders = [...new Set(text.match(INSERTION_PLACEHOLDER_RE) ?? [])];
  const unstrippedDirectives = [...new Set(text.match(UNSTRIPPED_DIRECTIVE_RE) ?? [])];
  const unexpectedBraces: string[] = [];

  let match: RegExpExecArray | null;
  BRACE_TOKEN_RE.lastIndex = 0;
  while ((match = BRACE_TOKEN_RE.exec(text)) !== null) {
    const full = match[0];
    const inner = match[1]!;
    INSERTION_PLACEHOLDER_RE.lastIndex = 0;
    if (INSERTION_PLACEHOLDER_RE.test(full)) continue;
    if (allowQueries && inner.startsWith("query ")) continue;
    if (allowTemplateVars && ALLOWED_TEMPLATE_VARS.has(inner)) continue;
    unexpectedBraces.push(full);
  }
  INSERTION_PLACEHOLDER_RE.lastIndex = 0;

  const stripped = text.replace(BRACE_TOKEN_RE, "");
  if (stripped.includes("{{") || stripped.includes("}}")) {
    unexpectedBraces.push(stripped.includes("{{") ? "unclosed-{{" : "stray-}}");
  }

  return {
    unresolvedPlaceholders,
    unexpectedBraces: [...new Set(unexpectedBraces)],
    unstrippedDirectives,
  };
}

export function assertRenderedTutorialRows(
  rows: ReadonlyArray<{ text: string }>,
  options: {
    locale: "en-US" | "zh-CN";
    allowTemplateVars?: boolean;
    requireCjk?: boolean;
    zoomTitle?: string;
    zoomNote?: string;
    contextLabel: string;
  },
): void {
  if (rows.length === 0) {
    throw new Error(`${options.contextLabel}: rendered tutorial rows are empty`);
  }

  const joinedRows = rows.map((r) => r.text).join("\n");
  const joinedView = [
    ...(options.zoomTitle ? [options.zoomTitle] : []),
    ...(options.zoomNote ? [options.zoomNote] : []),
    joinedRows,
  ].join("\n");

  const audit = auditTutorialPlaceholdersAndDirectives(joinedView, {
    allowTemplateVars: options.allowTemplateVars ?? false,
    allowQueries: true,
  });

  if (audit.unresolvedPlaceholders.length > 0) {
    throw new Error(
      `${options.contextLabel}: unresolved tutorial placeholders: ${audit.unresolvedPlaceholders.join(", ")}`,
    );
  }
  if (audit.unexpectedBraces.length > 0) {
    throw new Error(
      `${options.contextLabel}: unexpected brace tokens: ${audit.unexpectedBraces.join(", ")}`,
    );
  }
  if (audit.unstrippedDirectives.length > 0) {
    throw new Error(
      `${options.contextLabel}: unstripped Outline MD directives: ${audit.unstrippedDirectives.join(", ")}`,
    );
  }

  if (options.locale === "zh-CN" && options.requireCjk) {
    if (!HAN_RE.test(joinedRows) || (options.zoomTitle !== undefined && !HAN_RE.test(options.zoomTitle))) {
      throw new Error(`${options.contextLabel}: expected Chinese Han characters in zh-CN tutorial output`);
    }
    if (!CJK_FULLWIDTH_PUNCT_RE.test(joinedView)) {
      throw new Error(`${options.contextLabel}: expected full-width CJK punctuation in zh-CN tutorial output`);
    }
  }
}

export function stripLeadingHtmlComments(md: string): string {
  const out: string[] = [];
  let inComment = false;
  for (const line of md.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (inComment) {
      inComment = !trimmed.endsWith("-->");
      continue;
    }
    if (trimmed.startsWith("<!--")) {
      inComment = !trimmed.endsWith("-->");
      continue;
    }
    out.push(line);
  }
  return out.join("\n");
}

function parseOutlineMdTags(body: string): {
  ids: string[];
  links: string[];
  mirrors: string[];
  images: string[];
  bodyWithoutTags: string;
} {
  const ids: string[] = [];
  const mirrors: string[] = [];
  const images: string[] = [];
  const links: string[] = [];
  const strippedLines: string[] = [];

  for (const line of body.split("\n")) {
    let cleaned = line;
    const tagMatch = line.match(/(?:^|\s)\[([^\[\]]+)\]\s*$/);
    if (tagMatch) {
      const entries = tagMatch[1]!.split(",").map((s) => s.trim());
      const valid = entries.every(
        (entry) =>
          /^(?:star|unstar|collapsed|expanded|done|open|unmirror|delete)$/.test(entry) ||
          /^(?:id|at|after|parent|mirror|kind|image|index):/.test(entry),
      );
      if (valid) {
        for (const entry of entries) {
          if (entry.startsWith("id:")) ids.push(entry.slice(3).trim());
          if (entry.startsWith("mirror:")) mirrors.push(entry.slice(7).trim());
          if (entry.startsWith("image:")) images.push(entry.slice(6).trim());
        }
        cleaned = line.slice(0, tagMatch.index).trimEnd();
      }
    }
    for (const m of cleaned.matchAll(/\(flowie:@([^)]+)\)/g)) {
      links.push(m[1]!);
    }
    strippedLines.push(cleaned);
  }

  return { ids, links, mirrors, images, bodyWithoutTags: strippedLines.join("\n") };
}

export function auditTutorialSources(repoRoot: string): {
  fonts: WebFontCoverage;
  entries: SourceAuditEntry[];
} {
  const fonts = loadWebFontCoverage(repoRoot);
  const actionsRs = readFileSync(join(repoRoot, "crates/flowie-app/src/actions/actions.rs"), "utf8");
  const validShortcutIds = new Set<string>();
  for (const m of actionsRs.matchAll(/shortcut_id:\s*Some\("([^"]+)"\)/g)) {
    validShortcutIds.add(m[1]!);
  }

  const locales: Array<"en" | "zh-CN"> = ["en", "zh-CN"];
  const entries: SourceAuditEntry[] = locales.map((locale) => {
    const raw = readFileSync(join(repoRoot, `crates/flowie-app/tutorial/${locale}.md`), "utf8");
    const rawLines = raw.split(/\r?\n/);
    const lineCount = rawLines.at(-1) === "" ? rawLines.length - 1 : rawLines.length;
    const body = stripLeadingHtmlComments(raw);
    const { ids, links, mirrors, images, bodyWithoutTags } = parseOutlineMdTags(body);

    const keyPlaceholders = [...new Set([...bodyWithoutTags.matchAll(/\{\{key:([^}]+)\}\}/g)].map((m) => m[1]!))];
    const modPlaceholders = [...new Set([...bodyWithoutTags.matchAll(/\{\{mod:([^}]+)\}\}/g)].map((m) => m[1]!))];
    const dayPlaceholders = [...new Set([...bodyWithoutTags.matchAll(/\{\{day:([^}]+)\}\}/g)].map((m) => m[1]!))];

    for (const key of keyPlaceholders) {
      if (!validShortcutIds.has(key)) {
        throw new Error(`${locale}.md references unknown shortcut id {{key:${key}}}`);
      }
    }
    for (const mod of modPlaceholders) {
      if (!["cmd", "ctrl", "alt", "shift", "fn"].includes(mod)) {
        throw new Error(`${locale}.md references unknown modifier {{mod:${mod}}}`);
      }
    }
    for (const day of dayPlaceholders) {
      if (day !== "today" && day !== "tomorrow") {
        throw new Error(`${locale}.md references unknown day placeholder {{day:${day}}}`);
      }
    }
    for (const target of links) {
      if (!ids.includes(target)) {
        throw new Error(`${locale}.md link (flowie:@${target}) targets unknown [id:${target}]`);
      }
    }
    for (const target of mirrors) {
      if (!ids.includes(target)) {
        throw new Error(`${locale}.md mirror [mirror:${target}] targets unknown [id:${target}]`);
      }
    }

    // Substitute known insertion placeholders purely to verify no stray braces/directives remain
    // and to run bundled-font coverage diagnostics on non-placeholder text.
    const substituted = bodyWithoutTags
      .replace(/\{\{key:[^}]+\}\}/g, "⌘⇧K")
      .replace(/\{\{mod:[^}]+\}\}/g, "⌥")
      .replace(/\{\{day:today\}\}/g, "2026-12-14")
      .replace(/\{\{day:tomorrow\}\}/g, "2026-12-15")
      .replace(/\{\{global-capture\}\}/g, "⌘⇧Space")
      .replace(/\{\{mcp-command\}\}/g, "claude mcp add flowie -- flowie mcp")
      .replace(/\(flowie:@[^)]+\)/g, "(flowie:000001)");

    const placeholderAudit = auditTutorialPlaceholdersAndDirectives(substituted, {
      allowTemplateVars: true,
      allowQueries: true,
    });
    if (
      placeholderAudit.unresolvedPlaceholders.length > 0 ||
      placeholderAudit.unexpectedBraces.length > 0 ||
      placeholderAudit.unstrippedDirectives.length > 0
    ) {
      throw new Error(`${locale}.md source audit failed: ${JSON.stringify(placeholderAudit)}`);
    }

    const bundledFontDiagnostics = diagnoseBundledFontCoverage(substituted, fonts);

    return {
      locale,
      lineCount,
      keyPlaceholders,
      modPlaceholders,
      dayPlaceholders,
      ids,
      links,
      mirrors,
      images,
      placeholderAudit,
      bundledFontDiagnostics,
    };
  });

  if (entries[0]!.lineCount !== entries[1]!.lineCount) {
    throw new Error(
      `Tutorial translation line count mismatch: en=${entries[0]!.lineCount}, zh-CN=${entries[1]!.lineCount}`,
    );
  }

  return { fonts, entries };
}
