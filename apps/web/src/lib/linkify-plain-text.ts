export type PlainTextSegment =
  | { kind: "text"; text: string }
  | { kind: "link"; text: string; href: string };

const EMAIL_LOCAL_RE = /^[A-Za-z0-9._%+-]$/;
const DOMAIN_CHAR_RE = /^[A-Za-z0-9.-]$/;
const ALPHA_RE = /^[A-Za-z]$/;
const ALNUM_RE = /^[A-Za-z0-9]$/;

const STOP_DELIMITERS = new Set([
  "<",
  ">",
  '"',
  "'",
  "`",
  "，",
  "。",
  "、",
  "；",
  "：",
  "！",
  "？",
  "（",
  "）",
  "【",
  "】",
  "《",
  "》",
  "「",
  "」",
  "『",
  "』",
  "“",
  "”",
  "‘",
  "’",
]);

function isCjkOrWhitespaceOrDelimiter(ch: string): boolean {
  if (STOP_DELIMITERS.has(ch) || /\s/.test(ch)) {
    return true;
  }

  const code = ch.codePointAt(0) ?? 0;

  if (code < 0x20 || code === 0x7f) {
    return true;
  }

  return (
    (code >= 0x3400 && code <= 0x4dbf) ||
    (code >= 0x4e00 && code <= 0x9fff) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0x3040 && code <= 0x30ff)
  );
}

function scanUrlTokenEnd(text: string, start: number): number {
  let i = start;

  while (i < text.length) {
    const cp = text.codePointAt(i);

    if (cp === undefined) {
      break;
    }

    const ch = String.fromCodePoint(cp);

    if (isCjkOrWhitespaceOrDelimiter(ch)) {
      break;
    }

    i += ch.length;
  }

  return i;
}

function countChar(text: string, target: string): number {
  let count = 0;

  for (let i = 0; i < text.length; i += 1) {
    if (text[i] === target) {
      count += 1;
    }
  }

  return count;
}

function trimTrailingUrlPunctuation(raw: string): string {
  let end = raw.length;

  while (end > 0) {
    const slice = raw.slice(0, end);
    const last = slice[slice.length - 1] ?? "";

    if (
      last === "." ||
      last === "," ||
      last === ";" ||
      last === ":" ||
      last === "!" ||
      last === "?"
    ) {
      end -= 1;
      continue;
    }

    const openMatch = last === ")" ? "(" : last === "]" ? "[" : last === "}" ? "{" : null;

    if (openMatch && countChar(slice, last) > countChar(slice, openMatch)) {
      end -= 1;
      continue;
    }

    break;
  }

  return raw.slice(0, end);
}

