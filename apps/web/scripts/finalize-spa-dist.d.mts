export function isExecutableScriptAttrs(rawAttrs: string): boolean;
export function countExecutableInlineScripts(html: string): number;
export function externalizeInlineScripts(indexHtmlPath: string, distDir?: string): number;
export function promoteClientSpaBundle(distDir?: string): void;
