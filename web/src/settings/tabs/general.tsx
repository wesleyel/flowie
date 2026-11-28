// Settings → General: the language, which changes at once (no reload).
import { chosenLocale, languageName, locales, setLocale, t, type Locale } from "../../i18n";
import { Field, PageTitle, Section, Segmented } from "../controls";
import type { SettingsTab } from "../tabs";

function General() {
  const options = [
    { value: "" as Locale | "", label: t("web.general.language.system") },
    ...locales.map((code) => ({ value: code as Locale | "", label: languageName(code) })),
  ];
  return (
    <>
      <PageTitle>{t("settings.general.title")}</PageTitle>
      <Section>
        <Field label={t("settings.appearance.language.label")} hint={t("web.general.language.hint")}>
          <Segmented label={t("settings.appearance.language.label")} value={chosenLocale.value} options={options} onChange={(code) => void setLocale(code)} />
        </Field>
      </Section>
    </>
  );
}

export const tab: SettingsTab = { id: "general", title: "settings.tab.general", order: 10, component: General };
