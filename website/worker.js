import INDEX_HTML from "./index.html";
import FAVICON_SVG from "./favicon.svg";
import UI_DASHBOARD_SVG from "./assets/ui-dashboard.svg";
import UI_DASHBOARD_EN_SVG from "./assets/ui-dashboard-en.svg";
import UI_MIGRATION_SVG from "./assets/ui-migration-wizard.svg";
import UI_MIGRATION_EN_SVG from "./assets/ui-migration-wizard-en.svg";
import MIGRATION_ARCH_SVG from "./assets/migration-architecture.svg";
import MIGRATION_ARCH_EN_SVG from "./assets/migration-architecture-en.svg";

const SITE_ORIGIN = "https://litebox.andacbasaran.com";
const GITHUB_REPO = "Andacbasaran/LiteBox";
const APP_VERSION = "0.6.3";
const RELEASES_URL = `https://github.com/${GITHUB_REPO}/releases/latest`;

let cachedAssets = null;
let cachedAtMs = 0;
const CACHE_TTL_MS = 5 * 60 * 1000;

function fallbackUrls() {
  const base = `https://github.com/${GITHUB_REPO}/releases/download/v${APP_VERSION}`;
  return {
    dmgUrl: `${base}/LiteBox-v${APP_VERSION}-macOS-arm64.dmg`,
    zipUrl: `${base}/LiteBox-v${APP_VERSION}-macOS-arm64.zip`,
    checksumsUrl: `${base}/SHA256SUMS.txt`,
  };
}

async function getLatestAssets(env) {
  const now = Date.now();
  if (cachedAssets && now - cachedAtMs < CACHE_TTL_MS) {
    return cachedAssets;
  }
  const result = fallbackUrls();
  try {
    const headers = {
      Accept: "application/vnd.github+json",
      "User-Agent": "LiteBox-Cloudflare-Worker",
    };
    if (env && typeof env.GITHUB_TOKEN === "string" && env.GITHUB_TOKEN.trim()) {
      headers.Authorization = `Bearer ${env.GITHUB_TOKEN.trim()}`;
    }
    const resp = await fetch(`https://api.github.com/repos/${GITHUB_REPO}/releases/latest`, {
      headers,
      cf: { cacheEverything: true, cacheTtl: 300 },
    });
    if (resp.ok) {
      const release = await resp.json();
      const assets = Array.isArray(release?.assets) ? release.assets : [];
      const find = (re) => assets.find((a) => re.test(a?.name || ""))?.browser_download_url;
      result.dmgUrl = find(/\.dmg$/i) || result.dmgUrl;
      result.zipUrl = find(/\.zip$/i) || result.zipUrl;
      result.checksumsUrl = find(/SHA256SUMS\.txt$/i) || result.checksumsUrl;
      cachedAssets = result;
      cachedAtMs = now;
    }
  } catch (_) {
    // Keep deterministic fallback URLs
  }
  return result;
}

function withSecurityHeaders(headersInit = {}) {
  const headers = new Headers(headersInit);
  headers.set("X-Content-Type-Options", "nosniff");
  headers.set("Referrer-Policy", "strict-origin-when-cross-origin");
  headers.set("X-Frame-Options", "SAMEORIGIN");
  headers.set("Strict-Transport-Security", "max-age=31536000; includeSubDomains");
  headers.set("Permissions-Policy", "camera=(), microphone=(), geolocation=()");
  headers.set("Cross-Origin-Opener-Policy", "same-origin");
  headers.set(
    "Content-Security-Policy",
    "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'self'; frame-ancestors 'self';"
  );
  return headers;
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;

    if (path === "/" || path === "/index.html") {
      return new Response(INDEX_HTML, {
        status: 200,
        headers: withSecurityHeaders({
          "Content-Type": "text/html; charset=utf-8",
          "Cache-Control": "public, max-age=300",
        }),
      });
    }

    if (path === "/favicon.svg" || path === "/favicon.ico") {
      return new Response(FAVICON_SVG, {
        status: 200,
        headers: withSecurityHeaders({
          "Content-Type": "image/svg+xml; charset=utf-8",
          "Cache-Control": "public, max-age=86400",
        }),
      });
    }

    const svgAssets = {
      "/assets/ui-dashboard.svg": UI_DASHBOARD_SVG,
      "/assets/ui-dashboard-en.svg": UI_DASHBOARD_EN_SVG,
      "/assets/ui-migration-wizard.svg": UI_MIGRATION_SVG,
      "/assets/ui-migration-wizard-en.svg": UI_MIGRATION_EN_SVG,
      "/assets/migration-architecture.svg": MIGRATION_ARCH_SVG,
      "/assets/migration-architecture-en.svg": MIGRATION_ARCH_EN_SVG,
    };
    if (svgAssets[path]) {
      return new Response(svgAssets[path], {
        status: 200,
        headers: withSecurityHeaders({
          "Content-Type": "image/svg+xml; charset=utf-8",
          "Cache-Control": "public, max-age=86400",
        }),
      });
    }

    if (path === "/download/dmg" || path === "/download/macos") {
      const assets = await getLatestAssets(env);
      return Response.redirect(assets.dmgUrl, 302);
    }

    if (path === "/download/zip") {
      const assets = await getLatestAssets(env);
      return Response.redirect(assets.zipUrl, 302);
    }

    if (path === "/download/checksums") {
      const assets = await getLatestAssets(env);
      return Response.redirect(assets.checksumsUrl, 302);
    }

    if (path === "/releases") {
      return Response.redirect(RELEASES_URL, 302);
    }

    if (path === "/robots.txt") {
      return new Response(
        `User-agent: *\nAllow: /\nSitemap: ${SITE_ORIGIN}/sitemap.xml\n`,
        {
          status: 200,
          headers: withSecurityHeaders({
            "Content-Type": "text/plain; charset=utf-8",
            "Cache-Control": "public, max-age=3600",
          }),
        }
      );
    }

    if (path === "/sitemap.xml") {
      return new Response(
        `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n  <url><loc>${SITE_ORIGIN}/</loc><priority>1.0</priority></url>\n</urlset>\n`,
        {
          status: 200,
          headers: withSecurityHeaders({
            "Content-Type": "application/xml; charset=utf-8",
            "Cache-Control": "public, max-age=3600",
          }),
        }
      );
    }

    return Response.redirect(`${SITE_ORIGIN}/`, 302);
  },
};
