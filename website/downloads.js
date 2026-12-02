// The download page's version table and client notes. The table lists every published
// release, newest first, with a direct link to each package. Read from GitHub's releases API when the page opens, so a new
// release shows up without rebuilding the site. Without script, or if the API can't be
// reached, the link to GitHub Releases already in the table's place stays.
(function () {
  var REPO = "wesleyel/flowie";
  var VISIBLE_LIMIT = 5;
  var PACKAGES = [
    { suffix: "-macos.zip", label: "zip" },
    { suffix: "-windows-x64.zip", label: "zip" },
    { suffix: "-linux-x86_64.AppImage", label: "AppImage", also: { suffix: "-linux-x86_64.tar.gz", label: "tar.gz" } }
  ];

  // A bilingual label: lang.js shows the visitor's language.
  function both(en, zh) {
    var f = document.createDocumentFragment();
    var a = document.createElement("span");
    a.lang = "en";
    a.textContent = en;
    var b = document.createElement("span");
    b.lang = "zh-CN";
    b.textContent = zh;
    f.appendChild(a);
    f.appendChild(b);
    return f;
  }

  function cell(tag, content) {
    var c = document.createElement(tag);
    if (typeof content === "string") c.textContent = content;
    else if (content) c.appendChild(content);
    return c;
  }

  function link(href, text, eventData) {
    var a = document.createElement("a");
    a.href = href;
    a.textContent = text;
    if (eventData) {
      a.dataset.umamiEvent = "download";
      a.dataset.umamiEventVersion = eventData.version;
      a.dataset.umamiEventAsset = eventData.asset;
    }
    return a;
  }

  function asset(release, suffix) {
    return (release.assets || []).filter(function (a) {
      return a.name.slice(-suffix.length) === suffix && a.name.indexOf(".sha256") < 0;
    })[0];
  }

  function render(box, releases) {
    releases = releases.filter(function (r) { return !r.draft; });
    if (!releases.length) return;
    // Candidates (`vX.Y.Z-rc.N`) are published as ordinary releases too.
    function candidate(r) { return r.prerelease || /-rc\.\d+$/.test(r.tag_name); }
    var latest = releases.filter(function (r) { return !candidate(r); })[0];
    var table = document.createElement("table");
    var head = table.createTHead().insertRow();
    [both("Version", "版本"), both("Released", "发布日期"), cell("span", "macOS"), cell("span", "Windows"), cell("span", "Linux")]
      .forEach(function (label) { head.appendChild(cell("th", label)); });
    var body = table.createTBody();
    releases.forEach(function (r, idx) {
      var row = body.insertRow();
      if (idx >= VISIBLE_LIMIT) row.className = "is-extra";
      var ver = r.tag_name.replace(/^v/, "");
      var version = cell("td", link(r.html_url, ver));
      if (r === latest) version.appendChild(cell("span", both("Latest", "最新"))).className = "tag";
      else if (candidate(r)) version.appendChild(cell("span", both("Candidate", "候选版"))).className = "tag muted";
      row.appendChild(version);
      row.appendChild(cell("td", (r.published_at || "").slice(0, 10)));
      PACKAGES.forEach(function (p) {
        var td = cell("td");
        [p, p.also].forEach(function (q, i) {
          var a = q && asset(r, q.suffix);
          if (!a) return;
          if (i && td.firstChild) td.appendChild(document.createTextNode(" · "));
          td.appendChild(link(a.browser_download_url, q.label, { version: ver, asset: a.name }));
        });
        if (!td.firstChild) td.textContent = "—";
        row.appendChild(td);
      });
    });
    box.textContent = "";
    box.appendChild(table);
    var extraCount = releases.length - VISIBLE_LIMIT;
    if (extraCount > 0) {
      box.classList.add("is-collapsed");
      var more = document.createElement("div");
      more.className = "versions-more";
      var btn = document.createElement("button");
      btn.type = "button";
      btn.className = "versions-toggle";
      btn.setAttribute("aria-expanded", "false");
      var labelMore = cell("span", both("Show " + extraCount + " older versions", "展开其余 " + extraCount + " 个版本"));
      var labelLess = cell("span", both("Show fewer versions", "收起其余版本"));
      labelLess.hidden = true;
      btn.appendChild(labelMore);
      btn.appendChild(labelLess);
      btn.addEventListener("click", function () {
        var expanded = box.classList.toggle("is-collapsed") === false;
        btn.setAttribute("aria-expanded", String(expanded));
        labelMore.hidden = expanded;
        labelLess.hidden = !expanded;
      });
      more.appendChild(btn);
      box.appendChild(more);
    } else {
      box.classList.remove("is-collapsed");
    }
  }

  // The visitor's system, for opening its install notes: "macos", "ios", "windows", "linux"
  // or "" (unknown, e.g. Android). iPadOS reports itself as a Mac with a touch screen.
  function platform() {
    var ua = navigator.userAgent || "";
    var p = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || "";
    if (/iPhone|iPad|iPod/.test(ua) || (/mac/i.test(p) && navigator.maxTouchPoints > 1)) return "ios";
    if (/mac/i.test(p)) return "macos";
    if (/win/i.test(p)) return "windows";
    if (/Android/.test(ua)) return "";
    if (/linux/i.test(p)) return "linux";
    return "";
  }

  // Open one client's notes in both languages: the one the URL names (#macos, …), else the
  // visitor's own system. Following an in-page link to another client opens that one.
  function openClient(name, scroll) {
    var blocks = document.querySelectorAll(".clients details[data-platform]");
    var shown = null;
    blocks.forEach(function (d) {
      if (d.dataset.platform !== name) return;
      d.open = true;
      if (!shown && d.offsetParent !== null) shown = d;
    });
    if (scroll && shown) shown.scrollIntoView({ block: "start" });
  }

  function openFromHash(scroll) {
    var name = (location.hash || "").slice(1);
    if (name && document.querySelector('.clients details[data-platform="' + name + '"]')) {
      openClient(name, scroll);
      return true;
    }
    return false;
  }

  document.addEventListener("DOMContentLoaded", function () {
    if (!openFromHash(true)) {
      var own = platform();
      if (own) openClient(own, false);
    }
    window.addEventListener("hashchange", function () { openFromHash(true); });
  });

  document.addEventListener("DOMContentLoaded", function () {
    var box = document.getElementById("versions-table");
    if (!box || !window.fetch) return;
    fetch("https://api.github.com/repos/" + REPO + "/releases?per_page=30")
      .then(function (res) { return res.ok ? res.json() : Promise.reject(res.status); })
      .then(function (releases) { render(box, releases); })
      .catch(function () {});
  });
})();
