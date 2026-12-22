import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const DEFAULT_REPO = "JsonLee12138/Tuulik";
export const DEFAULT_SITE_ORIGIN = "https://tuulik.jsonlee12138.com";

const ASSET_RULES = [
  {
    match: (name) => name.includes("-macos.dmg") || name.endsWith(".dmg"),
    os: "macos",
    format: ".dmg",
    label: "Disk Image (.dmg)",
  },
  {
    match: (name) => name.includes("-macos.zip"),
    os: "macos",
    format: ".zip",
    label: "App Archive (.zip)",
  },
  {
    match: (name) => name.endsWith(".AppImage"),
    os: "linux",
    format: "AppImage",
    label: "AppImage",
  },
  {
    match: (name) => name.endsWith(".deb"),
    os: "linux",
    format: ".deb",
    label: "Debian / Ubuntu (.deb)",
  },
  {
    match: (name) => name.endsWith(".rpm"),
    os: "linux",
    format: ".rpm",
    label: "Fedora / RHEL (.rpm)",
  },
  {
    match: (name) => name.includes("-linux.tar.gz"),
    os: "linux",
    format: ".tar.gz",
    label: "Portable Tarball (.tar.gz)",
  },
  {
    match: (name) => name.includes("-windows-setup.exe"),
    os: "windows",
    format: "-setup.exe",
    label: "Installer Wizard (.exe)",
  },
  {
    match: (name) => name.endsWith(".msi"),
    os: "windows",
    format: ".msi",
    label: "MSI Package (.msi)",
  },
  {
    match: (name) => name.includes("-windows.zip"),
    os: "windows",
    format: ".zip",
    label: "Portable ZIP (.zip)",
  },
];

function isIgnoredAssetName(name) {
  return (
    name.endsWith(".sha256") ||
    name === "SHA256SUMS" ||
    name.endsWith(".zsync") ||
    name.endsWith(".sig") ||
    name === "manifest.json" ||
    name.endsWith(".wixpdb")
  );
}

export function classifyAsset(asset) {
  const name = asset?.name || "";
  if (isIgnoredAssetName(name)) {
    return null;
  }

  const arch =
    name.includes("aarch64") || name.includes("arm64")
      ? "aarch64"
      : name.includes("x86_64")
        ? "x86_64"
        : "universal";

  const matched = ASSET_RULES.find((rule) => rule.match(name));
  if (!matched) {
    return null;
  }

  return {
    os: matched.os,
    arch,
    format: matched.format,
    label: matched.label,
    filename: name,
    url: asset.browser_download_url,
    sha256Url: null,
    size: asset.size,
  };
}

export function normalizeRawRelease(raw) {
  if (!raw) return null;
  const assets = Array.isArray(raw.assets) ? raw.assets : [];
  const assetByName = new Map(assets.map((a) => [a.name, a]));
  const downloads = { macos: [], linux: [], windows: [] };

  for (const asset of assets) {
    const classified = classifyAsset(asset);
    if (!classified) continue;
    const shaAsset = assetByName.get(`${asset.name}.sha256`);
    const { os, ...rest } = classified;
    downloads[os].push({
      ...rest,
      sha256Url: shaAsset ? shaAsset.browser_download_url : null,
    });
  }

  return {
    tag: raw.tag_name,
    name: raw.name || raw.tag_name,
    publishedAt: raw.published_at,
    prerelease: Boolean(raw.prerelease),
    htmlUrl: raw.html_url,
    sha256sumsUrl: assetByName.get("SHA256SUMS")?.browser_download_url ?? null,
    downloads,
  };
}

