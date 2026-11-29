// Settings → General: the language, which changes at once (no reload), and how this browser
// stores the outline.
import { storageKind } from "../../core/storage";
import { chosenLocale, languageName, locales, setLocale, t, type Locale } from "../../i18n";
import { Field, PageTitle, Section, Segmented } from "../controls";
import type { SettingsTab } from "../tabs";

function General() {
  const options = [
    { value: "" as Locale | "", label: t("web.general.language.system") },
    ...locales.map((code) => ({ value: code as Locale | "", label: languageName(code) })),
  ];
  const storageText =
    storageKind.value === "persisted"
      ? t("web.general.storage.persisted")
      : storageKind.value === "memory"
        ? t("web.general.storage.memory")
        : t("web.general.storage.opfs");
  return (
    <>
      <PageTitle>{t("settings.general.title")}</PageTitle>
      <Section>
        <Field label={t("settings.appearance.language.label")} hint={t("web.general.language.hint")}>
          <Segmented label={t("settings.appearance.language.label")} value={chosenLocale.value} options={options} onChange={(code) => void setLocale(code)} />
        </Field>
      </Section>
      <Section>
        <Field label={t("web.general.storage.label")}>
          <div class="settings-hint" style={{ marginTop: 0 }}>{storageText}</div>
        </Field>
      </Section>
    </>
  );
}

export const tab: SettingsTab = { id: "general", title: "settings.tab.general", order: 10, component: General };
