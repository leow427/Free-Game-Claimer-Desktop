// Runs upstream's content scripts as a browser would: by the match patterns and frame rule of their registration.
import { installHandle, scripts, whenParsed } from "./handle";

export type ContentScript = { main(context: unknown): unknown };

// Only the forms upstream uses: a fixed scheme and host, with `*` in the path.
function matchesPattern(pattern: string, url: string): boolean {
    const escaped = pattern.split("*").map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
    return new RegExp(`^${escaped.join(".*")}$`).test(url);
}

export function runContentScripts(contentScripts: Record<string, ContentScript>): void {
    // Also runs a script the background adds by hand; each script ignores a second copy of itself.
    installHandle((id) => contentScripts[id]?.main(undefined));
    const url = location.href.split("#")[0];
    for (const { id, matches, allFrames } of scripts()) {
        if (window !== window.top && !allFrames) continue;
        if (contentScripts[id] && matches.some((pattern) => matchesPattern(pattern, url))) {
            // Every script's runAt is document_idle.
            whenParsed(() => void contentScripts[id].main(undefined));
        }
    }
}
