// fgcd's page bundle: upstream's Epic content script, run as a browser would run it, plus the listing.
// Rust adds it to the store window as an initialization script, so it starts at document start on every
// top-level page load (Cloudflare's check reloads the page, and the claim resumes in the new one).
import epicContentScript from "@/entrypoints/epic.content.ts";
import { installHandle } from "./bridge";
import { listEpicFreeGames } from "./listing";

// Only the forms epic.content.ts uses: a fixed scheme and host, with `*` in the path.
function matchesPattern(pattern: string, url: string): boolean {
    const escaped = pattern.split("*").map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
    return new RegExp(`^${escaped.join(".*")}$`).test(url);
}

// The content script sets no runAt, so it runs at document_idle: once the document has been parsed.
function whenDocumentIdle(run: () => void): void {
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", run, { once: true });
    else run();
}

const url = location.href.split("#")[0];
if (epicContentScript.matches.some((pattern) => matchesPattern(pattern, url))) {
    installHandle(listEpicFreeGames);
    whenDocumentIdle(() => epicContentScript.main(undefined));
}
