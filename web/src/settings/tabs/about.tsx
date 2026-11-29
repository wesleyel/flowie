// Settings → About: the version, the website and GitHub (with its stars), and the licenses
// of the open-source components inside (notices.txt, made by scripts/build-web.sh; a build
// without it says so).
import { useEffect, useState } from "preact/hooks";
import { REPOSITORY, WEBSITE, loadStars, starText, stars } from "../../core/github";
import { t } from "../../i18n";
import { Field, PageTitle, Section } from "../controls";
import type { SettingsTab } from "../tabs";

function Notices() {
  const [text, setText] = useState<string | null | undefined>(undefined);
  useEffect(() => {
    fetch("notices.txt")
      .then((response) => (response.ok ? response.text() : null))
      .then((body) => setText(body && !body.trimStart().startsWith("<") ? body : null))
      .catch(() => setText(null));
  }, []);
  if (text === undefined) return null;
  if (text === null) return <p class="settings-hint">{t("web.about.no_notices")}</p>;
  return <pre class="about-notices">{text}</pre>;
}

function About() {
  const [notices, setNotices] = useState(false);
  useEffect(loadStars, []);
  return (
    <>
      <PageTitle>{t("settings.tab.about")}</PageTitle>
      <Section>
        <div class="about-head">
          <img src="icon.png" alt="" width={48} height={48} />
          <div>
            <div class="settings-label">Flowie</div>
            <div class="settings-hint about-tagline">{t("settings.about.tagline")}</div>
            <div class="settings-hint about-tagline">{t("settings.about.version", { version: __FLOWIE_VERSION__, commit: __FLOWIE_COMMIT__ })}</div>
          </div>
        </div>
      </Section>
      <Section>
        <div class="about-links">
          <a href={WEBSITE} target="_blank" rel="noopener">{t("web.about.website")}</a>
          <a href={REPOSITORY} target="_blank" rel="noopener">
            GitHub{stars.value !== undefined && <span class="about-stars"> ★ {starText(stars.value)}</span>}
          </a>
        </div>
      </Section>
      <Section>
        <Field label={t("web.about.notices")} hint={t("web.about.notices_hint")}>
          <button type="button" class="about-button" onClick={() => setNotices((v) => !v)} aria-expanded={notices}>
            {notices ? t("web.about.hide") : t("web.about.show")}
          </button>
        </Field>
        {notices && <Notices />}
      </Section>
    </>
  );
}

export const tab: SettingsTab = { id: "about", title: "settings.tab.about", order: 90, component: About };
