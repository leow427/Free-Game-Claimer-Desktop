// The main window: upstream's popup, unchanged, with what a browser gives a popup supplied by Lootnap.
import { call } from "./host";
import { runEnded } from "./window-browser";
import { isWebPage, openLink } from "./window-links";
import { notice } from "./window-notice";
import { openProblemReport } from "./window-report";
import { storageChanged } from "./window-storage";
// Upstream's full-screen layout, which it has for Firefox on Android: as wide as the window, with no 600 px limit.
import "./window-layout";
import "./window-no-asking";
import "@/entrypoints/popup/main.tsx";
// After upstream's stylesheet, which it changes.
import "./window.css";

// A line under upstream's "Checked at …", which window.css adds.
const nextCheck = (text: string) => document.documentElement.style.setProperty("--lootnap-next-check", JSON.stringify(text));

// What Rust calls. The container's page adds to it (page/web.ts).
Object.assign(globalThis, { __lootnap: { storageChanged, notice, nextCheck, runEnded, report: () => openProblemReport() } });

// Every link leaves the window.
document.addEventListener("click", async (event) => {
    const link = (event.target as Element).closest<HTMLAnchorElement>("a[href]");
    // The Claimed tab's CSV is the popup's one download, which a browser can do by itself.
    if (!link || (link.download && isWebPage)) return;
    event.preventDefault();
    if (link.download) await call("saveCsv", { text: await (await fetch(link.href)).text() });
    else await openLink(link.href);
});