export function parseChangelogMarkdown(markdown, repo = DEFAULT_REPO, releaseMap) {
  if (!markdown) return [];
  const lines = markdown.split(/\r?\n/);
  const entries = [];
  let current = null;
  let currentSection = null;

  for (const line of lines) {
    const versionMatch = line.match(/^##\s+\[([^\]]+)\]\s*-\s*(\S+)/);
    if (versionMatch) {
      if (current) entries.push(current);
      const version = versionMatch[1].trim();
      const date = versionMatch[2].trim();
      const tag = version.startsWith("v") ? version : `v${version}`;
      const matchedRelease = releaseMap?.get(tag) || releaseMap?.get(version);
      current = {
        version,
        tag,
        date,
        prerelease:
          version.includes("-beta") || version.includes("-alpha") || version.includes("-rc"),
        releaseUrl: matchedRelease?.html_url || `https://github.com/${repo}/releases/tag/${tag}`,
        sections: {
          features: [],
          fixes: [],
          improvements: [],
        },
      };
      currentSection = null;
      continue;
    }

    if (!current) continue;

    const sectionMatch = line.match(/^###\s+(.+)$/);
    if (sectionMatch) {
      const heading = sectionMatch[1].trim().toLowerCase();
      if (heading.includes("feature")) currentSection = "features";
      else if (heading.includes("fix")) currentSection = "fixes";
      else currentSection = "improvements";
      continue;
    }

    const bulletMatch = line.match(/^\s*[-*]\s+(.+)$/);
    if (bulletMatch && currentSection) {
      current.sections[currentSection].push(bulletMatch[1].trim());
    }
  }

  if (current) entries.push(current);
  return entries;
}

export function buildChangelogFromReleases(releases, repo = DEFAULT_REPO) {
  return releases
    .filter((rel) => !rel.draft && Boolean(rel.tag_name))
    .map((rel) => {
      const tag = rel.tag_name;
      const version = tag.replace(/^v/, "");
      const date = (rel.published_at || "").slice(0, 10) || "2026-12-09";
      const features = [];
      const fixes = [];
      const improvements = [];

      const lines = (rel.body || "").split(/\r?\n/);
      let section = "improvements";
      for (const line of lines) {
        const headingMatch = line.match(/^#{2,4}\s+(.+)$/);
        if (headingMatch) {
          const h = headingMatch[1].toLowerCase();
          if (h.includes("feat") || h.includes("add") || h.includes("new")) {
            section = "features";
          } else if (h.includes("fix") || h.includes("bug")) {
            section = "fixes";
          } else {
            section = "improvements";
          }
          continue;
        }
        const bulletMatch = line.match(/^\s*[-*]\s+(.+)$/);
        if (bulletMatch) {
          const text = bulletMatch[1].trim();
          if (!text || text.toLowerCase().includes("sha256")) continue;
          if (section === "features") features.push(text);
          else if (section === "fixes") fixes.push(text);
          else improvements.push(text);
        }
      }

      if (features.length === 0 && fixes.length === 0 && improvements.length === 0) {
        improvements.push(rel.name ? `${rel.name} desktop builds published.` : `Release ${tag}`);
      }

      return {
        version,
        tag,
        date,
        prerelease: Boolean(rel.prerelease),
        releaseUrl: rel.html_url || `https://github.com/${repo}/releases/tag/${tag}`,
        sections: { features, fixes, improvements },
      };
    });
}

async function fetchWithTimeout(fetchImpl, url, headers, timeoutMs) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    return await fetchImpl(url, { headers, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
}

export async function buildSiteReleasesPayload(options = {}) {
  const repo = options.repo ?? DEFAULT_REPO;
  const siteOrigin = options.siteOrigin ?? DEFAULT_SITE_ORIGIN;
  const fallbackStars = options.fallbackStars ?? 0;
  const timeoutMs = options.timeoutMs ?? 10000;
  const userAgent = options.userAgent ?? "tuulik-release-publisher/1.0";
  const fetchImpl = options.fetchImpl ?? fetch;

  const ghHeaders = {
    Accept: "application/vnd.github+json",
    "User-Agent": userAgent,
  };
  const trimmedToken = options.token?.trim();
  if (trimmedToken) {
    ghHeaders.Authorization = `Bearer ${trimmedToken}`;
  }

  const [repoRes, releasesRes] = await Promise.all([
    fetchWithTimeout(fetchImpl, `https://api.github.com/repos/${repo}`, ghHeaders, timeoutMs),
    fetchWithTimeout(
      fetchImpl,
      `https://api.github.com/repos/${repo}/releases?per_page=15`,
      ghHeaders,
      timeoutMs,
    ),
  ]);

  if (!releasesRes.ok) {
    throw new Error(`GitHub releases API returned ${releasesRes.status}`);
  }

  const repoData = repoRes.ok ? await repoRes.json() : null;
  const releasesJson = await releasesRes.json();
  if (!Array.isArray(releasesJson)) {
    throw new Error("GitHub releases API returned unexpected payload");
  }

  const releaseMap = new Map();
  for (const rel of releasesJson) {
    if (rel?.tag_name) {
      releaseMap.set(rel.tag_name, rel);
    }
  }

  const stableRaw = releasesJson.find((r) => !r.draft && !r.prerelease) ?? null;
  const betaRaw = releasesJson.find((r) => !r.draft && r.prerelease) ?? null;

  let changelogText = options.changelogText ?? "";
  if (!changelogText && options.changelogPath && fs.existsSync(options.changelogPath)) {
    changelogText = fs.readFileSync(options.changelogPath, "utf8");
  }

  const parsedChangelog = parseChangelogMarkdown(changelogText, repo, releaseMap);
  const changelog =
    parsedChangelog.length > 0 ? parsedChangelog : buildChangelogFromReleases(releasesJson, repo);

  return {
    generatedAt: options.now ?? new Date().toISOString(),
    repo,
    siteOrigin,
    stars:
      typeof repoData?.stargazers_count === "number" ? repoData.stargazers_count : fallbackStars,
    stable: normalizeRawRelease(stableRaw ?? undefined),
    beta: normalizeRawRelease(betaRaw ?? undefined),
    changelog,
  };
}

function parseCliArgs(argv) {
  let outPath = path.resolve(process.cwd(), "dist/site-releases.json");
  let changelogPath = path.resolve(process.cwd(), "CHANGELOG.md");
  let repo = process.env.GITHUB_REPOSITORY || DEFAULT_REPO;
  let siteOrigin = process.env.SITE_ORIGIN || DEFAULT_SITE_ORIGIN;

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--out" && argv[i + 1]) {
      outPath = path.resolve(process.cwd(), argv[++i]);
    } else if (arg === "--changelog" && argv[i + 1]) {
      changelogPath = path.resolve(process.cwd(), argv[++i]);
    } else if (arg === "--repo" && argv[i + 1]) {
      repo = argv[++i];
    } else if (arg === "--site-origin" && argv[i + 1]) {
      siteOrigin = argv[++i];
    }
  }

  return { outPath, changelogPath, repo, siteOrigin };
}

async function main() {
  const { outPath, changelogPath, repo, siteOrigin } = parseCliArgs(process.argv.slice(2));
  const token = process.env.GH_TOKEN || process.env.GITHUB_TOKEN || undefined;

  const payload = await buildSiteReleasesPayload({
    repo,
    siteOrigin,
    token,
    changelogPath,
  });

  fs.mkdirSync(path.dirname(outPath), { recursive: true });
  fs.writeFileSync(outPath, `${JSON.stringify(payload, null, 2)}\n`, "utf8");
  console.log(
    `[build-site-releases] Wrote ${outPath} (stable: ${payload.stable?.tag ?? "none"}, beta: ${payload.beta?.tag ?? "none"}, stars: ${payload.stars}, changelog: ${payload.changelog.length})`,
  );
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  main().catch((err) => {
    console.error("[build-site-releases] Fatal error:", err);
    process.exit(1);
  });
}
