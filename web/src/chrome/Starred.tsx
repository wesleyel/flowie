// Links to the starred pages.
import { Fragment } from "preact";
import { t } from "../i18n";
import { starred } from "../state/page";

export function Starred() {
  return (
    <nav id="starred" aria-label={t("web.ui.starred")}>
      {starred.value.map((page, i) => (
        <Fragment key={page.id}>
          {i ? " " : null}
          <a href={`#${page.id}`}>★ {page.text || t("common.untitled")}</a>
        </Fragment>
      ))}
    </nav>
  );
}
