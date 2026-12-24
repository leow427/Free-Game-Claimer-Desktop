// The main window: upstream's popup, unchanged, with what a browser gives a popup supplied by FGCD.
import { call } from "./host";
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
const nextCheck = (text: string) => document.documentElement.style.setProperty("--fgcd-next-check", JSON.stringify(text));

Object.assign(globalThis, { __fgcd: { storageChanged, notice, nextCheck, report: () => openProblemReport() } });

// Every link leaves the window: Rust opens a store's sign-in page in FGCD's own window and the rest in the browser.
document.addEventListener("click", async (event) => {
    const link = (event.target as Element).closest<HTMLAnchorElement>("a[href]");
    if (!link) return;
    event.preventDefault();
    // The Claimed tab's CSV, the popup's one download.
    if (link.download) await call("saveCsv", { text: await (await fetch(link.href)).text() });
    else await call("open", { url: link.href });
});
