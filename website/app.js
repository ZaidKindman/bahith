(function () {
  function detectRepo() {
    if (window.BAHITH_REPO && window.BAHITH_REPO.includes("/")) {
      return window.BAHITH_REPO;
    }
    const host = window.location.hostname || "";
    if (host.endsWith(".github.io")) {
      const owner = host.slice(0, -".github.io".length);
      const seg = (window.location.pathname || "/").split("/").filter(Boolean)[0];
      if (owner && seg) {
        return `${owner}/${seg}`;
      }
    }
    return "";
  }

  function formatBytes(bytes) {
    if (!bytes || bytes <= 0) return "";
    const mb = bytes / (1024 * 1024);
    return mb >= 1 ? `${mb.toFixed(1)} م.ب` : `${(bytes / 1024).toFixed(0)} ك.ب`;
  }

  const repo = detectRepo();
  const repoUrl = repo ? `https://github.com/${repo}` : "https://github.com";
  const releasesUrl = repo ? `${repoUrl}/releases` : "https://github.com";

  for (const id of ["nav-github", "footer-github"]) {
    const el = document.getElementById(id);
    if (el) el.href = repoUrl;
  }
  for (const id of ["hero-releases", "all-releases-link", "footer-releases"]) {
    const el = document.getElementById(id);
    if (el) el.href = releasesUrl;
  }

  // Wire stable latest-release direct download links immediately
  if (repo) {
    document.querySelectorAll("[data-asset]").forEach((el) => {
      const name = el.getAttribute("data-asset");
      el.setAttribute("href", `${repoUrl}/releases/latest/download/${name}`);
    });
    document.querySelectorAll("[data-hw-asset]").forEach((el) => {
      const name = el.getAttribute("data-hw-asset");
      el.setAttribute("href", `${repoUrl}/releases/download/handwriting-pack/${name}`);
    });

    const ua = (navigator.userAgent || "").toLowerCase();
    const primary = document.getElementById("primary-dl");
    if (primary) {
      if (ua.includes("windows")) {
        primary.href = `${repoUrl}/releases/latest/download/Bahith-windows-x64-setup.exe`;
        primary.textContent = "تحميل للويندوز (.exe)";
      } else if (ua.includes("linux")) {
        primary.href = `${repoUrl}/releases/latest/download/Bahith-linux-x86_64.AppImage`;
        primary.textContent = "تحميل للينكس (.AppImage)";
      }
    }

    // Fetch live GitHub Release metadata (file sizes & publish date)
    fetch(`https://api.github.com/repos/${repo}/releases/latest`)
      .then((r) => (r.ok ? r.json() : null))
      .then((rel) => {
        if (!rel || !Array.isArray(rel.assets)) return;
        const badge = document.getElementById("release-badge");
        if (badge && rel.published_at) {
          const dt = new Date(rel.published_at).toLocaleDateString("ar", {
            year: "numeric",
            month: "short",
            day: "numeric",
          });
          badge.textContent = `أحدث إصدار (${rel.tag_name}) · آخر تحديث: ${dt} · يعمل 100% بدون إنترنت`;
        }
        const byName = new Map(rel.assets.map((a) => [a.name, a]));
        document.querySelectorAll("[data-size]").forEach((el) => {
          const name = el.getAttribute("data-size");
          const asset = byName.get(name);
          if (asset) {
            el.textContent = formatBytes(asset.size);
          }
        });
        document.querySelectorAll("[data-asset]").forEach((el) => {
          const name = el.getAttribute("data-asset");
          const asset = byName.get(name);
          if (asset && asset.browser_download_url) {
            el.setAttribute("href", asset.browser_download_url);
          }
        });
      })
      .catch(() => {
        // Keep stable fallback download links
      });
  }

  // Copy command buttons
  document.querySelectorAll(".copy-btn").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const cmd = btn.getAttribute("data-copy") || "";
      try {
        await navigator.clipboard.writeText(cmd);
        const orig = btn.textContent;
        btn.textContent = "تم النسخ";
        setTimeout(() => (btn.textContent = orig), 1600);
      } catch {
        // ignore clipboard denial
      }
    });
  });

  // Theme toggle
  const toggleBtn = document.getElementById("theme-toggle");
  const prefersDark = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
  let theme = localStorage.getItem("bahith-site-theme") || (prefersDark ? "dark" : "light");
  function applyTheme(t) {
    document.documentElement.dataset.theme = t;
    if (toggleBtn) {
      toggleBtn.textContent = t === "dark" ? "الوضع الفاتح" : "الوضع الداكن";
    }
  }
  applyTheme(theme);
  toggleBtn?.addEventListener("click", () => {
    theme = theme === "dark" ? "light" : "dark";
    localStorage.setItem("bahith-site-theme", theme);
    applyTheme(theme);
  });
})();
