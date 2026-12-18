/**
 * Validates an unsubscribe `mailto:` target so unsafe protocols
 * (`javascript:`, `data:`, `http:`, `https:`, `file:`, etc.) or control
 * characters can never be rendered as a clickable link in the DOM.
 */
export function getSafeMailtoHref(target: string | null | undefined): string | null {
  if (!target) {
    return null;
  }

  const trimmed = target.trim();

  if (trimmed.length === 0) {
    return null;
  }

  // Reject ASCII and percent-encoded control characters (e.g. %0a, %0d) to avoid header/URI smuggling.
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);

    if (code <= 0x1f || code === 0x7f) {
      return null;
    }
  }

  if (/(?:%0[0-9a-f]|%1[0-9a-f]|%7f)/i.test(trimmed)) {
    return null;
  }

  if (!/^mailto:/i.test(trimmed)) {
    return null;
  }

  const body = trimmed.slice("mailto:".length).trim();

  if (body.length === 0 || body.startsWith("//")) {
    return null;
  }

  const recipientPart = body.split("?")[0]?.trim() ?? "";

  if (recipientPart.length === 0) {
    return null;
  }

  const recipients = recipientPart.split(",").map((addr) => addr.trim());

  for (const recipient of recipients) {
    if (recipient.length === 0) {
      return null;
    }

    const parts = recipient.split("@");

    if (parts.length !== 2) {
      return null;
    }

    const [local, domain] = parts;

    if (
      !local ||
      !domain ||
      /\s/.test(local) ||
      /\s/.test(domain) ||
      domain.startsWith(".") ||
      domain.endsWith(".") ||
      domain.includes("..")
    ) {
      return null;
    }
  }

  return `mailto:${body}`;
}
