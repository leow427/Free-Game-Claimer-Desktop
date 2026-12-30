// Tells Rust when the user comes back to a page that is open: it can be seen again, or has the focus. Stores whose last answer is over an hour
// old are then asked anew (src/claim/recheck.rs). Rust hears of the focus of Lootnap's own window by itself, but not of one that was covered.
import { call } from "./host";
import { isWebPage } from "./window-links";

let isUntold = false;

async function tell(): Promise<void> {
    isUntold = true;
    try {
        await call("visible");
        isUntold = false;
    } catch {
        // After a sleep there is no network yet.
    }
}

/** The page has its connection again, which alone is no coming back. */
export const tellAgain = (): void => void (isUntold && tell());

document.addEventListener("visibilitychange", () => void (document.hidden || tell()));
if (isWebPage) window.addEventListener("focus", () => void tell());
