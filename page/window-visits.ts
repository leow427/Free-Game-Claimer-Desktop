// Tells Rust when the user comes back to a page that is open: it can be seen again, or has the focus. Stores whose last answer is over an hour
// old are then asked anew (src/claim/recheck.rs). Rust hears of the focus of Lootnap's own window by itself, but not of one that was covered.
import { call } from "./host";
import { isWebPage } from "./window-links";

let isUntold = false;

export async function cameBack(): Promise<void> {
    isUntold = true;
    try {
        await call("visible");
        isUntold = false;
    } catch {
        // After a sleep there is no network yet.
    }
}

/** The page has its connection again, which alone is no coming back. */
export const tellAgain = (): void => void (isUntold && cameBack());

document.addEventListener("visibilitychange", () => void (document.hidden || cameBack()));
if (isWebPage) window.addEventListener("focus", () => void cameBack());
