// The way from Home down to the page shown.
import { Fragment } from "preact";
import { t } from "../i18n";
import { crumbs, loaded } from "../state/page";

export function Crumbs() {
  return (
    <nav id="crumbs" aria-label={t("web.ui.crumbs")}>
      {loaded.value && <a href="#">{t("common.home")}</a>}
      {crumbs.value.map((crumb) => (
        <Fragment key={crumb.id}>
          {" › "}
          <a href={`#${crumb.id}`}>{crumb.text || t("common.untitled")}</a>
        </Fragment>
      ))}
    </nav>
  );
}
