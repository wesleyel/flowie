// Settings → Appearance: theme, accent color (with a preview on bullets) and content width,
// kept in this browser (appearance/).
import {
  ACCENTS,
  THEMES,
  WIDTHS,
  accent,
  accentColor,
  contentWidth,
  setAccent,
  setContentWidth,
  setThemeMode,
  themeMode,
} from "../../appearance";
import { shortcutLabel } from "../../app/shortcuts";
import { t } from "../../i18n";
import { Field, PageTitle, Section, Segmented } from "../controls";
import type { SettingsTab } from "../tabs";

function Swatches() {
  return (
    <div class="swatches" role="radiogroup" aria-label={t("settings.appearance.accent.label")}>
      {ACCENTS.map(({ id }) => (
        <button
          key={id}
          type="button"
          role="radio"
          aria-checked={accent.value === id}
          class={accent.value === id ? "swatch on" : "swatch"}
          style={{ "--swatch": accentColor(id) }}
          onClick={() => setAccent(id)}
        >
          <span class="swatch-color" />
          {t(`settings.appearance.accent.${id}`)}
        </button>
      ))}
    </div>
  );
}

/** How the colors look on bullets, under the colors it shows. */
function Preview() {
  return (
    <div class="appearance-preview" aria-hidden="true">
      <div class="preview-row">
        <span class="preview-dot" />
        <span>
          {t("settings.appearance.preview.before_link")}
          <span class="preview-link">{t("settings.appearance.preview.link")}</span>
          {t("settings.appearance.preview.before_tag")}
          <span class="preview-tag">#tag</span>
        </span>
      </div>
      <div class="preview-row nested">
        <span class="preview-dot" />
        <span>
          <span class="preview-selected">{t("settings.appearance.preview.selected")}</span>
          <span class="preview-caret" />
        </span>
      </div>
    </div>
  );
}

function Appearance() {
  return (
    <>
      <PageTitle>{t("settings.appearance.title")}</PageTitle>
      <Section>
        <Field label={t("settings.appearance.theme.label")} hint={t("web.appearance.theme_hint")}>
          <Segmented
            label={t("settings.appearance.theme.label")}
            value={themeMode.value}
            options={THEMES.map((mode) => ({ value: mode, label: t(`settings.appearance.theme.${mode}`) }))}
            onChange={setThemeMode}
          />
        </Field>
        <Field label={t("settings.appearance.accent.label")} hint={t("settings.appearance.accent.hint")}>
          <Swatches />
        </Field>
        <Preview />
      </Section>
      <Section>
        <Field
          label={t("settings.appearance.width.label")}
          hint={t("settings.appearance.width.hint", { shortcut: shortcutLabel("content-width") })}
        >
          <Segmented
            label={t("settings.appearance.width.label")}
            value={contentWidth.value}
            options={WIDTHS.map((width) => ({ value: width, label: t(`settings.appearance.width.${width}`) }))}
            onChange={setContentWidth}
          />
        </Field>
      </Section>
    </>
  );
}

export const tab: SettingsTab = { id: "appearance", title: "settings.tab.appearance", order: 20, component: Appearance };