function hasSafeHttpAuthority(authorityAndRest: string): boolean {
  const slashIdx = authorityAndRest.search(/[/?#]/);
  const authority = slashIdx === -1 ? authorityAndRest : authorityAndRest.slice(0, slashIdx);

  return (
    authority.length > 0 &&
    !authority.includes("@") &&
    !authority.includes("\\") &&
    ALNUM_RE.test(authority[0] ?? "")
  );
}

function normalizeSafeHref(raw: string): string | null {
  const trimmed = raw.trim();

  if (!trimmed) {
    return null;
  }

  const lower = trimmed.toLowerCase();

  if (lower.startsWith("https://")) {
    const rest = trimmed.slice(8);

    return hasSafeHttpAuthority(rest) ? `https://${rest}` : null;
  }

  if (lower.startsWith("http://")) {
    const rest = trimmed.slice(7);

    return hasSafeHttpAuthority(rest) ? `http://${rest}` : null;
  }

  if (lower.startsWith("mailto:")) {
    const rest = trimmed.slice(7).trim();

    return rest.length > 0 ? `mailto:${rest}` : null;
  }

  if (lower.startsWith("www.")) {
    const rest = trimmed.slice(4);
    const slashIdx = trimmed.search(/[/?#]/);
    const authority = slashIdx === -1 ? trimmed : trimmed.slice(0, slashIdx);

    if (
      !hasSafeHttpAuthority(trimmed) ||
      !ALNUM_RE.test(rest[0] ?? "") ||
      !authority.slice(4).includes(".")
    ) {
      return null;
    }

    return `https://${trimmed}`;
  }

  return null;
}

function isValidUrlBoundary(text: string, index: number): boolean {
  if (index === 0) {
    return true;
  }

  return !ALNUM_RE.test(text[index - 1] ?? "");
}

function isValidWwwBoundary(text: string, index: number): boolean {
  if (index === 0) {
    return true;
  }

  const prev = text[index - 1] ?? "";

  return !ALNUM_RE.test(prev) && prev !== "." && prev !== "/" && prev !== "@";
}

function isValidEmailBoundary(text: string, index: number): boolean {
  if (index === 0) {
    return true;
  }

  const prev = text[index - 1] ?? "";

  return !EMAIL_LOCAL_RE.test(prev) && prev !== ":" && prev !== "/" && prev !== "@";
}

function matchBareEmailEnd(text: string, start: number): number | null {
  if (!isValidEmailBoundary(text, start)) {
    return null;
  }

  let localEnd = start;

  while (localEnd < text.length && EMAIL_LOCAL_RE.test(text[localEnd] ?? "")) {
    localEnd += 1;
  }

  if (localEnd === start || text[localEnd] !== "@") {
    return null;
  }

  const local = text.slice(start, localEnd);

  if (local.startsWith(".") || local.endsWith(".") || local.includes("..")) {
    return null;
  }

  const domainStart = localEnd + 1;
  let domainEnd = domainStart;

  while (domainEnd < text.length && DOMAIN_CHAR_RE.test(text[domainEnd] ?? "")) {
    domainEnd += 1;
  }

  while (domainEnd > domainStart && (text[domainEnd - 1] === "." || text[domainEnd - 1] === "-")) {
    domainEnd -= 1;
  }

  const domain = text.slice(domainStart, domainEnd);

  if (
    !domain ||
    !domain.includes(".") ||
    domain.startsWith(".") ||
    domain.startsWith("-") ||
    domain.includes("..")
  ) {
    return null;
  }

  const lastDot = domain.lastIndexOf(".");
  const tld = domain.slice(lastDot + 1);

  if (tld.length < 2) {
    return null;
  }

  for (let i = 0; i < tld.length; i += 1) {
    if (!ALPHA_RE.test(tld[i] ?? "")) {
      return null;
    }
  }

  if (text[domainEnd] === "/") {
    return null;
  }

  return domainEnd;
}

export function tokenizePlainTextLinks(text: string): PlainTextSegment[] {
  if (!text) {
    return [];
  }

  const segments: PlainTextSegment[] = [];
  let plainStart = 0;
  let i = 0;

  const pushPlain = (end: number) => {
    if (end > plainStart) {
      segments.push({ kind: "text", text: text.slice(plainStart, end) });
    }
  };

  while (i < text.length) {
    const restLower = text.slice(i, i + 8).toLowerCase();

    const isSchemePrefix =
      restLower.startsWith("https://") ||
      restLower.startsWith("http://") ||
      restLower.startsWith("mailto:");

    const isWwwPrefix = !isSchemePrefix && restLower.startsWith("www.");

    if (
      (isSchemePrefix && isValidUrlBoundary(text, i)) ||
      (isWwwPrefix && isValidWwwBoundary(text, i))
    ) {
      const rawEnd = scanUrlTokenEnd(text, i);
      const candidate = trimTrailingUrlPunctuation(text.slice(i, rawEnd));
      const href = normalizeSafeHref(candidate);

      if (href) {
        pushPlain(i);
        segments.push({ kind: "link", text: candidate, href });
        plainStart = i + candidate.length;
        i = plainStart;
        continue;
      }

      i = Math.max(rawEnd, i + 1);
      continue;
    }

    const emailEnd = matchBareEmailEnd(text, i);

    if (emailEnd !== null) {
      const email = text.slice(i, emailEnd);
      const href = normalizeSafeHref(`mailto:${email}`);

      if (href) {
        pushPlain(i);
        segments.push({ kind: "link", text: email, href });
        plainStart = emailEnd;
        i = emailEnd;
        continue;
      }
    }

    if (EMAIL_LOCAL_RE.test(text[i] ?? "")) {
      while (i < text.length && EMAIL_LOCAL_RE.test(text[i] ?? "")) {
        i += 1;
      }

      if (text[i] === "@") {
        i += 1;
      }

      continue;
    }

    const cp = text.codePointAt(i);
    i += cp !== undefined && cp > 0xffff ? 2 : 1;
  }

  pushPlain(text.length);

  return segments;
}
