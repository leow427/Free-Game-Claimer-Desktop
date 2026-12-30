// The main window: upstream's popup, unchanged, with what a browser gives a popup supplied by Lootnap.
import { call } from "./host";
import { runEnded } from "./window-browser";
import { isComputer, isWebPage, openLink, own } from "./window-links";
import { notice, stay } from "./window-notice";
import { openProblemReport } from "./window-report";
import { forgetWrites, storageChanged } from "./window-storage";
// Upstream's full-screen layout, which it has for Firefox on Android: as wide as the window, with no 600 px limit.
import "./window-layout";
import "./window-new-user";
import "@/entrypoints/popup/main.tsx";
// After upstream's stylesheet, which it changes.
import "./window.css";

// A line under upstream's "Checked at …", which window.css adds.
const nextCheck = (text: string) => document.documentElement.style.setProperty("--lootnap-next-check", JSON.stringify(text));

// What Rust calls. The container's page adds to it (page/web.ts), and a connected computer's window (page/computer.ts).
Object.assign(globalThis, { __lootnap: { storageChanged, forgetWrites, notice, stay, nextCheck, runEnded, report: () => openProblemReport() } });

// For Lootnap's own window: whether the user can see it. In a browser the connection says so (page/web-live.ts).
if (!isWebPage) document.addEventListener("visibilitychange", () => void call("visible", { isVisible: !document.hidden }));

async function saveCsv(text: string): Promise<void> {
    if (!isComputer) return call("saveCsv", { text });
    try {
        notice(`Saved ${await own<string>("saveCsv", { text })} in Downloads.`);
    } catch (error) {
        notice(`The list was not saved: ${(error as Error).message}.`);
    }
}

// Every link leaves the window. `true`: before upstream's own listener on an Android phone, which would open the link a second time and
// close the page, but leaves alone what is taken care of.
document.addEventListener("click", async (event) => {
    const link = (event.target as Element).closest<HTMLAnchorElement>("a[href]");
    // The Claimed tab's CSV is the popup's one download, which a browser can do by itself.
    if (!link || (link.download && isWebPage && !isComputer)) return;
    event.preventDefault();
    if (link.download) await saveCsv(await (await fetch(link.href)).text());
    else await openLink(link.href);
}, true);
