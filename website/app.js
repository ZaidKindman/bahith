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

  function formatDate(iso) {
    if (!iso) return "";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "";
    return d.toLocaleDateString("ar", {
      year: "numeric",
      month: "short",
      day: "numeric",
    });
  }

  const repo = detectRepo();
  const repoUrl = repo ? `https://github.com/${repo}` : "https://github.com";
  const releasesUrl = repo ? `${repoUrl}/releases` : "https://github.com";
  const hwReleaseUrl = repo ? `${repoUrl}/releases/tag/handwriting-pack` : releasesUrl;

  for (const id of ["nav-github", "footer-github"]) {
    const el = document.getElementById(id);
    if (el) el.href = repoUrl;
  }
  for (const id of ["hero-releases", "all-releases-link", "footer-releases"]) {
    const el = document.getElementById(id);
    if (el) el.href = releasesUrl;
  }
  for (const id of ["hw-release-link", "footer-hw-release"]) {
    const el = document.getElementById(id);
    if (el) el.href = hwReleaseUrl;
  }

  if (window.BAHITH_UPDATED_AT) {
    const dt = formatDate(window.BAHITH_UPDATED_AT);
    const updatedEl = document.getElementById("site-updated");
    if (updatedEl && dt) {
      updatedEl.textContent = `· آخر تحديث للصفحة: ${dt}`;
    }
  }

  // Wire stable direct download links immediately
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

    // Fetch live GitHub Release metadata for core installers
    fetch(`https://api.github.com/repos/${repo}/releases/latest`)
      .then((r) => (r.ok ? r.json() : null))
      .then((rel) => {
        if (!rel || !Array.isArray(rel.assets)) return;
        const badge = document.getElementById("release-badge");
        const dt = formatDate(rel.published_at);
        if (badge && dt) {
          badge.textContent = `أحدث إصدار (${rel.tag_name}) · آخر تحديث: ${dt} · يعمل 100% بدون إنترنت`;
        }
        const byName = new Map(rel.assets.map((a) => [a.name, a]));
        document.querySelectorAll("[data-size]").forEach((el) => {
          const name = el.getAttribute("data-size");
          const asset = byName.get(name);
          if (asset) {
            const label = formatBytes(asset.size);
            el.textContent = el.classList.contains("inline-size") ? `(${label})` : label;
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

    // Fetch live metadata for the optional handwriting pack release
    fetch(`https://api.github.com/repos/${repo}/releases/tags/handwriting-pack`)
      .then((r) => {
        if (r.status === 404) {
          const hwMeta = document.getElementById("hw-release-meta");
          if (hwMeta) {
            hwMeta.textContent = "جاري تجهيز حزمة خط اليد عبر GitHub Actions…";
          }
          const hwLink = document.getElementById("hw-release-link");
          if (hwLink) {
            hwLink.href = `${repoUrl}/actions/workflows/handwriting-pack.yml`;
            hwLink.textContent = "متابعة بناء حزمة خط اليد على GitHub Actions";
          }
          return null;
        }
        return r.ok ? r.json() : null;
      })
      .then((rel) => {
        if (!rel || !Array.isArray(rel.assets)) return;
        const hwMeta = document.getElementById("hw-release-meta");
        const dt = formatDate(rel.published_at);
        if (hwMeta && dt) {
          hwMeta.textContent = `نموذج Nuqta-Arabic-OCR 0.8B · آخر تحديث: ${dt}`;
        }
        const byName = new Map(rel.assets.map((a) => [a.name, a]));
        document.querySelectorAll("[data-hw-size]").forEach((el) => {
          const name = el.getAttribute("data-hw-size");
          const asset = byName.get(name);
          if (asset) {
            el.textContent = `(${formatBytes(asset.size)})`;
          }
        });
        document.querySelectorAll("[data-hw-asset]").forEach((el) => {
          const name = el.getAttribute("data-hw-asset");
          const asset = byName.get(name);
          if (asset && asset.browser_download_url) {
            el.setAttribute("href", asset.browser_download_url);
          }
        });
      })
      .catch(() => {
        // Keep stable fallback links until handwriting-pack release is published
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
