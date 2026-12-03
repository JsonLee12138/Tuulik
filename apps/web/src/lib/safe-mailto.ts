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
  // Reject ASCII control characters (newlines, tabs, null bytes) to avoid header/URI smuggling.
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) {
      return null;
    }
  }
  if (!/^mailto:/i.test(trimmed)) {
    return null;
  }
  const body = trimmed.slice("mailto:".length).trim();
  if (body.length === 0 || body.startsWith("//")) {
    return null;
  }
  const recipientPart = body.split("?")[0]?.trim() ?? "";
  if (recipientPart.length === 0 || !recipientPart.includes("@")) {
    return null;
  }
  return `mailto:${body}`;
}
