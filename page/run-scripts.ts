// Runs upstream's content scripts as a browser would: by the match patterns and frame rule of their registration.
import { installHandle, scripts } from "./handle";

export type ContentScript = { main(context: unknown): unknown };

// Only the forms upstream uses: a fixed scheme and host, with `*` in the path.
function matchesPattern(pattern: string, url: string): boolean {
    const escaped = pattern.split("*").map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
    return new RegExp(`^${escaped.join(".*")}$`).test(url);
}

// Every script's runAt is document_idle: once the document has been parsed.
function whenDocumentIdle(run: () => void): void {
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", run, { once: true });
    else run();
}

export function runContentScripts(contentScripts: Record<string, ContentScript>, addedScripts: Record<string, ContentScript> = {}): void {
    // Also runs a script the background adds by hand; each script ignores a second copy of itself.
    installHandle((id) => (addedScripts[id] ?? contentScripts[id])?.main(undefined));
    const url = location.href.split("#")[0];
    for (const { id, matches, allFrames } of scripts()) {
        if (window !== window.top && !allFrames) continue;
        if (contentScripts[id] && matches.some((pattern) => matchesPattern(pattern, url))) {
            whenDocumentIdle(() => void contentScripts[id].main(undefined));
        }
    }
}
